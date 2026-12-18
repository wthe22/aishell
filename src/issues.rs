//! `balm issues`: the known problems of Balm, which agent sessions tell each other about between
//! the moment one of them runs into a problem and the moment a balm with the fix is installed.
//!
//! One file, $BALM_HOME/issues.jsonl, that only grows: every line is an event about one numbered
//! issue (`add`, `seen`, `resolve`, `drop`), so sessions writing at the same time never lose each
//! other's lines. `resolve` is run with a balm that has the fix and records when that binary was
//! built: every binary built from then on has the fix and stops listing the issue, while an older
//! one (the installed copy, until it is reinstalled) keeps showing it, workaround included.
//! A `seen` from a binary that should have the fix says the fix did not work (or that `resolve`
//! was run with the wrong binary): the issue is open again. That is also how a resolve is undone.

use crate::builtins;
use crate::journal;
use crate::json;
use crate::term;
use crate::value::Value;
use std::io::IsTerminal;
use std::path::PathBuf;

const KINDS: [&str; 3] = ["bug", "gotcha", "docs"];
const ADD: &str = "balm issues add '<bug|gotcha|docs>: <the problem>' '<what to do instead>'";

pub fn usage() -> &'static str {
    "balm issues                    known problems of this balm, each with what to do instead
balm issues add '<kind>: <problem>' '<what to do instead>'
                               tell other sessions about a problem; <kind> is bug, gotcha or docs
balm issues seen <n> ['<remark>']
                               you ran into issue <n> too; the remark says what else you saw.
                               Seen with a balm that should have the fix, <n> is open again
balm issues resolve <n> '<what changed>'
                               for whoever fixes Balm, run with the balm that has the fix:
                               binaries built from then on stop listing issue <n>
balm issues drop <n> '<why>'   issue <n> is not a problem of Balm (a mistake, a duplicate)
balm issues --all              every issue, also those fixed in this balm and dropped ones"
}

fn path() -> PathBuf {
    journal::home().join("issues.jsonl")
}

struct Issue {
    id: i64,
    problem: String,
    instead: String,
    date: String,
    version: String,
    /// (date, remark) of each `seen`
    seen: Vec<(String, String)>,
    /// (when the binary with the fix was built, in ms, date, what changed)
    resolved: Option<(i64, String, String)>,
    /// (date, what changed) of a resolve that a later `seen`, from a binary with that change,
    /// showed to be no fix
    came_back: Option<(String, String)>,
    /// (date, why)
    dropped: Option<(String, String)>,
}

enum State {
    Open,
    /// fixed in the source, but after this binary was built
    FixedLater,
    FixedHere,
    Dropped,
}

impl Issue {
    fn state(&self, this_build: Option<i64>) -> State {
        if self.dropped.is_some() {
            return State::Dropped;
        }
        match (&self.resolved, this_build) {
            (None, _) => State::Open,
            (Some((built, _, _)), Some(this)) if this >= *built => State::FixedHere,
            (Some(_), _) => State::FixedLater,
        }
    }
}

fn field(event: &Value, key: &str) -> Option<Value> {
    match event {
        Value::Record(r) => r.borrow().get(key).cloned(),
        _ => None,
    }
}

fn text(event: &Value, key: &str) -> String {
    match field(event, key) {
        Some(Value::Str(s)) => s.to_string(),
        _ => String::new(),
    }
}

fn int(event: &Value, key: &str) -> Option<i64> {
    match field(event, key) {
        Some(Value::Int(n)) => Some(n),
        Some(Value::Float(f)) => Some(f as i64),
        _ => None,
    }
}

