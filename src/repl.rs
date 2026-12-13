//! Interactive shell in a terminal: reads lines with editing and history, shows long help texts a
//! screen at a time. What a typed line means is decided in src/shell.rs.

use crate::builtins;
use crate::help;
use crate::interp::Scope;
use crate::shell::{self, color, Shell, Step, HANDLER_INSTALLED, INTERRUPTED};
use crate::term;
use std::io::{IsTerminal, Write};
use std::sync::atomic::Ordering;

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

/// A text too long for the screen, being read one screen at a time: Enter on an empty line shows
/// the next screen. There is no separate "pager mode", so code can be tried between screens.
struct Reading {
    lines: Vec<String>,
    next: usize,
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
        std::borrow::Cow::Owned(shell::highlight_input(line))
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

pub fn run() -> i32 {
    let mut shell = Shell::new();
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
    rl.set_helper(Some(Colors { on: color() }));
    println!("{}", Shell::banner());
    let mut buffer = String::new();
    let mut reading: Option<Reading> = None;
    let mut code = 0;
    loop {
        let prompt = if buffer.is_empty() { "balm> " } else { "  ... " };
        match rl.readline(prompt) {
            Ok(line) => {
                // piped in, the first line may begin with a byte order mark
                let line = builtins::core::without_bom(&line).to_string();
                let continuing = !buffer.is_empty();
                if !continuing {
                    let typed = line.trim();
                    if typed.is_empty() {
                        next_screen(&mut reading);
                        continue;
                    }
                    if typed == "q" && Scope::lookup(&shell.it.globals, "q").is_none() {
                        // stop reading; with nothing being read, say so instead of "undefined variable `q`"
                        if reading.take().is_none() {
                            eprintln!("nothing is being read (to leave the shell: exit)");
                        }
                        continue;
                    }
                }
                buffer.push_str(&line);
                buffer.push('\n');
                match shell.enter(&buffer, continuing, line.trim().is_empty()) {
                    // an unfinished block or string: keep reading, unless the user gives up with an empty line
                    Step::More => continue,
                    Step::Done => {}
                    Step::Show(doc) => show(&mut reading, &doc),
                    Step::Exit(exit_code) => {
                        code = exit_code;
                        break;
                    }
                }
                let _ = rl.add_history_entry(buffer.trim_end());
                buffer.clear();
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
    shell.finish();
    code
}
