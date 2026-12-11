//! Running external programs: PATH resolution, pipelines, redirects, capture and timeouts.

use crate::error::BalmError;
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, ExitStatus, Stdio};
use std::time::{Duration, Instant};

pub enum ErrDest {
    /// Inherit the terminal, or the shared capture pipe when capturing stderr.
    Default,
    File(String, bool),
    ToStdout,
    Null,
}

pub struct Stage {
    pub argv: Vec<String>,
    pub env: Vec<(String, Option<String>)>,
    pub stderr: ErrDest,
}

pub enum StdinSrc {
    Inherit,
    Null,
    Text(Vec<u8>),
    File(String),
}

pub enum OutDest {
    Inherit,
    Capture,
    File(String, bool),
    Null,
}

pub struct Pipeline {
    pub stages: Vec<Stage>,
    pub stdin: StdinSrc,
    pub stdout: OutDest,
    pub capture_stderr: bool,
    pub cwd: Option<String>,
    pub deadline: Option<Instant>,
}

pub struct Outcome {
    pub codes: Vec<i32>,
    pub out: Vec<u8>,
    pub err: Vec<u8>,
}

impl Outcome {
    /// Exit code of the pipeline: the rightmost non-zero stage, or 0.
    pub fn code(&self) -> i32 {
        self.codes.iter().rev().copied().find(|c| *c != 0).unwrap_or(0)
    }
    /// Index of the stage that determined `code()`.
    pub fn failed_stage(&self) -> Option<usize> {
        self.codes.iter().rposition(|c| *c != 0)
    }
}

pub fn is_null_path(p: &str) -> bool {
    p == "/dev/null" || p.eq_ignore_ascii_case("nul")
}

fn open_out(path: &str, append: bool) -> Result<File, BalmError> {
    if let Some(parent) = Path::new(path).parent() {
        if !parent.as_os_str().is_empty() {
            let _ = std::fs::create_dir_all(parent);
        }
    }
    let mut o = OpenOptions::new();
    o.write(true).create(true);
    if append {
        o.append(true);
    } else {
        o.truncate(true);
    }
    o.open(path)
        .map_err(|e| BalmError::new(format!("cannot open '{}' for writing: {}", path, e)).kind("io"))
}

fn os_err(what: &str, e: std::io::Error) -> BalmError {
    BalmError::new(format!("{}: {}", what, e)).kind("io")
}

/// The id of this process. (WebAssembly has no processes: asking for the id there is a panic.)
pub fn process_id() -> u32 {
    if cfg!(target_family = "wasm") {
        1
    } else {
        std::process::id()
    }
}

/// The directory for temporary files.
pub fn temp_root() -> PathBuf {
    if cfg!(target_family = "wasm") {
        PathBuf::from("/tmp")
    } else {
        std::env::temp_dir()
    }
}

// ------------------------------------------------------------- resolution

/// Find an executable the way a shell would: PATH search, plus PATHEXT on Windows.
/// The name `balm` is always this interpreter, installed on PATH or not: a script that runs
/// `$ balm other.balm` gets the Balm that is running it.
pub fn which(name: &str) -> Option<PathBuf> {
    if name.is_empty() {
        return None;
    }
    let is_self = name == "balm" || (cfg!(windows) && (name.eq_ignore_ascii_case("balm") || name.eq_ignore_ascii_case("balm.exe")));
    if is_self {
        if let Ok(me) = std::env::current_exe() {
            return Some(me);
        }
    }
    let has_sep = name.contains('/') || (cfg!(windows) && name.contains('\\'));
    if has_sep {
        return executable_at(Path::new(name));
    }
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        if dir.as_os_str().is_empty() {
            continue;
        }
        if let Some(p) = executable_at(&dir.join(name)) {
            return Some(p);
        }
    }
    None
}

#[cfg(windows)]
fn executable_at(base: &Path) -> Option<PathBuf> {
    if base.extension().is_some() && base.is_file() {
        return Some(base.to_path_buf());
    }
    let exts = std::env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".to_string());
    for ext in exts.split(';').filter(|e| !e.is_empty()) {
        let mut s = base.as_os_str().to_os_string();
        s.push(ext);
        let p = PathBuf::from(s);
        if p.is_file() {
            return Some(p);
        }
    }
    None
}

