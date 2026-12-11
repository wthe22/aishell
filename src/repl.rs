//! Interactive shell.

use crate::builtins;
use crate::error::{add_source, BalmError, Ctl};
use crate::exec;
use crate::help;
use crate::interp::{Interp, Scope};
use crate::lexer::KEYWORDS;
use crate::parser::parse_program;
use crate::term;
use crate::value::Value;
use std::io::{IsTerminal, Write};
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by Ctrl-C while the interactive shell is evaluating something.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);

/// True (once) if Ctrl-C was pressed since the last check. Only active in the interactive shell.
pub fn take_interrupt() -> bool {
    HANDLER_INSTALLED.load(Ordering::Relaxed) && INTERRUPTED.swap(false, Ordering::SeqCst)
}

#[cfg(windows)]
mod sig {
    use super::INTERRUPTED;
    use std::sync::atomic::Ordering;
    extern "system" {
        fn SetConsoleCtrlHandler(handler: Option<unsafe extern "system" fn(u32) -> i32>, add: i32) -> i32;
    }
    unsafe extern "system" fn handler(ctrl_type: u32) -> i32 {
        if ctrl_type == 0 {
            INTERRUPTED.store(true, Ordering::SeqCst);
            1
        } else {
            0
        }
    }
    pub fn install() {
        unsafe {
            SetConsoleCtrlHandler(Some(handler), 1);
        }
    }
}

#[cfg(unix)]
mod sig {
    use super::INTERRUPTED;
    use std::sync::atomic::Ordering;
    extern "C" {
        fn signal(signum: i32, handler: usize) -> usize;
    }
    extern "C" fn handler(_: i32) {
        INTERRUPTED.store(true, Ordering::SeqCst);
    }
    pub fn install() {
        unsafe {
            signal(2, handler as *const () as usize);
        }
    }
}

fn is_incomplete(e: &BalmError) -> bool {
    e.extra.iter().any(|(k, v)| k == "incomplete" && matches!(v, Value::Bool(true)))
}

/// What the interactive shell does with a line before it is evaluated as Balm code.
enum Sugar {
    /// Evaluate the line as written.
    Plain,
    /// Evaluate this code instead.
    Code(String),
    /// Evaluate nothing; show this message.
    Message(String),
    /// Evaluate nothing; show the help of this function.
    Help(String),
}

/// Words the shell answers itself, before anything is evaluated as Balm code.
enum Meta {
    Exit,
    Help(String),
    Cheatsheet(String),
    Tutorial(String),
}

/// `exit`, `help split`, `cheatsheet gotchas`, `tutorial 3`. The command-line spellings of the
/// help words mean the same here (`balm cheatsheet`, `$ balm help split`), because that is how
/// the documentation writes them. A variable of the user's with one of these names wins.
fn meta(it: &Interp, line: &str) -> Option<Meta> {
    let mut text = line.trim();
    let sigil = text.strip_prefix('$').map(str::trim_start);
    let first = |t: &str| t.split_whitespace().next().unwrap_or("").to_string();
    match sigil.unwrap_or(text).strip_prefix("balm").filter(|rest| rest.starts_with(char::is_whitespace)) {
        Some(rest) if ["help", "cheatsheet", "tutorial"].contains(&first(rest).as_str()) => text = rest.trim_start(),
        Some(_) => return None,
        None if sigil.is_some() => return None,
        None => {}
    }
    let word = first(text);
    let rest = text[word.len()..].trim();
    if rest.starts_with(['=', '(', '.', '[']) || Scope::lookup(&it.globals, &word).is_some() {
        return None;
    }
    match word.as_str() {
        "exit" | "quit" if rest.is_empty() => Some(Meta::Exit),
        "help" => Some(Meta::Help(rest.to_string())),
        "cheatsheet" => Some(Meta::Cheatsheet(rest.to_string())),
        "tutorial" => Some(Meta::Tutorial(rest.to_string())),
        _ => None,
    }
}

/// A text too long for the screen, being read one screen at a time: Enter on an empty line shows
/// the next screen. There is no separate "pager mode", so code can be tried between screens.
struct Reading {
    lines: Vec<String>,
    next: usize,
}

