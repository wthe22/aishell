//! The dry run: `balm --dry-run` (also `-n`, or BALM_DRY_RUN=1 in the environment).
//!
//! In a dry run Balm reads as usual, but changes nothing and starts no program. Each step that
//! would change something is reported on stderr as one line, `dry run: <what>`, and skipped; the
//! script goes on as if the step had worked, and `crate::vfs` remembers the step, so that a
//! later one finds the file or directory an earlier one would have made. The list is the point:
//! it is what a real run would touch, to be read before the real run is made.
//!
//! It is a preview, not a sandbox. Every function that changes something asks `skip()` at the
//! place where it is about to act, with a description made from the very values it would act on,
//! so a difference between the list and what a real run does is a bug in Balm
//! (`dry_run_lists_what_a_real_run_changes` in tests/run.rs compares the two).
//!
//! Programs: Balm cannot know what a program does, so none is started, unless its command line
//! begins with words given with `--allow` (`--allow "git status"`). That is the caller's word
//! that such a command only reads, and it then really runs.

use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

/// `BALM_DRY_RUN=1` makes every run a dry run. A dry run sets it to `nested` for the programs it
/// starts, so that a Balm among them is a dry run too (one that leaves the last line to its parent).
const ENV: &str = "BALM_DRY_RUN";
/// The `--allow` commands, one per line, for the same reason.
const ENV_ALLOW: &str = "BALM_DRY_ALLOW";

static ON: AtomicBool = AtomicBool::new(false);
static NESTED: AtomicBool = AtomicBool::new(false);
static SKIPPED: AtomicUsize = AtomicUsize::new(0);
static RAN: AtomicUsize = AtomicUsize::new(0);
static ALLOWED: Mutex<Vec<Vec<String>>> = Mutex::new(Vec::new());
/// The directory the run started in: the report names paths inside it relative to it.
static START: OnceLock<String> = OnceLock::new();
static RELATIVE: AtomicBool = AtomicBool::new(false);

/// Take over what the environment says: `BALM_DRY_RUN=1` makes every run a dry run.
pub fn init() {
    START.get_or_init(|| std::env::current_dir().map(|d| crate::builtins::fs::abs_path(&d.to_string_lossy())).unwrap_or_default());
    match std::env::var(ENV) {
        Ok(v) if v == "nested" => {
            NESTED.store(true, Ordering::Relaxed);
            ON.store(true, Ordering::Relaxed);
        }
        Ok(v) if !v.is_empty() && v != "0" => enable(),
        _ => {}
    }
    if let Ok(list) = std::env::var(ENV_ALLOW) {
        let mut allowed = ALLOWED.lock().unwrap();
        allowed.extend(list.lines().map(words).filter(|w| !w.is_empty()));
    }
}

pub fn enable() {
    ON.store(true, Ordering::Relaxed);
    std::env::set_var(ENV, "nested");
}

/// Is this a Balm that a dry run started?
pub fn nested() -> bool {
    NESTED.load(Ordering::Relaxed)
}

pub fn on() -> bool {
    ON.load(Ordering::Relaxed)
}

/// How many steps were reported instead of carried out.
pub fn skipped() -> usize {
    SKIPPED.load(Ordering::Relaxed)
}

/// How many allowed commands really ran.
pub fn ran() -> usize {
    RAN.load(Ordering::Relaxed)
}

fn words(command: &str) -> Vec<String> {
    command.split_whitespace().map(|w| w.to_string()).collect()
}

/// `--allow <command>`: a command line beginning with these words may run in a dry run.
/// False if there are no words.
pub fn allow(command: &str) -> bool {
    let pattern = words(command);
    if pattern.is_empty() {
        return false;
    }
    let mut allowed = ALLOWED.lock().unwrap();
    allowed.push(pattern);
    let lines: Vec<String> = allowed.iter().map(|p| p.join(" ")).collect();
    std::env::set_var(ENV_ALLOW, lines.join("\n"));
    true
}

/// An allowed program needs the directory it would run in. None: that directory is there.
/// Some(text): it is one that an earlier step of this dry run would have made (the script did
/// `mkdir` and `cd`), so the program is listed like one that is not allowed, with this text.
pub fn no_place_to_run(cwd: Option<&str>) -> Option<String> {
    let dir = match crate::vfs::cwd() {
        Some(dir) => dir,
        None => match cwd {
            Some(dir) if !matches!(crate::vfs::seen(dir), crate::vfs::Seen::Disk) => crate::builtins::fs::abs_path(dir),
            _ => return None,
        },
    };
    Some(format!(" (allowed, but not started: {} is only there in a real run)", path(&dir)))
}