/// WebAssembly: there are no programs.
#[cfg(not(any(windows, unix)))]
fn executable_at(_base: &Path) -> Option<PathBuf> {
    None
}

#[cfg(unix)]
fn executable_at(base: &Path) -> Option<PathBuf> {
    use std::os::unix::fs::PermissionsExt;
    let meta = std::fs::metadata(base).ok()?;
    if meta.is_file() && meta.permissions().mode() & 0o111 != 0 {
        Some(base.to_path_buf())
    } else {
        None
    }
}

fn not_found_hint(name: &str) -> Option<&'static str> {
    Some(match name {
        "cd" => "`cd` is a function in Balm: cd(\"path\")",
        "echo" | "printf" => "print text with print(\"...\")",
        "export" | "set" | "setenv" => "set environment variables with: env.NAME = \"value\"",
        "unset" => "remove an environment variable with: env.NAME = null",
        "exit" => "exit with: exit(code)",
        "source" | "." => "load another script with: let lib = import(\"file.balm\")",
        "cat" | "type" => "read a file with read(path), or print it: print(read(path))",
        "ls" | "dir" => "list a directory with ls(path), or find files with glob(\"**/*.rs\")",
        "rm" | "del" | "rmdir" => "delete files or directories with rm(path)",
        "cp" | "copy" => "copy with cp(src, dst)",
        "mv" | "move" | "ren" => "move or rename with mv(src, dst)",
        "mkdir" | "md" => "create directories with mkdir(path)",
        "pwd" => "get the working directory with cwd()",
        "touch" => "create or update a file with touch(path)",
        "which" | "where" => "find a program with which(\"name\")",
        "sleep" => "pause with sleep(seconds)",
        "grep" | "findstr" => "search files with grep(pattern, paths), or text with re_find_all(text, pattern)",
        "test" | "[" | "[[" => "test paths with exists(path), is_file(path), is_dir(path)",
        "read" => "read a line from the user with input(\"prompt\")",
        "alias" | "unalias" => "define a function instead: fn name() { ... }",
        "true" | "false" => "use the values `true` and `false` directly",
        "head" | "tail" => "slice lines with read_lines(path)[..10] or read_lines(path)[-10..]",
        "wc" => "count with len(read_lines(path)) or len(text)",
        "date" => "format the time with date(\"%Y-%m-%d\")",
        "curl" | "wget" => "make HTTP requests with fetch(url) or download(url, path)",
        _ => return None,
    })
}

/// Commands of a shell that change the shell itself: its directory, variables, aliases. A program
/// cannot do that for the script that starts it, yet macOS ships programs with these names
/// (`/usr/bin/cd` changes the directory of nothing and reports success). Never run one in place
/// of the Balm function: the name is reported as not found, with the function to use.
fn shell_only(name: &str) -> bool {
    matches!(name, "cd" | "export" | "unset" | "alias" | "unalias" | "source" | "." | "exit" | "read")
}

pub fn resolve(name: &str) -> Result<PathBuf, BalmError> {
    if cfg!(target_family = "wasm") {
        return Err(BalmError::new(format!("cannot run `{}`: there are no programs to run in a browser", name))
            .kind("command")
            .with("code", crate::value::Value::Int(127))
            .with("cmd", crate::value::Value::str(name))
            .hint("everything else works in the playground (files live in memory); install Balm to run commands"));
    }
    match if shell_only(name) { None } else { which(name) } {
        Some(p) => Ok(p),
        None => {
            let mut e = BalmError::new(format!("command not found: {}", name))
                .kind("command")
                .with("code", crate::value::Value::Int(127))
                .with("cmd", crate::value::Value::str(name));
            if let Some(h) = not_found_hint(name) {
                e = e.hint(h);
            }
            Err(e)
        }
    }
}