fn color() -> bool {
    builtins::core::use_color(std::io::stdout().is_terminal())
}

/// Rows and columns of a screenful, or None to show texts whole.
/// $BALM_PAGE sets the rows (0 = never stop); otherwise it is the height of the terminal.
fn screen() -> Option<(usize, usize)> {
    let size = term::size();
    let cols = size.map(|s| s.0).unwrap_or(0);
    if let Some(rows) = std::env::var("BALM_PAGE").ok().and_then(|v| v.trim().parse::<usize>().ok()) {
        return (rows > 0).then_some((rows, cols));
    }
    if !std::io::stdin().is_terminal() {
        return None;
    }
    // leave room for the "more" line and the prompt
    size.map(|(cols, rows)| (rows.saturating_sub(2).max(3), cols))
}

/// Show a help document, styled for reading; a long one a screen at a time.
fn show(reading: &mut Option<Reading>, doc: &help::Doc) {
    let text = doc.render(color(), help::screen_width());
    let lines: Vec<String> = text.lines().map(str::to_string).collect();
    match screen() {
        Some((rows, cols)) if term::page_end(&lines, 0, rows, cols) < lines.len() => {
            *reading = Some(Reading { lines, next: 0 });
            next_screen(reading);
        }
        // it fits: shown whole, and a longer text that is being read keeps its place
        _ => {
            let mut out = std::io::stdout().lock();
            for line in &lines {
                let _ = writeln!(out, "{}", line);
            }
        }
    }
}

fn next_screen(reading: &mut Option<Reading>) {
    let Some(r) = reading else { return };
    let (rows, cols) = screen().unwrap_or((usize::MAX, 0));
    // a screen does not begin with the blank lines that ended the one before
    while r.next > 0 && r.next < r.lines.len() && r.lines[r.next].trim().is_empty() {
        r.next += 1;
    }
    let end = term::page_end(&r.lines, r.next, rows, cols);
    let mut out = std::io::stdout().lock();
    for line in &r.lines[r.next..end] {
        let _ = writeln!(out, "{}", line);
    }
    r.next = end;
    if r.lines[end..].iter().all(|line| line.trim().is_empty()) {
        *reading = None;
        return;
    }
    let note = format!("-- {} of {} lines | Enter: more | q: stop | or type code to try it --", end, r.lines.len());
    let _ = writeln!(out, "{}", if color() { term::paint(term::COMMENT, &note) } else { note });
}

/// Colors what is being typed at the prompt, and the prompt itself.
struct Colors {
    on: bool,
}

impl rustyline::highlight::Highlighter for Colors {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> std::borrow::Cow<'l, str> {
        if !self.on || line.trim().is_empty() {
            return std::borrow::Cow::Borrowed(line);
        }
        // a line for the shell itself (`help split`, `cd src`): the word stands out, the rest is not code
        let start = line.len() - line.trim_start().len();
        let end = line[start..].find(char::is_whitespace).map(|n| start + n).unwrap_or(line.len());
        if ["help", "cheatsheet", "tutorial", "cd", "exit", "quit"].contains(&&line[start..end]) && !line[end..].trim_start().starts_with(['=', '(', '.', '[']) {
            return std::borrow::Cow::Owned(format!("{}{}{}", &line[..start], term::paint(term::CODE, &line[start..end]), &line[end..]));
        }
        std::borrow::Cow::Owned(term::highlight(line))
    }

    fn highlight_prompt<'b, 's: 'b, 'p: 'b>(&'s self, prompt: &'p str, _default: bool) -> std::borrow::Cow<'b, str> {
        if !self.on {
            return std::borrow::Cow::Borrowed(prompt);
        }
        let style = if prompt.trim() == "..." { term::COMMENT } else { "1;36" };
        std::borrow::Cow::Owned(term::paint(style, prompt))
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _forced: bool) -> bool {
        self.on // the colors of a line can change with every character typed
    }
}

impl rustyline::completion::Completer for Colors {
    type Candidate = String;
}
impl rustyline::hint::Hinter for Colors {
    type Hint = String;
}
impl rustyline::validate::Validator for Colors {}
impl rustyline::Helper for Colors {}