/// Every issue, with all that happened to it. A line that is not an event is skipped.
fn load() -> Vec<Issue> {
    let content = std::fs::read_to_string(path()).unwrap_or_default();
    let mut issues: Vec<Issue> = Vec::new();
    for line in content.lines().filter(|l| !l.trim().is_empty()) {
        let Ok(event) = json::parse(line) else { continue };
        let Some(id) = int(&event, "id") else { continue };
        let date = text(&event, "date");
        if text(&event, "op") == "add" {
            if !issues.iter().any(|i| i.id == id) {
                issues.push(Issue {
                    id,
                    problem: text(&event, "problem"),
                    instead: text(&event, "instead"),
                    date,
                    version: text(&event, "version"),
                    seen: Vec::new(),
                    resolved: None,
                    came_back: None,
                    dropped: None,
                });
            }
            continue;
        }
        let Some(issue) = issues.iter_mut().find(|i| i.id == id) else { continue };
        match text(&event, "op").as_str() {
            "seen" => {
                // run into with a binary that has the change: the change did not fix it
                let has_fix = matches!((&issue.resolved, int(&event, "built")), (Some((built, _, _)), Some(seen_with)) if seen_with >= *built);
                if has_fix {
                    issue.came_back = issue.resolved.take().map(|(_, date, change)| (date, change));
                }
                issue.seen.push((date, text(&event, "remark")));
            }
            "resolve" => issue.resolved = Some((int(&event, "built").unwrap_or(i64::MAX), date, text(&event, "change"))),
            "drop" => issue.dropped = Some((date, text(&event, "why"))),
            _ => {}
        }
    }
    issues
}

/// When the running binary was built (the time its file was last written), in milliseconds.
fn this_build() -> Option<i64> {
    let modified = std::env::current_exe().ok()?.metadata().ok()?.modified().ok()?;
    Some(modified.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64)
}

fn date_of(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|t| t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M").to_string())
        .unwrap_or_else(|| "?".to_string())
}

fn day(date: &str) -> &str {
    date.get(..10).unwrap_or(date)
}

/// How many issues the note after the cheat sheet spells out.
const NOTED: usize = 8;

/// What `balm cheatsheet` adds on stderr: the issues that `balm issues` lists for this binary,
/// each with what to do instead. Whoever reads the cheat sheet is about to write Balm, and a
/// warning that takes a second command to read is a warning that is skipped. None without issues.
pub fn note() -> Option<String> {
    let this = this_build();
    let issues = load();
    let open: Vec<&Issue> = issues.iter().filter(|i| matches!(i.state(this), State::Open | State::FixedLater)).collect();
    if open.is_empty() {
        return None;
    }
    let mut out = format!(
        "note: {} of this balm, found by other sessions and not fixed in it yet:\n",
        if open.len() == 1 { "1 known issue".to_string() } else { format!("{} known issues", open.len()) }
    );
    for issue in open.iter().take(NOTED) {
        out.push_str(&format!("  #{} {}\n     instead: {}\n", issue.id, issue.problem, issue.instead.replace('\n', "\n     ")));
    }
    if open.len() > NOTED {
        out.push_str(&format!("  ... and {} more\n", open.len() - NOTED));
    }
    out.push_str("`balm issues` has the details, and how to add one or to say that you ran into one too");
    Some(out)
}

/// `balm issues ...`. Returns the exit code.
pub fn main(argv: &[String]) -> i32 {
    let words: Vec<&str> = argv.iter().map(|s| s.as_str()).collect();
    match words.as_slice() {
        [] => list(false),
        ["--all"] => list(true),
        ["-h" | "--help" | "help"] => {
            println!("{}", usage());
            0
        }
        ["add", problem, instead] => add(problem, instead),
        ["add", ..] => wrong("add needs two arguments: the problem, and what to do instead"),
        ["seen", n] => seen(n, ""),
        ["seen", n, remark] => seen(n, remark),
        ["resolve", n, change] => resolve(n, change),
        ["drop", n, why] => drop_issue(n, why),
        [op @ ("seen" | "resolve" | "drop"), ..] => wrong(&format!("wrong arguments for `balm issues {}`", op)),
        [other, ..] => wrong(&format!("unknown: balm issues {}", other)),
    }
}

/// A command line that `balm issues` does not understand: the problem, then all it understands.
fn wrong(problem: &str) -> i32 {
    eprintln!("balm: {}\n\n{}", problem, usage());
    2
}

/// A command line it understands, with something missing in what it says.
fn refuse(problem: &str) -> i32 {
    eprintln!("balm: {}", problem);
    2
}