/// Build a `Command` for a resolved program. `.balm` scripts run with this interpreter.
pub fn make_command(program: &Path, args: &[String]) -> Command {
    let is_balm = program.extension().map(|e| e.eq_ignore_ascii_case("balm")).unwrap_or(false);
    if is_balm {
        if let Ok(me) = std::env::current_exe() {
            let mut c = Command::new(me);
            c.arg(program);
            c.args(args);
            return c;
        }
    }
    let mut c = Command::new(program);
    c.args(args);
    c
}

/// Render an argv for messages, quoting arguments that need it.
pub fn display_argv(argv: &[String]) -> String {
    argv.iter()
        .map(|a| {
            if a.is_empty() {
                "''".to_string()
            } else if a.chars().all(|c| c.is_alphanumeric() || "-_./\\:=+,@%~".contains(c)) {
                a.clone()
            } else if !a.contains('\'') {
                format!("'{}'", a)
            } else {
                format!("{:?}", a)
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

fn exit_code(st: ExitStatus, _non_last: bool) -> i32 {
    if let Some(c) = st.code() {
        return c;
    }
    #[cfg(unix)]
    {
        use std::os::unix::process::ExitStatusExt;
        if let Some(sig) = st.signal() {
            // A writer killed by SIGPIPE because the reader finished early is not a failure.
            if _non_last && sig == 13 {
                return 0;
            }
            return 128 + sig;
        }
    }
    -1
}

pub fn timeout_error() -> BalmError {
    BalmError::new("timed out").kind("timeout")
}

// --------------------------------------------------------------- pipeline

pub fn run_pipeline(p: Pipeline) -> Result<Outcome, BalmError> {
    let n = p.stages.len();
    if cfg!(target_family = "wasm") {
        // nothing can be run there: say so before anything else (pipes, redirections) is set up
        resolve(&p.stages[0].argv[0])?;
    }
    let mut children: Vec<Child> = Vec::with_capacity(n);
    let mut prev: Option<std::io::PipeReader> = None;
    let mut out_reader: Option<std::io::PipeReader> = None;
    let (err_reader, err_writer) = if p.capture_stderr {
        let (r, w) = std::io::pipe().map_err(|e| os_err("cannot create pipe", e))?;
        (Some(r), Some(w))
    } else {
        (None, None)
    };
    let mut stdin_thread = None;
    let mut stdin_src = Some(p.stdin);

    for (i, st) in p.stages.iter().enumerate() {
        let spawned = (|| -> Result<Child, BalmError> {
            let program = resolve(&st.argv[0])?;
            let mut cmd = make_command(&program, &st.argv[1..]);
            if let Some(cwd) = &p.cwd {
                cmd.current_dir(cwd);
            }
            for (k, v) in &st.env {
                match v {
                    Some(v) => cmd.env(k, v),
                    None => cmd.env_remove(k),
                };
            }
            // stdin
            if i == 0 {
                match stdin_src.take().unwrap_or(StdinSrc::Inherit) {
                    StdinSrc::Inherit => {
                        cmd.stdin(Stdio::inherit());
                    }
                    StdinSrc::Null => {
                        cmd.stdin(Stdio::null());
                    }
                    StdinSrc::File(path) => {
                        let f = File::open(&path)
                            .map_err(|e| BalmError::new(format!("cannot open '{}' for reading: {}", path, e)).kind("io"))?;
                        cmd.stdin(f);
                    }
                    StdinSrc::Text(data) => {
                        let (r, mut w) = std::io::pipe().map_err(|e| os_err("cannot create pipe", e))?;
                        cmd.stdin(r);
                        stdin_thread = Some(std::thread::spawn(move || {
                            let _ = w.write_all(&data);
                        }));
                    }
                }
            } else if let Some(r) = prev.take() {
                cmd.stdin(r);
            }
            // stdout (and stderr when merged with 2>&1)
            let merge = matches!(st.stderr, ErrDest::ToStdout);
            let pipe_err = |e| os_err("cannot create pipe", e);
            if i + 1 < n {
                let (r, w) = std::io::pipe().map_err(pipe_err)?;
                if merge {
                    cmd.stderr(w.try_clone().map_err(pipe_err)?);
                }
                cmd.stdout(w);
                prev = Some(r);
            } else {
                match &p.stdout {
                    OutDest::Inherit => {
                        cmd.stdout(Stdio::inherit());
                        if merge {
                            cmd.stderr(std::io::stdout());
                        }
                    }
                    OutDest::Capture => {
                        let (r, w) = std::io::pipe().map_err(pipe_err)?;
                        if merge {
                            cmd.stderr(w.try_clone().map_err(pipe_err)?);
                        }
                        cmd.stdout(w);
                        out_reader = Some(r);
                    }
                    OutDest::File(path, append) => {
                        let f = open_out(path, *append)?;
                        if merge {
                            cmd.stderr(f.try_clone().map_err(pipe_err)?);
                        }
                        cmd.stdout(f);
                    }
                    OutDest::Null => {
                        cmd.stdout(Stdio::null());
                        if merge {
                            cmd.stderr(Stdio::null());
                        }
                    }
                }
            }
            if !merge {
                match &st.stderr {
                    ErrDest::Default => match &err_writer {
                        Some(w) => {
                            cmd.stderr(w.try_clone().map_err(pipe_err)?);
                        }
                        None => {
                            cmd.stderr(Stdio::inherit());
                        }
                    },
                    ErrDest::File(path, append) => {
                        cmd.stderr(open_out(path, *append)?);
                    }
                    ErrDest::Null => {
                        cmd.stderr(Stdio::null());
                    }
                    ErrDest::ToStdout => {}
                }
            }
            cmd.spawn().map_err(|e| {
                BalmError::new(format!("cannot run '{}': {}", st.argv[0], e))
                    .kind("command")
                    .with("code", crate::value::Value::Int(126))
                    .with("cmd", crate::value::Value::str(&st.argv[0]))
            })
        })();
        match spawned {
            Ok(c) => children.push(c),
            Err(e) => {
                for c in children.iter_mut() {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                return Err(e);
            }
        }
    }
    drop(err_writer);
    drop(prev);

    let reader = |r: Option<std::io::PipeReader>| {
        r.map(|mut r| {
            std::thread::spawn(move || {
                let mut v = Vec::new();
                let _ = r.read_to_end(&mut v);
                v
            })
        })
    };
    let out_t = reader(out_reader);
    let err_t = reader(err_reader);

    let mut codes = vec![0i32; n];
    match p.deadline {
        None => {
            for (i, c) in children.iter_mut().enumerate() {
                codes[i] = match c.wait() {
                    Ok(st) => exit_code(st, i + 1 < n),
                    Err(_) => -1,
                };
            }
        }
        Some(deadline) => {
            let mut done = vec![false; n];
            let mut nap = 1u64;
            loop {
                let mut all = true;
                for (i, c) in children.iter_mut().enumerate() {
                    if done[i] {
                        continue;
                    }
                    match c.try_wait() {
                        Ok(Some(st)) => {
                            codes[i] = exit_code(st, i + 1 < n);
                            done[i] = true;
                        }
                        Ok(None) => all = false,
                        Err(_) => {
                            codes[i] = -1;
                            done[i] = true;
                        }
                    }
                }
                if all {
                    break;
                }
                if Instant::now() >= deadline {
                    for c in children.iter_mut() {
                        let _ = c.kill();
                        let _ = c.wait();
                    }
                    return Err(timeout_error());
                }
                std::thread::sleep(Duration::from_millis(nap));
                nap = (nap * 2).min(20);
            }
        }
    }
    let out = out_t.map(|t| t.join().unwrap_or_default()).unwrap_or_default();
    let err = err_t.map(|t| t.join().unwrap_or_default()).unwrap_or_default();
    if let Some(t) = stdin_thread {
        let _ = t.join();
    }
    Ok(Outcome { codes, out, err })
}

/// Decode process output: lossy UTF-8 with trailing newlines removed.
pub fn decode_output(bytes: &[u8]) -> String {
    let s = String::from_utf8_lossy(bytes);
    s.trim_end_matches(['\n', '\r']).to_string()
}
