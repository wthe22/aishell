//! Filesystem and path builtins. Paths returned by Balm always use `/` separators.

use super::{Args, Builtin};
use crate::error::{err_hint, io_err, BalmError, Ctl, Res};
use crate::reg;
use crate::value::Value;
use indexmap::IndexMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};
use std::time::{SystemTime, UNIX_EPOCH};

/// Normalize separators to `/`.
pub fn slash(p: &str) -> String {
    if cfg!(windows) {
        p.replace('\\', "/")
    } else {
        p.to_string()
    }
}

fn path_str(p: &Path) -> String {
    slash(&p.to_string_lossy())
}

pub fn home_dir() -> String {
    let h = if cfg!(windows) {
        std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME"))
    } else {
        std::env::var("HOME")
    };
    slash(&h.unwrap_or_else(|_| ".".to_string()))
}

/// Decode file bytes as text: UTF-8 (BOM stripped), or UTF-16 when it has a BOM.
pub fn decode_text(bytes: Vec<u8>, path: &str, lossy: bool) -> Res<String> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return match String::from_utf8(bytes[3..].to_vec()) {
            Ok(s) => Ok(s),
            Err(e) if lossy => Ok(String::from_utf8_lossy(e.as_bytes()).to_string()),
            Err(_) => not_utf8(path),
        };
    }
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        let le = bytes[0] == 0xFF;
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| if le { u16::from_le_bytes([c[0], c[1]]) } else { u16::from_be_bytes([c[0], c[1]]) })
            .collect();
        return Ok(String::from_utf16_lossy(&units));
    }
    match String::from_utf8(bytes) {
        Ok(s) => Ok(s),
        Err(e) if lossy => Ok(String::from_utf8_lossy(e.as_bytes()).to_string()),
        Err(_) => not_utf8(path),
    }
}

fn not_utf8<T>(path: &str) -> Res<T> {
    Err(BalmError::new(format!("cannot read '{}': the file is not valid UTF-8 text", path))
        .kind("io")
        .hint("read it anyway (replacing bad bytes) with read(path, {lossy: true})")
        .into())
}

pub fn read_text(path: &str, lossy: bool) -> Res<String> {
    let bytes = std::fs::read(path).map_err(|e| io_err("read", path, e))?;
    decode_text(bytes, path, lossy)
}

pub fn write_text(path: &str, text: &str, append: bool) -> Res<()> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() && !parent.exists() {
            std::fs::create_dir_all(parent).map_err(|e| io_err("create directory", &path_str(parent), e))?;
        }
    }
    if append {
        use std::io::Write;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(path).map_err(|e| io_err("write", path, e))?;
        f.write_all(text.as_bytes()).map_err(|e| io_err("write", path, e))
    } else {
        std::fs::write(path, text).map_err(|e| io_err("write", path, e))
    }
}

fn text_arg(a: &Args, i: usize) -> Res<String> {
    match a.get(i) {
        Value::Str(s) => Ok(s.to_string()),
        Value::Int(_) | Value::Float(_) | Value::Bool(_) => Ok(a.get(i).display()),
        Value::List(_) | Value::Record(_) => Err(BalmError::new(format!(
            "{}(): argument {} must be text, got {}",
            a.name,
            i + 1,
            a.get(i).type_name()
        ))
        .kind("type")
        .hint("convert it first: to_json(value) for data, or lines.join(\"\\n\") for a list of lines")
        .into()),
        _ => a.bad(i, "a str"),
    }
}

// ------------------------------------------------------------ path logic

fn base_name(p: &str) -> String {
    let p = slash(p);
    let t = p.trim_end_matches('/');
    match t.rfind('/') {
        Some(i) => t[i + 1..].to_string(),
        None => t.to_string(),
    }
}

fn dir_name(p: &str) -> String {
    let p = slash(p);
    let t = p.trim_end_matches('/');
    if t.is_empty() {
        return if p.starts_with('/') { "/".to_string() } else { ".".to_string() };
    }
    match t.rfind('/') {
        Some(0) => "/".to_string(),
        Some(i) => {
            let d = &t[..i];
            if d.ends_with(':') {
                format!("{}/", d)
            } else {
                d.to_string()
            }
        }
        None => ".".to_string(),
    }
}

fn split_ext(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(i) if i > 0 && i + 1 < name.len() => (&name[..i], &name[i + 1..]),
        _ => (name, ""),
    }
}