fn write(fields: Vec<(&str, Value)>) -> Result<(), i32> {
    let mut line = journal::header();
    line.extend(fields);
    journal::append(&path(), &journal::record(line)).map_err(|e| {
        eprintln!("balm: cannot write to {}: {}", builtins::fs::slash(&path().to_string_lossy()), e);
        1
    })
}

fn add(problem: &str, instead: &str) -> i32 {
    let problem = problem.trim();
    let instead = instead.trim();
    // the kind is spelled in lower case, however it was typed: `BUG:` is `bug:`
    let problem = match problem.split_once(':').map(|(k, rest)| (k.trim().to_lowercase(), rest.trim())) {
        Some((kind, rest)) if KINDS.contains(&kind.as_str()) && !rest.is_empty() => format!("{}: {}", kind, rest),
        _ => return refuse(&format!("the problem must begin with its kind, `bug:`, `gotcha:` or `docs:`:\n  {}", ADD)),
    };
    let problem = problem.as_str();
    if instead.is_empty() {
        return refuse(&format!("say what to do instead, or 'no workaround known':\n  {}", ADD));
    }
    let issues = load();
    if let Some(known) = issues.iter().find(|i| i.problem.to_lowercase() == problem.to_lowercase() && i.dropped.is_none()) {
        println!("already known as issue #{}: if you ran into it, `balm issues seen {}`", known.id, known.id);
        return 0;
    }
    let mut id = issues.iter().map(|i| i.id).max().unwrap_or(0) + 1;
    // Two sessions adding at the same moment both take the same number, and the reader keeps
    // the first line with it. So look: if the number went to the other one, add again.
    for _ in 0..5 {
        if let Err(code) = write(vec![
            ("op", Value::str("add")),
            ("id", Value::Int(id)),
            ("problem", Value::str(problem)),
            ("instead", Value::str(instead)),
        ]) {
            return code;
        }
        let now = load();
        if now.iter().any(|i| i.id == id && i.problem == problem) {
            break;
        }
        id = now.iter().map(|i| i.id).max().unwrap_or(id) + 1;
    }
    println!("added issue #{}: every session sees it in `balm issues` until a fixed balm is installed", id);
    0
}

/// The issue numbered `n`, or the exit code of the error that was reported.
fn find(n: &str) -> Result<Issue, i32> {
    let id: i64 = match n.trim_start_matches('#').parse() {
        Ok(id) => id,
        Err(_) => return Err(refuse(&format!("an issue number was expected, not {}", n))),
    };
    match load().into_iter().find(|i| i.id == id) {
        Some(issue) => Ok(issue),
        None => {
            eprintln!("balm: there is no issue #{} (`balm issues --all` lists every one)", id);
            Err(2)
        }
    }
}

fn seen(n: &str, remark: &str) -> i32 {
    let issue = match find(n) {
        Ok(issue) => issue,
        Err(code) => return code,
    };
    if let Some((date, why)) = &issue.dropped {
        return refuse(&format!(
            "issue #{} was dropped on {} ({}); if it is a problem of Balm after all, add it again:\n  {}",
            issue.id,
            day(date),
            why,
            ADD
        ));
    }
    let this = this_build();
    let mut fields = vec![("op", Value::str("seen")), ("id", Value::Int(issue.id)), ("remark", Value::str(remark.trim()))];
    if let Some(built) = this {
        fields.push(("built", Value::Int(built)));
    }
    if let Err(code) = write(fields) {
        return code;
    }
    let times = issue.seen.len() + 1;
    println!("noted: issue #{} was run into again ({} {})", issue.id, times, if times == 1 { "time" } else { "times" });
    if let (State::FixedHere, Some((_, date, change))) = (issue.state(this), &issue.resolved) {
        println!("it was taken to be fixed in this balm ({}: {}): it is open again, for every session", day(date), change);
    }
    0
}