/// Echo the value of what was typed, in Balm notation.
fn echo(v: &Value) {
    if !v.is_null() {
        let text = v.pretty(100);
        println!("{}", if color() { term::highlight(&text) } else { text });
    }
}

/// Functions that make sense when typed alone at the prompt: `ls`, `cwd`, `date`.
const BARE_CALLS: &[&str] = &[
    "ls", "cwd", "home", "now", "date", "date_utc", "os", "arch", "cpu_count", "pid", "uuid", "exe_path", "script_dir",
    "clock", "random", "walk",
];

/// Interactive conveniences. Scripts never get this treatment.
/// - `cd dir`
/// - a first word that is not a Balm name but is a program: run it (`git status`)
/// - a function name alone: call it if it needs no arguments (`ls`), otherwise show its help
/// - a function name followed by shell-style words (`ls -la`, `rm old.txt`): run the program of that name
fn sugar(it: &Interp, line: &str) -> Sugar {
    let trimmed = line.trim();
    if trimmed.contains('\n') {
        return Sugar::Plain;
    }
    let word_end = trimmed.find(char::is_whitespace).unwrap_or(trimmed.len());
    let (word, rest) = (&trimmed[..word_end], trimmed[word_end..].trim_start());
    if word == "cd" {
        if rest.starts_with('(') {
            return Sugar::Plain;
        }
        let target = if rest.is_empty() { "~" } else { rest };
        let target = target.trim_matches(|c| c == '"' || c == '\'');
        return Sugar::Code(format!("cd({})", Value::str(target).repr()));
    }
    if word.is_empty() || rest.starts_with('=') || rest.starts_with('(') {
        return Sugar::Plain;
    }
    let plain = word.chars().all(|c| c.is_alphanumeric() || "_-./\\:~+".contains(c));
    if !plain || KEYWORDS.contains(&word) || word == "env" || word == "args" {
        return Sugar::Plain;
    }
    if Scope::lookup(&it.globals, word).is_some() {
        return Sugar::Plain;
    }
    if let Some(function) = builtins::lookup(word) {
        if rest.is_empty() {
            return if BARE_CALLS.contains(&word) { Sugar::Code(format!("{}()", word)) } else { Sugar::Help(word.to_string()) };
        }
        if exec::which(word).is_some() {
            return Sugar::Code(format!("$ {}", trimmed));
        }
        return Sugar::Message(format!(
            "`{word}` is a Balm function, and no program named `{word}` was found to run instead.\n  call it with parentheses:  {}\n  details:  help {word}",
            function.sig
        ));
    }
    let looks_like_path = word.contains('/') || word.contains('\\');
    if !looks_like_path && !word.chars().next().map(|c| c.is_alphanumeric() || c == '_').unwrap_or(false) {
        return Sugar::Plain;
    }
    if exec::which(word).is_none() {
        return Sugar::Plain;
    }
    Sugar::Code(format!("$ {}", trimmed))
}

fn report(e: &BalmError) {
    eprint!("{}", e.render(builtins::core::use_color(std::io::stderr().is_terminal())));
}

fn eval(it: &mut Interp, name: &str, text: &str) -> Result<(), BalmError> {
    let (id, src) = add_source(name, text);
    let stmts = parse_program(&src, id)?;
    INTERRUPTED.store(false, Ordering::SeqCst);
    match it.run(&stmts) {
        Ok(v) | Err(Ctl::Return(v)) => echo(&v),
        Err(Ctl::Err(e)) => report(&e),
        Err(Ctl::Exit(code)) => {
            let _ = it.finish();
            std::process::exit(code);
        }
        Err(Ctl::Break) | Err(Ctl::Continue) => eprintln!("error: `break` and `continue` can only be used inside a loop"),
    }
    Ok(())
}