/// Lexically normalize: collapse `.`, `..` and repeated separators.
fn normalize(p: &str) -> String {
    let p = slash(p);
    let (root, rest) = if let Some(r) = p.strip_prefix("//") {
        ("//".to_string(), r.to_string())
    } else if let Some(r) = p.strip_prefix('/') {
        ("/".to_string(), r.to_string())
    } else if cfg!(windows) && p.len() >= 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic() {
        // a drive letter; elsewhere `a:b` is an ordinary file name
        let rest = p[2..].trim_start_matches('/').to_string();
        (format!("{}/", &p[..2]), rest)
    } else {
        (String::new(), p.clone())
    };
    let mut parts: Vec<&str> = Vec::new();
    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if matches!(parts.last(), Some(l) if *l != "..") {
                    parts.pop();
                } else if root.is_empty() {
                    parts.push("..");
                }
            }
            s => parts.push(s),
        }
    }
    let joined = parts.join("/");
    if root.is_empty() && joined.is_empty() {
        ".".to_string()
    } else {
        format!("{}{}", root, joined)
    }
}

pub fn abs_path(p: &str) -> String {
    let abs = std::path::absolute(p).unwrap_or_else(|_| PathBuf::from(p));
    normalize(&path_str(&abs))
}

fn is_absolute(p: &str) -> bool {
    let p = slash(p);
    p.starts_with('/') || (cfg!(windows) && p.len() >= 2 && p.as_bytes()[1] == b':' && p.as_bytes()[0].is_ascii_alphabetic())
}

fn join_paths(parts: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        let part = slash(part);
        if part.is_empty() {
            continue;
        }
        if out.is_empty() || is_absolute(&part) {
            out = part;
        } else {
            if !out.ends_with('/') {
                out.push('/');
            }
            out.push_str(part.trim_start_matches("./"));
        }
    }
    out
}

fn rel_path(target: &str, base: &str) -> String {
    let t = abs_path(target);
    let b = abs_path(base);
    let eq = |x: &str, y: &str| if cfg!(windows) { x.eq_ignore_ascii_case(y) } else { x == y };
    let tp: Vec<&str> = t.split('/').filter(|s| !s.is_empty()).collect();
    let bp: Vec<&str> = b.split('/').filter(|s| !s.is_empty()).collect();
    if cfg!(windows) && !tp.is_empty() && !bp.is_empty() && !eq(tp[0], bp[0]) {
        return t; // different drives
    }
    let mut i = 0;
    while i < tp.len() && i < bp.len() && eq(tp[i], bp[i]) {
        i += 1;
    }
    let mut parts: Vec<&str> = vec![".."; bp.len() - i];
    parts.extend(&tp[i..]);
    if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    }
}

// -------------------------------------------------------------- file ops

fn list_dir(dir: &str) -> Res<Vec<String>> {
    let rd = std::fs::read_dir(dir).map_err(|e| io_err("list", dir, e))?;
    let mut names: Vec<String> = rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect();
    names.sort();
    Ok(names)
}

fn child(dir: &str, name: &str) -> String {
    let d = slash(dir);
    if d == "." || d.is_empty() {
        name.to_string()
    } else if d.ends_with('/') {
        format!("{}{}", d, name)
    } else {
        format!("{}/{}", d, name)
    }
}

pub fn walk_dir(dir: &str, dirs: bool, hidden: bool, depth_left: i64, out: &mut Vec<String>) -> Res<()> {
    for name in list_dir(dir)? {
        if !hidden && name.starts_with('.') {
            continue;
        }
        let path = child(dir, &name);
        // Links to directories are listed but not followed, so a link cycle cannot loop forever.
        let is_dir = std::fs::symlink_metadata(&path).map(|m| m.is_dir()).unwrap_or(false);
        if is_dir {
            if dirs {
                out.push(path.clone());
            }
            // depth_left counts the levels still to list, this one included; negative = no limit
            if depth_left != 1 {
                // unreadable subdirectories are skipped rather than failing the whole walk
                let _ = walk_dir(&path, dirs, hidden, depth_left - 1, out);
            }
        } else {
            out.push(path);
        }
    }
    Ok(())
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for entry in std::fs::read_dir(src)? {
        let entry = entry?;
        let from = entry.path();
        let to = dst.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&from, &to)?;
        } else {
            std::fs::copy(&from, &to)?;
        }
    }
    Ok(())
}