fn resolve(n: &str, change: &str) -> i32 {
    let issue = match find(n) {
        Ok(issue) => issue,
        Err(code) => return code,
    };
    if change.trim().is_empty() {
        return refuse("say what changed, e.g. 'split of an empty string is now []'");
    }
    let Some(built) = this_build() else {
        eprintln!("balm: cannot tell when this balm was built, so not which builds have the fix");
        return 1;
    };
    if let Err(code) = write(vec![
        ("op", Value::str("resolve")),
        ("id", Value::Int(issue.id)),
        ("change", Value::str(change.trim())),
        ("built", Value::Int(built)),
    ]) {
        return code;
    }
    let exe = std::env::current_exe().map(|p| builtins::fs::slash(&p.to_string_lossy())).unwrap_or_default();
    println!(
        "issue #{} resolved: taken to be fixed in this balm ({}, built {}) and every balm built later;\n\
         older ones, such as an installed copy that has not been reinstalled, still list it.\n\
         Wrong binary, or not fixed after all? `balm issues seen {} '<why>'` with this balm opens it again",
        issue.id,
        exe,
        date_of(built),
        issue.id
    );
    0
}

fn drop_issue(n: &str, why: &str) -> i32 {
    let issue = match find(n) {
        Ok(issue) => issue,
        Err(code) => return code,
    };
    if why.trim().is_empty() {
        return refuse("say why the issue is dropped, e.g. 'a mistake in the script' or 'same as #2'");
    }
    if let Err(code) = write(vec![("op", Value::str("drop")), ("id", Value::Int(issue.id)), ("why", Value::str(why.trim()))]) {
        return code;
    }
    println!("issue #{} dropped: no balm lists it any more", issue.id);
    0
}

fn list(all: bool) -> i32 {
    let color = builtins::core::use_color(std::io::stdout().is_terminal());
    let bold = |s: &str| if color { term::paint("1", s) } else { s.to_string() };
    let dim = |s: &str| if color { term::paint("2", s) } else { s.to_string() };
    let this = this_build();
    let built = this.map(|ms| format!(", built {}", date_of(ms))).unwrap_or_default();
    let issues = load();
    let shown: Vec<&Issue> = issues.iter().filter(|i| all || matches!(i.state(this), State::Open | State::FixedLater)).collect();
    let version = env!("CARGO_PKG_VERSION");
    if shown.is_empty() {
        let hidden = issues.len();
        println!("No known issues in this balm ({}{}).", version, built);
        if hidden > 0 {
            println!("{}", dim(&format!("({} fixed in it or dropped: `balm issues --all`)", hidden)));
        }
        println!("Found one? {}", ADD);
        return 0;
    }
    println!(
        "{} of this balm ({}{}), reported by agent sessions.\nCheck here before you blame your script; each says what to do instead.\n",
        if all { "Every issue" } else { "Known issues" },
        version,
        built
    );
    for issue in shown {
        println!("{}", bold(&format!("#{} {}", issue.id, issue.problem)));
        println!("   instead: {}", issue.instead.replace('\n', "\n   "));
        let mut meta = format!("reported {} (balm {})", day(&issue.date), issue.version);
        let n = issue.seen.len();
        if n > 0 {
            meta.push_str(&format!("; run into again {} {}", n, if n == 1 { "time" } else { "times" }));
        }
        if let Some((_, remark)) = issue.seen.iter().rev().find(|(_, remark)| !remark.is_empty()) {
            meta.push_str(&format!(", latest remark: {}", remark));
        }
        println!("   {}", dim(&meta));
        if let (Some((date, change)), None) = (&issue.came_back, &issue.resolved) {
            println!("   resolved on {} ({}), but run into again with a balm that has that change: not fixed", day(date), change);
        }
        match (issue.state(this), &issue.resolved, &issue.dropped) {
            (State::FixedLater, Some((_, date, change)), _) => println!(
                "   fixed in Balm's source on {} ({}), after this balm was built: here the workaround still applies",
                day(date),
                change
            ),
            (State::FixedHere, Some((_, date, change)), _) => println!("   {}", dim(&format!("fixed in this balm ({}): {}", day(date), change))),
            (State::Dropped, _, Some((date, why))) => println!("   {}", dim(&format!("dropped {}: {}", day(date), why))),
            _ => {}
        }
        println!();
    }
    println!("Ran into one of these too? balm issues seen <n> '<what you saw>'");
    println!("Found a new one?           {}", ADD);
    0
}