/// In a dry run: report the step and return true, and the caller leaves it out. Otherwise false.
/// `what` starts with a verb and names what is touched: `delete D:/work/build (directory, 3 files)`.
pub fn skip(what: impl FnOnce() -> String) -> bool {
    if !on() {
        return false;
    }
    SKIPPED.fetch_add(1, Ordering::Relaxed);
    say(&what());
    true
}

/// A path as the report shows it: relative to the directory the run started in when it is inside
/// that directory (a `cd()` in the script does not change what it is relative to), else absolute.
pub fn path(p: &str) -> String {
    let abs = crate::builtins::fs::abs_path(p);
    let Some(start) = START.get().filter(|s| !s.is_empty()) else { return abs };
    let inside = match abs.get(..start.len()) {
        Some(head) if cfg!(windows) => head.eq_ignore_ascii_case(start),
        Some(head) => head == start,
        None => false,
    };
    let rest = if inside { &abs[start.len()..] } else { "" };
    if inside && rest.is_empty() {
        RELATIVE.store(true, Ordering::Relaxed);
        ".".to_string()
    } else if inside && rest.starts_with('/') && !start.ends_with('/') {
        RELATIVE.store(true, Ordering::Relaxed);
        rest[1..].to_string()
    } else if inside && start.ends_with('/') {
        // the run started in a root directory
        RELATIVE.store(true, Ordering::Relaxed);
        rest.to_string()
    } else {
        abs
    }
}

/// A line of the dry run's own report.
pub fn say(text: &str) {
    let _ = std::io::stdout().flush();
    if crate::builtins::core::use_color(std::io::stderr().is_terminal()) {
        eprintln!("\x1b[33mdry run:\x1b[0m {}", text);
    } else {
        eprintln!("dry run: {}", text);
    }
}

/// The name a program is compared by: without `.exe` and the like on Windows, where case does
/// not matter either.
fn program_name(name: &str) -> String {
    if !cfg!(windows) {
        return name.to_string();
    }
    let lower = name.to_lowercase().replace('\\', "/");
    for ext in [".exe", ".cmd", ".bat", ".com"] {
        if let Some(stem) = lower.strip_suffix(ext) {
            return stem.to_string();
        }
    }
    lower
}

fn matches(pattern: &[String], argv: &[String]) -> bool {
    // a path is compared as it is written, so allowing `git` never allows `./git`
    argv.len() >= pattern.len() && program_name(&pattern[0]) == program_name(&argv[0]) && pattern[1..] == argv[1..pattern.len()]
}

/// May this command really run although this is a dry run?
pub fn may_run(argv: &[String]) -> bool {
    !argv.is_empty() && ALLOWED.lock().unwrap().iter().any(|pattern| matches(pattern, argv))
}

/// Count an allowed command that really runs.
pub fn count_run() {
    RAN.fetch_add(1, Ordering::Relaxed);
}

/// The last line of a dry run.
pub fn summary() -> String {
    let steps = match skipped() {
        0 => "nothing would have been changed".to_string(),
        1 => "the 1 step listed above was not carried out".to_string(),
        n => format!("the {} steps listed above were not carried out", n),
    };
    let ran = match ran() {
        0 => String::new(),
        1 => "; 1 allowed command really ran".to_string(),
        n => format!("; {} allowed commands really ran", n),
    };
    let base = match START.get() {
        Some(start) if RELATIVE.load(Ordering::Relaxed) => format!(" (paths are relative to {})", start),
        _ => String::new(),
    };
    format!("{}{}{}", steps, ran, base)
}

/// What to add under an error in a dry run: a skipped step may be why a later one failed.
pub fn error_note() -> Option<String> {
    if !on() || skipped() == 0 {
        return None;
    }
    Some(format!(
        "note: this is a dry run. {} before this {} only listed, not carried out, which may be what failed here.",
        match skipped() {
            1 => "The 1 step".to_string(),
            n => format!("The {} steps", n),
        },
        if skipped() == 1 { "was" } else { "were" }
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(words: &[&str]) -> Vec<String> {
        words.iter().map(|w| w.to_string()).collect()
    }

    #[test]
    fn allowed_commands_match_by_their_first_words() {
        let status = v(&["git", "status"]);
        assert!(matches(&status, &v(&["git", "status"])));
        assert!(matches(&status, &v(&["git", "status", "--short"])));
        assert!(!matches(&status, &v(&["git", "push"])));
        assert!(!matches(&status, &v(&["git"])));
        assert!(!matches(&status, &v(&["./git", "status"])));
        assert!(!matches(&v(&["git"]), &v(&["tools/git", "status"])));
        assert!(matches(&v(&["tools/git"]), &v(&["tools/git", "status"])));
        // on Windows `git.exe` and `GIT` are the same program; elsewhere they are other names
        assert_eq!(matches(&status, &v(&["GIT.EXE", "status"])), cfg!(windows));
        assert_eq!(matches(&v(&["tools\\git"]), &v(&["tools/git"])), cfg!(windows));
    }
}