/// Resolve a copy/move destination. A trailing slash means "into this directory".
fn destination(a: &Args, src: &str, dst: &str) -> Res<String> {
    if dst.ends_with('/') || dst.ends_with('\\') {
        std::fs::create_dir_all(dst).map_err(|e| io_err("create directory", dst, e))?;
        return Ok(child(dst.trim_end_matches(['/', '\\']), &base_name(src)));
    }
    if Path::new(dst).is_dir() && !Path::new(src).is_dir() {
        return err_hint(
            format!("{}(): the destination '{}' is a directory", a.name, dst),
            format!("to put the file inside it, end the destination with a slash: \"{}/\"", slash(dst)),
        );
    }
    if let Some(parent) = Path::new(dst).parent() {
        if !parent.as_os_str().is_empty() {
            std::fs::create_dir_all(parent).map_err(|e| io_err("create directory", &path_str(parent), e))?;
        }
    }
    Ok(slash(dst))
}

/// Why deleting `target` must be refused, if it must. All three paths are absolute and normalized.
/// Refused: filesystem roots, the home directory and the current directory, and anything containing them.
fn rm_refusal(target: &str, home: &str, cwd: &str) -> Option<&'static str> {
    let fold = |s: &str| {
        let s = s.trim_end_matches('/');
        if cfg!(windows) {
            s.to_lowercase()
        } else {
            s.to_string()
        }
    };
    let t = fold(target);
    let drive_root = t.len() == 2 && t.ends_with(':');
    let unc_root = t.starts_with("//") && t[2..].split('/').filter(|s| !s.is_empty()).count() <= 2;
    if t.is_empty() || drive_root || unc_root {
        return Some("it is a filesystem root");
    }
    let holds = |inner: &str| {
        let i = fold(inner);
        !i.is_empty() && (i == t || i.starts_with(&format!("{}/", t)))
    };
    if holds(home) {
        return Some("it is (or contains) your home directory");
    }
    if holds(cwd) {
        return Some("it is (or contains) the current directory");
    }
    None
}

fn remove_path(path: &str) -> std::io::Result<bool> {
    let meta = match std::fs::symlink_metadata(path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(e),
    };
    if meta.is_dir() {
        std::fs::remove_dir_all(path)?;
    } else {
        if meta.permissions().readonly() {
            let mut p = meta.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            p.set_readonly(false);
            let _ = std::fs::set_permissions(path, p);
        }
        // A link is removed itself, never followed. (On Windows a link to a directory needs remove_dir.)
        if let Err(e) = std::fs::remove_file(path) {
            if !meta.file_type().is_symlink() || std::fs::remove_dir(path).is_err() {
                return Err(e);
            }
        }
    }
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rm_refuses_roots_home_and_cwd() {
        let home = "/home/me";
        let cwd = "/home/me/work/app";
        // roots
        assert!(rm_refusal("/", home, cwd).is_some());
        assert!(rm_refusal("C:/", "C:/Users/me", "D:/work").is_some());
        assert!(rm_refusal("//server/share", home, cwd).is_some());
        assert!(rm_refusal("//server/share/", home, cwd).is_some());
        // home and everything above it
        assert!(rm_refusal("/home/me", home, cwd).is_some());
        assert!(rm_refusal("/home/me/", home, cwd).is_some());
        assert!(rm_refusal("/home", home, cwd).is_some());
        // the current directory and everything above it
        assert!(rm_refusal("/home/me/work/app", home, cwd).is_some());
        assert!(rm_refusal("/home/me/work", home, cwd).is_some());
        // ordinary targets are fine, including look-alike prefixes
        assert!(rm_refusal("/home/me/work/app/build", home, cwd).is_none());
        assert!(rm_refusal("/home/me/work/app2", home, cwd).is_none());
        assert!(rm_refusal("/home/me2", home, cwd).is_none());
        assert!(rm_refusal("/tmp/x", home, cwd).is_none());
        assert!(rm_refusal("//server/share/dir", home, cwd).is_none());
        assert!(rm_refusal("D:/work/out", "C:/Users/me", "D:/work").is_none());
    }

    #[test]
    fn rm_guard_ignores_case_on_windows() {
        let refused = rm_refusal("c:/users/ME", "C:/Users/me", "D:/work").is_some();
        assert_eq!(refused, cfg!(windows));
    }

    #[test]
    fn normalize_resolves_dots() {
        assert_eq!(normalize("a/./b/../c"), "a/c");
        assert_eq!(normalize("/a/../.."), "/");
        if cfg!(windows) {
            assert_eq!(normalize("C:\\x\\..\\y"), "C:/y");
        } else {
            // no drive letters and no second separator there: both are ordinary characters
            assert_eq!(normalize("a:b/./c"), "a:b/c");
            assert_eq!(normalize("x\\..\\y"), "x\\..\\y");
        }
        assert_eq!(normalize("../x"), "../x");
        assert_eq!(normalize("./"), ".");
    }
}

