//! What happens to a line typed at Balm's prompt, wherever that prompt is: in a terminal
//! (src/repl.rs reads the lines) or on the playground web page (web/ does).

use crate::builtins;
use crate::error::{add_source, BalmError, Ctl};
use crate::exec;
use crate::help;
use crate::interp::{Interp, Scope};
use crate::lexer::KEYWORDS;
use crate::parser::parse_program;
use crate::term;
use crate::value::Value;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// Set by Ctrl-C while the interactive shell is evaluating something.
pub static INTERRUPTED: AtomicBool = AtomicBool::new(false);
/// Whether anything can set it (a Ctrl-C handler is installed).
pub static HANDLER_INSTALLED: AtomicBool = AtomicBool::new(false);

/// True (once) if Ctrl-C was pressed since the last check. Only active in the interactive shell.
pub fn take_interrupt() -> bool {
    HANDLER_INSTALLED.load(Ordering::Relaxed) && INTERRUPTED.swap(false, Ordering::SeqCst)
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

/// Should what the shell prints be colored?
pub fn color() -> bool {
    builtins::core::use_color(std::io::stdout().is_terminal())
}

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
    crate::journal::error(e);
    eprint!("{}", e.render(builtins::core::use_color(std::io::stderr().is_terminal())));
}


/// What became of an entry typed at the prompt.
pub enum Step {
    /// It was dealt with: evaluated, or answered with a message.
    Done,
    /// It is unfinished (an open block or string): read another line and enter all of it again.
    More,
    /// The shell is to end, with this exit code.
    Exit(i32),
    /// A help text to show. How is up to the caller: a screen at a time in a terminal, whole on a page.
    Show(help::Doc),
}

/// An interactive session: the interpreter whose variables live from one entry to the next.
pub struct Shell {
    pub it: Interp,
    entries: usize,
}

impl Default for Shell {
    fn default() -> Self {
        Shell::new()
    }
}

impl Shell {
    pub fn new() -> Shell {
        help::set_interactive(true);
        Shell { it: Interp::new(vec![]), entries: 0 }
    }

    /// The greeting shown above the first prompt.
    pub fn banner() -> String {
        let text = format!(
            "Balm {} | new here? type `tutorial` | `help` shows the rest | `exit` to quit",
            env!("CARGO_PKG_VERSION")
        );
        term::prose(&text, color(), false)
    }

    /// Deal with an entry. `text` is everything typed for it so far; `continuing` says that it
    /// was entered before and came back as `More`; `last_line_blank` that its newest line is
    /// empty, which is how an unfinished entry is given up.
    pub fn enter(&mut self, text: &str, continuing: bool, last_line_blank: bool) -> Step {
        let show = |found: Result<help::Doc, String>| match found {
            Ok(doc) => Step::Show(doc),
            Err(not_found) => {
                eprintln!("{}", not_found);
                Step::Done
            }
        };
        let code = if continuing {
            text.to_string()
        } else {
            match meta(&self.it, text.trim()) {
                Some(Meta::Exit) => return Step::Exit(0),
                Some(Meta::Help(topic)) => return show(help::find(Some(&topic))),
                Some(Meta::Cheatsheet(section)) => return show(help::cheatsheet(Some(&section))),
                Some(Meta::Tutorial(chapter)) => return show(help::tutorial(Some(&chapter))),
                None => {}
            }
            match sugar(&self.it, text) {
                Sugar::Plain => text.to_string(),
                Sugar::Code(code) => code,
                Sugar::Message(message) => {
                    eprintln!("{}", message);
                    return Step::Done;
                }
                Sugar::Help(name) => return show(help::find(Some(&name))),
            }
        };
        self.entries += 1;
        let (id, src) = add_source(&format!("<repl:{}>", self.entries), &code);
        let stmts = match parse_program(&src, id) {
            Ok(stmts) => stmts,
            Err(e) if is_incomplete(&e) && !last_line_blank => return Step::More,
            Err(e) => {
                report(&e);
                return Step::Done;
            }
        };
        INTERRUPTED.store(false, Ordering::SeqCst);
        match self.it.run(&stmts) {
            Ok(v) | Err(Ctl::Return(v)) => echo(&v),
            Err(Ctl::Err(e)) => report(&e),
            Err(Ctl::Exit(code)) => return Step::Exit(code),
            Err(Ctl::Break) | Err(Ctl::Continue) => eprintln!("error: `break` and `continue` can only be used inside a loop"),
        }
        Step::Done
    }

    /// Run what `defer` left for the end of the session.
    pub fn finish(&mut self) {
        if let Err(Ctl::Err(e)) = self.it.finish() {
            report(&e);
        }
    }
}

/// A line as it is being typed at the prompt, in color: Balm code is highlighted, and in a line
/// for the shell itself (`help split`, `cd src`) the word stands out and the rest is left alone.
pub fn highlight_input(line: &str) -> String {
    let start = line.len() - line.trim_start().len();
    let end = line[start..].find(char::is_whitespace).map(|n| start + n).unwrap_or(line.len());
    if ["help", "cheatsheet", "tutorial", "cd", "exit", "quit"].contains(&&line[start..end]) && !line[end..].trim_start().starts_with(['=', '(', '.', '[']) {
        return format!("{}{}{}", &line[..start], term::paint(term::CODE, &line[start..end]), &line[end..]);
    }
    term::highlight(line)
}