pub fn run() -> i32 {
    let mut it = Interp::new(vec![]);
    let mut rl = match rustyline::Editor::<Colors, rustyline::history::DefaultHistory>::new() {
        Ok(rl) => rl,
        Err(e) => {
            eprintln!("balm: cannot start the interactive shell: {}", e);
            return 1;
        }
    };
    // History lives in ~/.balm_history (or $BALM_HISTORY; empty = none), only for a real terminal.
    let history = match std::env::var("BALM_HISTORY") {
        Ok(path) => path,
        Err(_) => format!("{}/.balm_history", builtins::fs::home_dir()),
    };
    let keep_history = !history.is_empty() && std::io::stdin().is_terminal();
    if keep_history {
        let _ = rl.load_history(&history);
    }
    sig::install();
    HANDLER_INSTALLED.store(true, Ordering::Relaxed);
    help::set_interactive(true);
    rl.set_helper(Some(Colors { on: color() }));
    let banner = format!(
        "Balm {} | new here? type `tutorial` | `help` shows the rest | `exit` to quit",
        env!("CARGO_PKG_VERSION")
    );
    println!("{}", term::prose(&banner, color(), false));
    let mut buffer = String::new();
    let mut reading: Option<Reading> = None;
    let mut n = 0usize;
    loop {
        let prompt = if buffer.is_empty() { "balm> " } else { "  ... " };
        match rl.readline(prompt) {
            Ok(line) => {
                if buffer.is_empty() {
                    let typed = line.trim();
                    if typed.is_empty() {
                        next_screen(&mut reading);
                        continue;
                    }
                    if typed == "q" && Scope::lookup(&it.globals, "q").is_none() {
                        // stop reading; with nothing being read, say so instead of "undefined variable `q`"
                        if reading.take().is_none() {
                            eprintln!("nothing is being read (to leave the shell: exit)");
                        }
                        continue;
                    }
                    let found = match meta(&it, typed) {
                        Some(Meta::Exit) => break,
                        Some(Meta::Help(topic)) => Some(help::find(Some(&topic))),
                        Some(Meta::Cheatsheet(section)) => Some(help::cheatsheet(Some(&section))),
                        Some(Meta::Tutorial(chapter)) => Some(help::tutorial(Some(&chapter))),
                        None => None,
                    };
                    if let Some(found) = found {
                        let _ = rl.add_history_entry(typed);
                        match found {
                            Ok(doc) => show(&mut reading, &doc),
                            Err(not_found) => eprintln!("{}", not_found),
                        }
                        continue;
                    }
                }
                let continuing = !buffer.is_empty();
                buffer.push_str(&line);
                buffer.push('\n');
                let text = match if continuing { Sugar::Plain } else { sugar(&it, &buffer) } {
                    Sugar::Plain => buffer.clone(),
                    Sugar::Code(code) => code,
                    Sugar::Message(message) => {
                        eprintln!("{}", message);
                        let _ = rl.add_history_entry(buffer.trim_end());
                        buffer.clear();
                        continue;
                    }
                    Sugar::Help(name) => {
                        match help::find(Some(&name)) {
                            Ok(doc) => show(&mut reading, &doc),
                            Err(not_found) => eprintln!("{}", not_found),
                        }
                        let _ = rl.add_history_entry(buffer.trim_end());
                        buffer.clear();
                        continue;
                    }
                };
                n += 1;
                match eval(&mut it, &format!("<repl:{}>", n), &text) {
                    Ok(()) => {
                        let _ = rl.add_history_entry(buffer.trim_end());
                        buffer.clear();
                    }
                    // an unfinished block or string: keep reading, unless the user gives up with an empty line
                    Err(e) if is_incomplete(&e) && !line.trim().is_empty() => {}
                    Err(e) => {
                        report(&e);
                        let _ = rl.add_history_entry(buffer.trim_end());
                        buffer.clear();
                    }
                }
            }
            Err(rustyline::error::ReadlineError::Interrupted) => {
                buffer.clear();
            }
            Err(rustyline::error::ReadlineError::Eof) => break,
            Err(e) => {
                eprintln!("balm: {}", e);
                break;
            }
        }
    }
    if keep_history {
        let _ = rl.save_history(&history);
    }
    if let Err(Ctl::Err(e)) = it.finish() {
        report(&e);
    }
    0
}