fn mtime(meta: &std::fs::Metadata) -> f64 {
    meta.modified().ok().and_then(|t| t.duration_since(UNIX_EPOCH).ok()).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_name(prefix: &str, suffix: &str) -> PathBuf {
    let nanos = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let n = TEMP_COUNTER.fetch_add(1, AtomicOrdering::Relaxed);
    crate::exec::temp_root().join(format!("{}-{}-{:x}-{}{}", prefix, crate::exec::process_id(), nanos as u64, n, suffix))
}

fn looks_binary(bytes: &[u8]) -> bool {
    bytes.iter().take(8000).any(|b| *b == 0)
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "files", "read", "read(path, options?) -> str",
        "Read a whole file as text (UTF-8; a BOM is removed; UTF-16 with a BOM is decoded).\nOptions: {lossy: true} replaces invalid bytes instead of failing.\n  let text = read(\"notes.txt\")",
        |_it, a| {
            a.arity(1, 2)?;
            let o = a.opts(1, &["lossy"])?;
            Ok(Value::str(read_text(&a.str(0)?, o.bool("lossy", false)?)?))
        });
    reg!(v, "files", "read_lines", "read_lines(path) -> list",
        "Read a file as a list of lines (without line endings).\n  for line in read_lines(\"hosts.txt\") { ... }",
        |_it, a| {
            a.arity(1, 1)?;
            let text = read_text(&a.str(0)?, false)?;
            Ok(Value::strs(super::strings::split_lines(&text)))
        });
    reg!(v, "files", "write", "write(path, text) -> path",
        "Write text to a file, replacing its contents. Parent directories are created as needed.\n  write(\"out/report.txt\", \"done\\n\")",
        |_it, a| {
            a.arity(2, 2)?;
            let path = a.str(0)?;
            write_text(&path, &text_arg(a, 1)?, false)?;
            Ok(Value::Str(path))
        });
    reg!(v, "files", "write_lines", "write_lines(path, lines) -> path",
        "Write a list as lines of text, each ending with a newline.\n  write_lines(\"names.txt\", names.sort())",
        |_it, a| {
            a.arity(2, 2)?;
            let path = a.str(0)?;
            let mut text = String::new();
            for l in a.items(1)? {
                text.push_str(&l.display());
                text.push('\n');
            }
            write_text(&path, &text, false)?;
            Ok(Value::Str(path))
        });
    reg!(v, "files", "append", "append(path, text) -> path",
        "Append text to a file (creating it and its parent directories if needed).\n  append(\"build.log\", \"{date()} ok\\n\")",
        |_it, a| {
            a.arity(2, 2)?;
            let path = a.str(0)?;
            write_text(&path, &text_arg(a, 1)?, true)?;
            Ok(Value::Str(path))
        });
    reg!(v, "files", "exists", "exists(path) -> bool", "True if the path exists (file, directory or link).", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::Bool(std::fs::symlink_metadata(&*a.str(0)?).is_ok()))
    });
    reg!(v, "files", "is_file", "is_file(path) -> bool", "True if the path is an existing regular file.", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::Bool(Path::new(&*a.str(0)?).is_file()))
    });
    reg!(v, "files", "is_dir", "is_dir(path) -> bool", "True if the path is an existing directory.", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::Bool(Path::new(&*a.str(0)?).is_dir()))
    });
    reg!(v, "files", "ls", "ls(dir?) -> list",
        "Entries of a directory (default: the current one) as sorted paths, including hidden ones.\nEach result is usable as-is: ls(\"src\") gives [\"src/main.rs\", ...].\n  for p in ls(\"src\") { print(p, stat(p).size) }",
        |_it, a| {
            a.arity(0, 1)?;
            let dir = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_else(|| ".".to_string());
            Ok(Value::strs(list_dir(&dir)?.iter().map(|n| child(&dir, n))))
        });
    reg!(v, "files", "walk", "walk(dir?, options?) -> list",
        "All files under a directory, recursively, as sorted paths. Hidden entries (starting with `.`) are skipped.\nOptions: {dirs: true} also lists directories, {hidden: true} includes hidden entries,\n{depth: n} limits how deep it goes (1 = only the directory's own entries). Links to directories are listed, not followed.\n  walk(\"src\").filter(f => f.ends_with(\".rs\"))",
        |_it, a| {
            a.arity(0, 2)?;
            let dir = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_else(|| ".".to_string());
            let o = a.opts(1, &["dirs", "hidden", "depth"])?;
            let mut out = Vec::new();
            let depth = o.int("depth")?.unwrap_or(-1);
            if depth == 0 || depth < -1 {
                return a.fail("the depth option must be 1 or more (1 = only the directory's own entries)");
            }
            walk_dir(&dir, o.bool("dirs", false)?, o.bool("hidden", false)?, depth, &mut out)?;
            Ok(Value::strs(out))
        });
    reg!(v, "files", "glob", "glob(pattern) -> list",
        "Paths matching a wildcard pattern, sorted. `*` matches within a name, `**` matches any depth of directories,\n`?` one character, `[a-z]` a character class. Hidden entries only match patterns that spell out the dot.\nReturns an empty list when nothing matches.\n  glob(\"src/**/*.rs\")\n  glob(\"logs/2026-??-*.log\")",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::strs(crate::glob::expand(&crate::glob::parse(&a.str(0)?))))
        });
    reg!(v, "files", "glob_match", "glob_match(pattern, path) -> bool",
        "Test a path against a wildcard pattern without touching the filesystem.\n  glob_match(\"**/*.test.js\", file)",
        |_it, a| {
            a.arity(2, 2)?;
            Ok(Value::Bool(crate::glob::match_path(&a.str(0)?, &a.str(1)?)))
        });
    reg!(v, "files", "mkdir", "mkdir(path) -> path",
        "Create a directory and any missing parents. Does nothing if it already exists.\n  mkdir(\"build/out\")",
        |_it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            std::fs::create_dir_all(&*p).map_err(|e| io_err("create directory", &p, e))?;
            Ok(Value::Str(p))
        });
    reg!(v, "files", "rm", "rm(path) -> bool",
        "Delete a file, or a directory with everything in it. Returns false (without failing) if nothing was there.\nA link is removed itself, never followed. Refuses to delete a filesystem root, the home directory\nor the current directory (or anything containing them), which is what a path built from an empty variable tends to be.\n  rm(\"build\")",
        |_it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            if p.trim().is_empty() {
                return a.fail("the path is empty");
            }
            let abs = abs_path(&p);
            let cwd = std::env::current_dir().map(|d| abs_path(&path_str(&d))).unwrap_or_default();
            if let Some(why) = rm_refusal(&abs, &abs_path(&home_dir()), &cwd) {
                return Err(BalmError::new(format!("rm(): refusing to delete '{}': {}", abs, why))
                    .kind("io")
                    .hint("this guard catches paths built from an empty variable; cd() out of a directory before deleting it")
                    .into());
            }
            Ok(Value::Bool(remove_path(&p).map_err(|e| io_err("delete", &p, e))?))
        });
    reg!(v, "files", "cp", "cp(source, destination) -> path",
        "Copy a file, or a directory with its contents. The destination is the exact new path;\nend it with `/` to copy *into* a directory instead. Missing parent directories are created. Returns the new path.\n  cp(\"a.txt\", \"backup/a.txt\")\n  cp(\"a.txt\", \"backup/\")     # same result\n  cp(\"assets\", \"dist/assets\") # whole directory",
        |_it, a| {
            a.arity(2, 2)?;
            let (src, dst) = (a.str(0)?, a.str(1)?);
            if std::fs::metadata(&*src).is_err() {
                return Err(io_err("copy", &src, std::io::ErrorKind::NotFound.into()));
            }
            let target = destination(a, &src, &dst)?;
            if Path::new(&*src).is_dir() {
                copy_dir(Path::new(&*src), Path::new(&target)).map_err(|e| io_err("copy", &src, e))?;
            } else {
                std::fs::copy(&*src, &target).map_err(|e| io_err("copy", &src, e))?;
            }
            Ok(Value::str(target))
        });
    reg!(v, "files", "mv", "mv(source, destination) -> path",
        "Move or rename a file or directory. The destination is the exact new path; end it with `/` to move *into* a directory.\nReturns the new path.\n  mv(\"draft.md\", \"final.md\")\n  mv(\"final.md\", \"archive/\")",
        |_it, a| {
            a.arity(2, 2)?;
            let (src, dst) = (a.str(0)?, a.str(1)?);
            if std::fs::symlink_metadata(&*src).is_err() {
                return Err(io_err("move", &src, std::io::ErrorKind::NotFound.into()));
            }
            let target = destination(a, &src, &dst)?;
            if std::fs::rename(&*src, &target).is_err() {
                // across filesystems: copy, then delete
                if Path::new(&*src).is_dir() {
                    copy_dir(Path::new(&*src), Path::new(&target)).map_err(|e| io_err("move", &src, e))?;
                } else {
                    std::fs::copy(&*src, &target).map_err(|e| io_err("move", &src, e))?;
                }
                remove_path(&src).map_err(|e| io_err("move", &src, e))?;
            }
            Ok(Value::str(target))
        });
    reg!(v, "files", "stat", "stat(path) -> record",
        "Information about a path: {type: \"file\"|\"dir\"|\"link\", size, modified, is_file, is_dir, readonly}.\n`size` is in bytes, `modified` is seconds since the epoch (see date()). Fails if the path does not exist.\n  stat(\"Cargo.toml\").size",
        |_it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            let link = std::fs::symlink_metadata(&*p).map_err(|e| io_err("stat", &p, e))?;
            let meta = std::fs::metadata(&*p).unwrap_or_else(|_| link.clone());
            let mut m = IndexMap::new();
            let kind = if link.file_type().is_symlink() {
                "link"
            } else if meta.is_dir() {
                "dir"
            } else {
                "file"
            };
            m.insert("type".to_string(), Value::str(kind));
            m.insert("size".to_string(), Value::Int(meta.len() as i64));
            m.insert("modified".to_string(), Value::Float(mtime(&meta)));
            m.insert("is_file".to_string(), Value::Bool(meta.is_file()));
            m.insert("is_dir".to_string(), Value::Bool(meta.is_dir()));
            m.insert("readonly".to_string(), Value::Bool(meta.permissions().readonly()));
            Ok(Value::record(m))
        });
    reg!(v, "files", "touch", "touch(path) -> path",
        "Create an empty file if it does not exist; otherwise update its modification time.",
        |_it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            if Path::new(&*p).exists() {
                let f = std::fs::OpenOptions::new().write(true).open(&*p).map_err(|e| io_err("touch", &p, e))?;
                f.set_modified(SystemTime::now()).map_err(|e| io_err("touch", &p, e))?;
            } else {
                write_text(&p, "", false)?;
            }
            Ok(Value::Str(p))
        });
    reg!(v, "files", "tempdir", "tempdir(prefix?) -> path",
        "Create a new, empty temporary directory and return its path. Pair it with defer for cleanup.\n  let tmp = tempdir()\n  defer rm(tmp)",
        |_it, a| {
            a.arity(0, 1)?;
            let prefix = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_else(|| "balm".to_string());
            let p = temp_name(&prefix, "");
            std::fs::create_dir_all(&p).map_err(|e| io_err("create directory", &path_str(&p), e))?;
            Ok(Value::str(path_str(&p)))
        });
    reg!(v, "files", "tempfile", "tempfile(suffix?) -> path",
        "Create a new, empty temporary file and return its path.\n  let f = tempfile(\".json\")",
        |_it, a| {
            a.arity(0, 1)?;
            let suffix = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_default();
            let p = temp_name("balm", &suffix);
            std::fs::write(&p, "").map_err(|e| io_err("create", &path_str(&p), e))?;
            Ok(Value::str(path_str(&p)))
        });
    reg!(v, "files", "edit", "edit(path, old, new, options?) -> int",
        "Replace an exact piece of text in a file. Fails if `old` is not found, or is found more than once\n(so an edit never lands in the wrong place); pass {all: true} to replace every occurrence.\nLine endings are matched flexibly (\\n in `old` also matches \\r\\n in the file). Returns the number of replacements.\n  edit(\"Cargo.toml\", 'version = \"0.1.0\"', 'version = \"0.2.0\"')",
        |_it, a| {
            a.arity(3, 4)?;
            let path = a.str(0)?;
            let (mut old, mut new) = (a.str(1)?.to_string(), a.str(2)?.to_string());
            let o = a.opts(3, &["all"])?;
            let all = o.bool("all", false)?;
            if old.is_empty() {
                return a.fail("the text to replace cannot be empty");
            }
            let text = read_text(&path, false)?;
            let mut n = text.matches(&old).count();
            if n == 0 && text.contains("\r\n") && old.contains('\n') && !old.contains("\r\n") {
                old = old.replace('\n', "\r\n");
                new = new.replace("\r\n", "\n").replace('\n', "\r\n");
                n = text.matches(&old).count();
            }
            if n == 0 {
                let first = old.lines().next().unwrap_or("").trim();
                let mut e = BalmError::new(format!("edit(): the text was not found in '{}'", path)).kind("edit");
                e = if !first.is_empty() && text.contains(first) {
                    e.hint("the first line of `old` does occur in the file, so a later line (or its whitespace) differs")
                } else {
                    e.hint("`old` must match the file exactly, including indentation")
                };
                return Err(e.into());
            }
            if n > 1 && !all {
                return Err(BalmError::new(format!("edit(): the text occurs {} times in '{}'", n, path))
                    .kind("edit")
                    .hint("include more surrounding text to make it unique, or pass {all: true} to replace every occurrence")
                    .into());
            }
            write_text(&path, &text.replace(&old, &new), false)?;
            Ok(Value::Int(n as i64))
        });
    reg!(v, "files", "grep", "grep(pattern, paths?) -> list",
        "Search files for a regular expression. `paths` is a file, a directory (searched recursively,\nskipping hidden and binary files) or a list of them; default \".\".\nReturns a list of {file, line, text} records (line numbers start at 1).\n  for m in grep('TODO|FIXME', \"src\") { print(\"{m.file}:{m.line}: {m.text.trim()}\") }",
        |it, a| {
            a.arity(1, 2)?;
            let re = super::strings::regex(it, &a.str(0)?)?;
            let roots: Vec<String> = match a.get(1) {
                Value::Null => vec![".".to_string()],
                Value::Str(s) => vec![s.to_string()],
                Value::List(l) => l.borrow().iter().map(|x| x.display()).collect(),
                _ => return a.bad(1, "a path or a list of paths"),
            };
            let mut files = Vec::new();
            for r in roots {
                if Path::new(&r).is_dir() {
                    walk_dir(&r, false, false, -1, &mut files)?;
                } else if Path::new(&r).exists() {
                    files.push(slash(&r));
                } else {
                    return Err(io_err("search", &r, std::io::ErrorKind::NotFound.into()));
                }
            }
            let mut out = Vec::new();
            for f in files {
                let Ok(bytes) = std::fs::read(&f) else { continue };
                if looks_binary(&bytes) {
                    continue;
                }
                let text = String::from_utf8_lossy(&bytes);
                for (i, line) in super::strings::split_lines(&text).iter().enumerate() {
                    if re.is_match(line) {
                        let mut m = IndexMap::new();
                        m.insert("file".to_string(), Value::str(&f));
                        m.insert("line".to_string(), Value::Int(i as i64 + 1));
                        m.insert("text".to_string(), Value::str(line));
                        out.push(Value::record(m));
                    }
                }
            }
            Ok(Value::list(out))
        });
    reg!(v, "files", "chmod", "chmod(path, mode)",
        "Set Unix permissions from an octal string like \"755\" (or \"+x\" to make a file executable). Does nothing on Windows.\n  chmod(\"deploy.sh\", \"+x\")",
        |_it, a| {
            a.arity(2, 2)?;
            let _path = a.str(0)?;
            let _mode = a.get(1).display();
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let meta = std::fs::metadata(&*_path).map_err(|e| io_err("chmod", &_path, e))?;
                let bits = if _mode == "+x" {
                    meta.permissions().mode() | 0o111
                } else {
                    match u32::from_str_radix(_mode.trim_start_matches("0o"), 8) {
                        Ok(b) => b,
                        Err(_) => return a.fail("mode must be an octal string like \"755\" or \"+x\""),
                    }
                };
                std::fs::set_permissions(&*_path, std::fs::Permissions::from_mode(bits)).map_err(|e| io_err("chmod", &_path, e))?;
            }
            Ok(Value::Null)
        });

    // ------------------------------------------------------------ paths
    reg!(v, "paths", "basename", "basename(path) -> str", "The last component of a path.\n  basename(\"src/main.rs\")  # \"main.rs\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(base_name(&a.str(0)?)))
    });
    reg!(v, "paths", "dirname", "dirname(path) -> str", "The path without its last component (\".\" if there is none).\n  dirname(\"src/main.rs\")  # \"src\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(dir_name(&a.str(0)?)))
    });
    reg!(v, "paths", "ext", "ext(path) -> str", "The file extension without the dot (\"\" if there is none).\n  ext(\"archive.tar.gz\")  # \"gz\"", |_it, a| {
        a.arity(1, 1)?;
        let name = base_name(&a.str(0)?);
        Ok(Value::str(split_ext(&name).1))
    });
    reg!(v, "paths", "stem", "stem(path) -> str", "The file name without its extension.\n  stem(\"src/main.rs\")  # \"main\"", |_it, a| {
        a.arity(1, 1)?;
        let name = base_name(&a.str(0)?);
        Ok(Value::str(split_ext(&name).0))
    });
    reg!(v, "paths", "with_ext", "with_ext(path, ext) -> str",
        "Replace (or add) the file extension. An empty extension removes it.\n  with_ext(\"notes.md\", \"html\")  # \"notes.html\"",
        |_it, a| {
            a.arity(2, 2)?;
            let p = slash(&a.str(0)?);
            let new_ext = a.str(1)?;
            let new_ext = new_ext.trim_start_matches('.');
            let name = base_name(&p);
            let stem = split_ext(&name).0;
            let dir = &p[..p.trim_end_matches('/').len() - name.len()];
            Ok(Value::str(if new_ext.is_empty() { format!("{}{}", dir, stem) } else { format!("{}{}.{}", dir, stem, new_ext) }))
        });
    reg!(v, "paths", "join_path", "join_path(...parts) -> str",
        "Join path components with `/`. An absolute component restarts the path.\nEvery part must be a string (a null or a number here is nearly always a bug; convert with str() if you mean it).\n  join_path(home(), \".config\", \"app.json\")",
        |_it, a| {
            let mut parts: Vec<String> = Vec::with_capacity(a.vals.len());
            for i in 0..a.vals.len() {
                parts.push(a.str(i)?.to_string());
            }
            Ok(Value::str(join_paths(&parts)))
        });
    reg!(v, "paths", "abspath", "abspath(path) -> str", "The absolute, normalized form of a path (no `.` or `..`).", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(abs_path(&a.str(0)?)))
    });
    reg!(v, "paths", "relpath", "relpath(path, base?) -> str",
        "The path relative to `base` (default: the current directory).\n  relpath(\"/home/me/app/src/x.rs\", \"/home/me/app\")  # \"src/x.rs\"",
        |_it, a| {
            a.arity(1, 2)?;
            let base = a.opt_str(1)?.map(|s| s.to_string()).unwrap_or_else(|| ".".to_string());
            Ok(Value::str(rel_path(&a.str(0)?, &base)))
        });
    reg!(v, "paths", "native_path", "native_path(path) -> str",
        "The path with the operating system's separators (backslashes on Windows). Balm itself always accepts `/`;\nuse this only for programs that insist on native paths.",
        |_it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            Ok(Value::str(if cfg!(windows) { p.replace('/', "\\") } else { p.to_string() }))
        });
    reg!(v, "paths", "cwd", "cwd() -> str", "The current working directory.", |_it, a| {
        a.arity(0, 0)?;
        let d = std::env::current_dir().map_err(|e| Ctl::from(BalmError::new(format!("cwd(): {}", e)).kind("io")))?;
        Ok(Value::str(path_str(&d)))
    });
    reg!(v, "paths", "cd", "cd(path) | cd(path, fn) -> value",
        "Change the working directory. With a function, the change is temporary: the function runs there\nand the previous directory is restored afterwards (even on error); its result is returned.\n  cd(\"project\")\n  cd(\"frontend\", () => { $ npm test })",
        |it, a| {
            a.arity(1, 2)?;
            let p = a.str(0)?;
            let target = if &*p == "~" || p.starts_with("~/") { format!("{}{}", home_dir(), &p[1..]) } else { p.to_string() };
            let prev = std::env::current_dir().ok();
            std::env::set_current_dir(&target).map_err(|e| io_err("change directory to", &p, e))?;
            match a.opt_func(1)? {
                None => Ok(Value::Null),
                Some(f) => {
                    let r = it.call_value(&f, vec![], a.span);
                    if let Some(prev) = prev {
                        let _ = std::env::set_current_dir(prev);
                    }
                    r
                }
            }
        });
    reg!(v, "paths", "home", "home() -> str", "The user's home directory.", |_it, a| {
        a.arity(0, 0)?;
        Ok(Value::str(home_dir()))
    });
}
