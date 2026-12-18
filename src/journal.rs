//! What Balm writes down about its own use, for whoever improves it:
//!
//! - notes left on purpose with `balm feedback <text>`  ->  $BALM_HOME/feedback.jsonl
//! - one line per run, only when $BALM_LOG asks for it  ->  $BALM_HOME/runs.jsonl
//!
//! $BALM_HOME defaults to ~/.balm. Both files are JSON lines and stay on the machine: nothing
//! here ever opens a connection. Logging must never change what a run does: it starts no
//! program, prints nothing, and a line that cannot be written is dropped silently.

use crate::builtins;
use crate::error::{locate, BalmError};
use crate::json;
use crate::value::Value;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::io::{IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;

/// How much of a program's text a log line keeps.
const MAX_SOURCE: usize = 6000;
/// How many errors of one run (a long interactive session can have many).
const MAX_ERRORS: usize = 30;

struct Run {
    path: PathBuf,
    started: Instant,
    mode: &'static str,
    target: String,
    args: usize,
    source: Option<String>,
    errors: Vec<Value>,
}

thread_local! {
    /// The run being logged, if logging is on.
    static RUN: RefCell<Option<Run>> = const { RefCell::new(None) };
}

/// Where Balm keeps its own files.
pub fn home() -> PathBuf {
    match std::env::var("BALM_HOME") {
        Ok(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => Path::new(&builtins::fs::home_dir()).join(".balm"),
    }
}

/// $BALM_LOG: unset, empty or 0 = no log (the default); 1 = $BALM_HOME/runs.jsonl; anything
/// else is the file to write to.
fn log_path() -> Option<PathBuf> {
    match std::env::var("BALM_LOG") {
        Ok(v) if v.is_empty() || v == "0" => None,
        Ok(v) if v == "1" => Some(home().join("runs.jsonl")),
        Ok(v) => Some(PathBuf::from(v)),
        Err(_) => None,
    }
}

pub(crate) fn record(fields: Vec<(&str, Value)>) -> Value {
    let mut map = IndexMap::new();
    for (key, value) in fields {
        map.insert(key.to_string(), value);
    }
    Value::record(map)
}

/// The fields every line starts with: when, which Balm, where.
pub(crate) fn header() -> Vec<(&'static str, Value)> {
    let now = chrono::Local::now();
    let cwd = std::env::current_dir().map(|d| builtins::fs::slash(&d.to_string_lossy())).unwrap_or_default();
    vec![
        ("time", Value::Float((now.timestamp_millis() as f64) / 1000.0)),
        ("date", Value::str(now.format("%Y-%m-%d %H:%M:%S").to_string())),
        ("version", Value::str(env!("CARGO_PKG_VERSION"))),
        ("os", Value::str(std::env::consts::OS)),
        ("cwd", Value::str(cwd)),
    ]
}

/// Add one JSON line to a file, creating the file and its directory if needed.
pub(crate) fn append(path: &Path, line: &Value) -> std::io::Result<()> {
    let mut text = json::to_string(line, None).map_err(std::io::Error::other)?;
    text.push('\n');
    if let Some(dir) = path.parent() {
        if !dir.as_os_str().is_empty() {
            std::fs::create_dir_all(dir)?;
        }
    }
    // one write of the whole line, in append mode: lines of programs running at once do not mix
    std::fs::OpenOptions::new().create(true).append(true).open(path)?.write_all(text.as_bytes())
}

fn clip(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!("{}\n... ({} more bytes)", &text[..end], text.len() - end)
}

// ------------------------------------------------------------------ the run log

/// Start the log line of this run, if $BALM_LOG asks for one. `argv` is the command line
/// without the program name.
pub fn begin(argv: &[String]) {
    let Some(path) = log_path() else { return };
    let first = argv.first().map(|s| s.as_str());
    let rest = || argv[1..].join(" ");
    let (mode, target, args) = match first {
        // leaving a note is not a run worth a line of its own
        Some("feedback") => return,
        // whether sessions read the known issues is worth knowing; what they wrote is in issues.jsonl
        Some("issues") => ("issues", argv.get(1).cloned().unwrap_or_default(), 0),
        None if std::io::stdin().is_terminal() => ("shell", String::new(), 0),
        None => ("stdin", String::new(), 0),
        Some("-i") | Some("--interactive") => ("shell", String::new(), 0),
        Some("help") => ("help", rest(), 0),
        Some("cheatsheet") => ("cheatsheet", rest(), 0),
        Some("tutorial") => ("tutorial", rest(), 0),
        Some("-c") => ("code", String::new(), argv.len().saturating_sub(2)),
        Some("-") => ("stdin", String::new(), argv.len() - 1),
        Some("--check") => ("check", rest(), 0),
        Some(flag) if flag.starts_with('-') => ("option", flag.to_string(), 0),
        Some(script) => ("script", builtins::fs::slash(script), argv.len() - 1),
    };
    RUN.with(|run| {
        *run.borrow_mut() = Some(Run { path, started: Instant::now(), mode, target, args, source: None, errors: Vec::new() });
    });
}

/// The text of the program that is run.
pub fn source(text: &str) {
    RUN.with(|run| {
        if let Some(run) = run.borrow_mut().as_mut() {
            if run.source.is_none() {
                run.source = Some(clip(text, MAX_SOURCE));
            }
        }
    });
}

/// An error that was shown to the user.
pub fn error(e: &BalmError) {
    RUN.with(|run| {
        let mut run = run.borrow_mut();
        let Some(run) = run.as_mut() else { return };
        if run.errors.len() >= MAX_ERRORS {
            return;
        }
        let mut fields = vec![("kind", Value::str(&e.kind)), ("msg", Value::str(clip(&e.msg, 2000)))];
        if let Some(hint) = &e.hint {
            fields.push(("hint", Value::str(clip(hint, 1000))));
        }
        if let Some((file, line, col, text)) = e.span.and_then(locate) {
            fields.push(("at", Value::str(format!("{}:{}:{}", file, line, col))));
            fields.push(("line", Value::str(clip(&text, 500))));
        }
        run.errors.push(record(fields));
    });
}

/// A problem that was reported without an error value (a help topic that does not exist, a
/// script that cannot be read).
pub fn problem(kind: &str, msg: &str) {
    error(&BalmError::new(msg).kind(kind));
}

/// Write the line of this run.
pub fn finish(exit: i32) {
    let Some(run) = RUN.with(|run| run.borrow_mut().take()) else { return };
    let mut fields = header();
    fields.push(("mode", Value::str(run.mode)));
    fields.push(("target", Value::str(&run.target)));
    fields.push(("args", Value::Int(run.args as i64)));
    fields.push(("ms", Value::Int(run.started.elapsed().as_millis() as i64)));
    fields.push(("exit", Value::Int(exit as i64)));
    if crate::dry::on() {
        // a dry run: how many steps it listed instead of carrying them out
        fields.push(("dry_run", Value::Int(crate::dry::skipped() as i64)));
    }
    fields.push(("errors", Value::list(run.errors)));
    if let Some(source) = run.source {
        fields.push(("source", Value::str(source)));
    }
    let _ = append(&run.path, &record(fields));
}

// ------------------------------------------------------------------- the notes

/// `balm feedback <text>`: keep a note. The text is the arguments, or stdin when there are none.
/// Returns the exit code.
pub fn feedback(words: &[String]) -> i32 {
    let path = home().join("feedback.jsonl");
    let shown = builtins::fs::slash(&path.to_string_lossy());
    let count = || std::fs::read_to_string(&path).map(|t| t.lines().filter(|l| !l.trim().is_empty()).count()).unwrap_or(0);
    let mut text = words.join(" ");
    if words.is_empty() && !std::io::stdin().is_terminal() {
        if let Err(e) = std::io::stdin().read_to_string(&mut text) {
            eprintln!("balm: cannot read the note from stdin: {}", e);
            return 2;
        }
    }
    let text = builtins::core::without_bom(&text).trim();
    if text.is_empty() {
        println!(
            "balm feedback <text>    leave a note about Balm for whoever improves it:
                        what got in the way, what was missing, what worked well.
                        Long notes can come from stdin:  balm feedback < note.txt

{} so far, in {}
(they stay on this machine: nothing is sent anywhere)",
            match count() {
                1 => "1 note".to_string(),
                n => format!("{} notes", n),
            },
            shown
        );
        return if words.is_empty() { 0 } else { 2 };
    }
    let mut fields = header();
    fields.push(("text", Value::str(text)));
    match append(&path, &record(fields)) {
        Ok(()) => {
            println!("noted ({} in {})", if count() == 1 { "1 note".to_string() } else { format!("{} notes", count()) }, shown);
            0
        }
        Err(e) => {
            eprintln!("balm: cannot write the note to {}: {}", shown, e);
            1
        }
    }
}
