//! Built-in help: `balm help`, `help()` in scripts, and the generated function reference.

use crate::builtins::{self, Builtin, CATEGORIES};
use crate::error::closest;
use crate::term;
use std::io::IsTerminal;
use std::sync::atomic::{AtomicBool, Ordering};

/// The one-page language summary, also available as `balm cheatsheet`.
pub const CHEATSHEET: &str = include_str!("../docs/cheatsheet.md");
/// The tutorial, also available as `balm tutorial` and chapter by chapter in the interactive shell.
pub const TUTORIAL: &str = include_str!("../docs/tutorial.md");

static INTERACTIVE: AtomicBool = AtomicBool::new(false);

/// Inside the interactive shell the help words are typed without `balm` in front; texts follow suit.
pub fn set_interactive(on: bool) {
    INTERACTIVE.store(on, Ordering::Relaxed);
}

fn interactive() -> bool {
    INTERACTIVE.load(Ordering::Relaxed)
}

/// A help command as it is typed where the reader is: `balm help split`, or `help split` in the shell.
fn cmd(words: &str) -> String {
    if interactive() {
        words.to_string()
    } else {
        format!("balm {}", words)
    }
}

/// What kind of text a help document is, which decides how it is styled for a terminal.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Style {
    /// The cheat sheet, the tutorial: Markdown.
    Markdown,
    /// One function: signature, description, indented examples, a footer.
    Function,
    /// Headed lists of `name   description` rows.
    Listing,
    /// Shown exactly as it is (the Markdown function reference).
    Plain,
}

/// A help text. `text` is what a program (or an AI) reads; `render` is what a person reads.
pub struct Doc {
    pub text: String,
    pub style: Style,
}

impl Doc {
    fn new(style: Style, text: impl Into<String>) -> Doc {
        Doc { text: text.into(), style }
    }

    /// The text for a terminal: Markdown without its markup, and with `color`, highlighted code,
    /// headings and names that stand out; with a `width`, wrapped at words to fit the screen.
    /// The words are never changed.
    pub fn render(&self, color: bool, width: Option<usize>) -> String {
        if self.style == Style::Markdown {
            return term::for_terminal(&self.text, color, width);
        }
        if self.style == Style::Plain || (!color && width.is_none()) {
            return self.text.clone();
        }
        let fit = |text: String, hang: usize| match width {
            Some(width) => term::wrap(&text, width, hang),
            None => text,
        };
        let lines: Vec<&str> = self.text.lines().collect();
        let mut out = String::with_capacity(self.text.len() * 2);
        for (n, line) in lines.iter().enumerate() {
            let indent = line.len() - line.trim_start().len();
            let styled = match self.style {
                Style::Function if n == 0 => paint(color, term::BOLD, line),
                // an example: code, shown as it was written
                Style::Function if line.starts_with("  ") => {
                    if color {
                        term::highlight(line)
                    } else {
                        line.to_string()
                    }
                }
                Style::Function if n + 1 == lines.len() && line.starts_with('[') => fit(paint(color, term::COMMENT, line), 0),
                Style::Function => fit(term::prose(line, color, false), indent),
                // a listing that opens with its title: `Strings`
                _ if n == 0 && line.len() < 40 && !line.ends_with('.') => paint(color, term::HEADING, &if color { format!(" {} ", line) } else { line.to_string() }),
                _ => {
                    let (text, hang) = listing_line(line, color);
                    fit(text, hang)
                }
            };
            out.push_str(&styled);
            out.push('\n');
        }
        out
    }

    /// Print it: styled when a person is looking (stdout is a terminal), as plain text otherwise.
    pub fn print(&self) {
        let tty = std::io::stdout().is_terminal();
        let color = builtins::core::use_color(tty);
        let text = if tty || color { self.render(color, screen_width()) } else { self.text.clone() };
        print!("{}", text);
        if !text.ends_with('\n') {
            println!();
        }
    }
}

/// The width to wrap help texts to: the terminal's, but never wider than is comfortable to read.
/// None when stdout is not a terminal.
pub fn screen_width() -> Option<usize> {
    term::size().map(|(cols, _)| cols.saturating_sub(1).clamp(20, 100))
}

fn paint(color: bool, code: &str, text: &str) -> String {
    if color {
        term::paint(code, text)
    } else {
        text.to_string()
    }
}

/// One line of a listing, styled, and the column its continuation lines start at when it is wrapped.
fn listing_line(line: &str, color: bool) -> (String, usize) {
    let indent = line.len() - line.trim_start().len();
    // a heading: `FUNCTIONS  (help <name> for details)`
    if indent == 0 {
        let (head, rest) = line.split_at(line.find("  ").unwrap_or(line.len()));
        if head.len() >= 3 && head.chars().all(|c| c.is_ascii_uppercase() || c == ' ') {
            return (paint(color, term::BOLD, head) + &paint(color, term::COMMENT, rest), 2);
        }
        return (term::prose(line, color, false), 0);
    }
    let Some(body) = line.strip_prefix("  ").filter(|b| !b.starts_with(' ')) else {
        return (line.to_string(), indent);
    };
    // a row: `  name or signature   what it is`
    if let Some(gap) = body.find("  ") {
        let (name, rest) = body.split_at(gap);
        let described_at = 2 + gap + (rest.len() - rest.trim_start().len());
        return (format!("  {}{}", paint(color, term::CODE, name), term::prose(rest, color, false)), described_at);
    }
    // a category title: `  Output and input [output]`
    if let Some(at) = body.rfind(" [").filter(|_| body.ends_with(']')) {
        return (format!("  {}{}", paint(color, term::BOLD, &body[..at]), paint(color, term::COMMENT, &body[at..])), 2);
    }
    (term::prose(line, color, false), 2)
}

pub fn usage() -> String {
    format!(
        "Balm {ver}: a scripting shell with real data, strict errors, and commands without quoting pain.

USAGE
  balm                       start the interactive shell (also: balm -i)
  balm script.balm [args]    run a script (arguments are in the list `args`)
  balm -c 'code' [args]      run code given on the command line
  balm - [args]              run a script read from stdin
  balm --check file...       check syntax without running anything
  balm --dry-run ...         run, but change nothing and start no program: each such step is
                             listed on stderr (`dry run: delete ...`) and skipped. Also -n.
                             Add --allow 'git status' (before the script) for commands that only
                             read and may really run. BALM_DRY_RUN=1 makes every run a dry run.

HELP  (inside the interactive shell, type the same words without `balm`)
  balm tutorial              a guided tour in {chapters} short chapters; `balm tutorial 2` shows one
  balm cheatsheet            the whole language on one page (start here if you know bash and Python)
  balm cheatsheet <section>  one section of it, e.g. `balm cheatsheet gotchas`
  balm help                  list of sections and every built-in function
  balm help <function>       documentation of one function, e.g. `balm help split`
  balm help <category>       functions of one category, e.g. `balm help files`
  balm help --markdown       the full function reference as Markdown

FEEDBACK
  balm feedback <text>       leave a note about Balm for whoever improves it; it is kept on this
                             machine (in ~/.balm, or $BALM_HOME), like the log of runs and their
                             errors that Balm keeps there only if you set BALM_LOG=1
  balm issues                known problems of this balm that other sessions ran into, each with
                             what to do instead, until a balm with the fix is installed
  balm issues add '<bug|gotcha|docs>: <problem>' '<what to do instead>'
                             tell the next session about one (`balm issues --help`: the rest)",
        ver = env!("CARGO_PKG_VERSION"),
        chapters = chapters().len()
    )
}

/// What `help` shows inside the interactive shell: how to get around, then the index.
fn shell_intro() -> String {
    format!(
        "Balm {ver}, interactive shell: type code and see its value.

LEARN
  tutorial            a guided tour in {chapters} short chapters, examples included
  tutorial 3          one chapter (or by a word of its title: tutorial strings)
  cheatsheet          the whole language on one dense page
  cheatsheet gotchas  one section of it (the sections are listed below)
  help split          one function
  help strings        one category of functions
  help for            a language construct
  help json           search by word
  help functions      every function with a one-line summary
  A long text stops after each screen: press Enter on an empty line to read on.

AT THIS PROMPT
  1 + 1               an expression prints its value
  git status          a program name runs that program (in a script: `$ git status`)
  cd src              changes directory; `ls` and `cwd` need no parentheses
  exit                leaves, as does Ctrl-D; Ctrl-C stops whatever is running",
        ver = env!("CARGO_PKG_VERSION"),
        chapters = chapters().len()
    )
}

/// The first sentence of a function's documentation (which may run over several lines).
fn summary(b: &Builtin) -> String {
    let mut text = String::new();
    for line in b.doc.lines() {
        if line.starts_with(' ') || line.is_empty() {
            break; // an example line, or the end of the first paragraph
        }
        if !text.is_empty() {
            text.push(' ');
        }
        text.push_str(line);
    }
    // a sentence ends at ". " followed by a capital letter (so "e.g. \"x\"" does not end one)
    let bytes = text.as_bytes();
    for i in 0..bytes.len().saturating_sub(2) {
        if bytes[i] == b'.' && bytes[i + 1] == b' ' && bytes[i + 2].is_ascii_uppercase() {
            text.truncate(i + 1);
            break;
        }
    }
    text
}

/// `split(text, sep?, limit?) -> list` can also be written `text.split(sep?, limit?)`.
/// None when the first parameter is optional or the function takes none.
fn method_form(b: &Builtin) -> Option<String> {
    let call = b.sig.split(" -> ").next()?;
    if call.contains(" | ") {
        return None;
    }
    let inner = call.strip_prefix(b.name)?.strip_prefix('(')?.strip_suffix(')')?;
    let mut params = inner.split(", ");
    let first = params.next().filter(|p| !p.is_empty() && !p.ends_with('?') && !p.starts_with("..."))?;
    Some(format!("{}.{}({})", first, b.name, params.collect::<Vec<_>>().join(", ")))
}

/// Words people look up that are language constructs rather than functions: which cheat sheet section explains them.
fn construct_section(word: &str) -> Option<&'static str> {
    Some(match word {
        "let" | "fn" | "if" | "else" | "while" | "for" | "in" | "break" | "continue" | "return" | "match" | "defer"
        | "true" | "false" | "null" | "=>" | "lambda" | "lambdas" | "function" | "closure" | "loop" | "loops"
        | "variable" | "variables" | "destructuring" | "import" | "module" | "modules" | "operators" => "Syntax",
        "try" | "catch" | "finally" | "throw" | "error" | "exception" | "exceptions" | "kinds" => "Errors",
        "$" | "$?" | "$(" | "$()" | "$?(" | "$?()" | "command" | "pipe" | "pipes" | "pipeline" | "pipelines" | "redirect"
        | "redirection" | "redirects" | "stdin" | "stdout" | "stderr" | "quoting" | "wildcard" | "wildcards" | "|" | ">" | "<<<" => "Commands",
        "string" | "interpolation" | "escape" | "escapes" | "quotes" | "{}" | "raw" | "format-spec" | "spec" => "Strings",
        "list" | "record" | "dict" | "map-filter" | "array" | "arrays" | "object" | "objects" => "Collections",
        "int" | "float" | "number" | "numbers" | "bool" | "truthiness" | "??" | "?." | "range" | "ranges" => "Values",
        "cli" | "repl" | "exit-code" | "exit-codes" | "usage" | "shell" => "Run",
        "bash" | "sh" | "zsh" | "powershell" => "Bash to Balm",
        "trap" | "traps" | "pitfalls" | "faq" => "Gotchas",
        _ => return None,
    })
}

fn in_category(key: &str) -> impl Iterator<Item = &'static Builtin> + '_ {
    builtins::all().iter().filter(move |b| b.cat == key)
}

fn overview() -> String {
    let mut out = if interactive() { shell_intro() } else { usage() };
    out.push_str(&format!("\n\nCHEAT SHEET SECTIONS  ({})\n ", cmd("cheatsheet <section>")));
    for sec in sections() {
        out.push_str(&format!(" {}", section_key(&sec.0)));
    }
    out.push('\n');
    if interactive() {
        // a person wants the map, not all 190 names at once
        out.push_str("\nFUNCTIONS  (help <category> lists them, help <name> explains one)\n");
        for (key, _) in CATEGORIES {
            let names: Vec<&str> = in_category(key).map(|b| b.name).collect();
            if names.is_empty() {
                continue;
            }
            let more = if names.len() > 6 { " ..." } else { "" };
            out.push_str(&format!("  {:<8}  {:>2}  {}{}\n", key, names.len(), names[..names.len().min(6)].join(" "), more));
        }
        return out.trim_end().to_string();
    }
    out.push_str(&format!("\nFUNCTIONS  ({} for details)\n", cmd("help <name>")));
    for (key, title) in CATEGORIES {
        let names: Vec<&str> = in_category(key).map(|b| b.name).collect();
        if names.is_empty() {
            continue;
        }
        out.push_str(&format!("  {} [{}]\n", title, key));
        let mut line = String::from("   ");
        for n in names {
            if line.len() + n.len() + 1 > 96 {
                out.push_str(&line);
                out.push('\n');
                line = String::from("   ");
            }
            line.push(' ');
            line.push_str(n);
        }
        out.push_str(&line);
        out.push('\n');
    }
    out.trim_end().to_string()
}

/// `## Title` sections of the cheat sheet, as (title, body).
fn sections() -> Vec<(String, String)> {
    split_sections(CHEATSHEET)
}

/// Chapters of the tutorial, as (title, body); a title looks like "3. Strings".
fn chapters() -> Vec<(String, String)> {
    split_sections(TUTORIAL)
}

fn split_sections(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut in_code = false;
    for line in text.lines() {
        in_code ^= line.starts_with("```");
        if in_code {
            if let Some(last) = out.last_mut() {
                last.1.push_str(line);
                last.1.push('\n');
            }
            continue;
        }
        if let Some(title) = line.strip_prefix("## ") {
            out.push((title.trim().to_string(), String::new()));
        } else if let Some(last) = out.last_mut() {
            last.1.push_str(line);
            last.1.push('\n');
        }
    }
    out
}

/// How a section is asked for on the command line: "Files and data" -> "files-and-data".
fn section_key(title: &str) -> String {
    title.to_lowercase().replace(' ', "-")
}

fn find_section(query: &str) -> Option<(String, String)> {
    let wanted = query.trim().to_lowercase().replace(' ', "-");
    if wanted.is_empty() {
        return None;
    }
    sections().into_iter().find(|s| section_key(&s.0).starts_with(&wanted))
}

/// `balm cheatsheet [section]`: the whole page, or the section whose title starts with the query.
pub fn cheatsheet(section: Option<&str>) -> Result<Doc, String> {
    let Some(query) = section.map(str::trim).filter(|q| !q.is_empty()) else {
        return Ok(Doc::new(Style::Markdown, CHEATSHEET));
    };
    match find_section(query) {
        Some((title, body)) => Ok(Doc::new(Style::Markdown, format!("## {}\n\n{}\n", title, body.trim()))),
        None => Err(format!(
            "The cheat sheet has no section `{}`. Sections: {}",
            query,
            sections().iter().map(|s| section_key(&s.0)).collect::<Vec<_>>().join(", ")
        )),
    }
}

/// "3. Strings" -> "Strings"
fn chapter_name(title: &str) -> &str {
    title.split_once(". ").map(|(_, name)| name).unwrap_or(title)
}

/// `balm tutorial [chapter]`: the list of chapters, or one chapter by number or by a word of its title.
pub fn tutorial(chapter: Option<&str>) -> Result<Doc, String> {
    let all = chapters();
    let Some(query) = chapter.map(str::trim).filter(|q| !q.is_empty()) else {
        let mut out = String::from(
            "Balm tutorial: from zero to useful scripts in about twenty minutes.\n\
             Every example in it is tested: what you read is what you get when you type it.\n\n",
        );
        for (n, (title, _)) in all.iter().enumerate() {
            out.push_str(&format!("  {:<2}  {}\n", n + 1, chapter_name(title)));
        }
        out.push_str(&format!(
            "\nOpen a chapter with `{}`, or by a word of its title: `{}`.",
            cmd("tutorial 1"),
            cmd("tutorial strings")
        ));
        return Ok(Doc::new(Style::Listing, out));
    };
    let wanted = query.to_lowercase();
    let by_number = wanted.parse::<usize>().ok().filter(|n| (1..=all.len()).contains(n)).map(|n| n - 1);
    let words = |title: &str| chapter_name(title).to_lowercase();
    let found = by_number
        .or_else(|| all.iter().position(|c| words(&c.0).split(|ch: char| !ch.is_alphanumeric()).any(|w| w.starts_with(&wanted))))
        .or_else(|| all.iter().position(|c| words(&c.0).contains(&wanted)));
    let Some(n) = found else {
        return Err(format!(
            "The tutorial has no chapter `{}`. Chapters: {}",
            query,
            all.iter().enumerate().map(|(n, c)| format!("{} {}", n + 1, chapter_name(&c.0))).collect::<Vec<_>>().join(", ")
        ));
    };
    let (title, body) = &all[n];
    let next = match all.get(n + 1) {
        Some((next, _)) => format!("Next: `{}` ({}).", cmd(&format!("tutorial {}", n + 2)), chapter_name(next)),
        None => format!(
            "That was the last chapter. `{}` has everything on one page, and `{}` explains any function.",
            cmd("cheatsheet"),
            cmd("help <name>")
        ),
    };
    Ok(Doc::new(Style::Markdown, format!("## {}\n\n{}\n\n{}\n", title, body.trim(), next)))
}

fn category_help(key: &str, title: &str) -> String {
    let mut out = format!("{}\n\n", title);
    let items: Vec<&Builtin> = in_category(key).collect();
    let width = items.iter().map(|b| b.sig.len()).max().unwrap_or(0).min(46);
    for b in items {
        out.push_str(&format!("  {:<width$}  {}\n", b.sig, summary(b), width = width));
    }
    out.push_str(&details_hint());
    out
}

fn details_hint() -> String {
    format!("\nUse `{}` for details and examples.", cmd("help <name>"))
}

fn function_help(b: &Builtin) -> String {
    let title = CATEGORIES.iter().find(|c| c.0 == b.cat).map(|c| c.1).unwrap_or(b.cat);
    match method_form(b) {
        Some(method) => format!("{}\n\n{}\n\n[{}]  Also as a method: {}", b.sig, b.doc, title, method),
        None => format!("{}\n\n{}\n\n[{}]", b.sig, b.doc, title),
    }
}

/// Look up help: no topic = overview; a function name; a category; or a cheat sheet section.
/// `Err` carries the message to show when nothing matches.
pub fn find(topic: Option<&str>) -> Result<Doc, String> {
    let Some(topic) = topic.map(|t| t.trim()).filter(|t| !t.is_empty()) else {
        return Ok(Doc::new(Style::Listing, overview()));
    };
    if topic == "--markdown" {
        return Ok(Doc::new(Style::Plain, markdown_reference()));
    }
    let lower = topic.to_lowercase();
    // What the thing is called elsewhere: the function that does it here.
    let name = match lower.as_str() {
        "include" | "source" | "require" | "load" => "import",
        "excel" | "xls" | "xlsx" | "workbook" | "spreadsheet" => "read_xlsx",
        "archive" | "zipfile" | "unpack" | "extract" => "unzip",
        "setdefault" | "defaultdict" | "append_to" => "push_to",
        "counter" | "tally" | "increment" | "incr" => "inc",
        "timezone" | "tz" | "strftime" => "date",
        _ => topic.trim_end_matches("()"),
    };
    // `help for`, `help try`, `help $?`: language constructs live in the cheat sheet.
    // (Names that are also functions, like `int` and `range`, show the function, which is what was asked.)
    if builtins::lookup(name).is_none() {
        if let Some((title, body)) = construct_section(&lower).and_then(find_section) {
            return Ok(Doc::new(
                Style::Markdown,
                format!(
                    "`{}` is part of the language, not a function. From the cheat sheet (`{}`):\n\n## {}\n\n{}",
                    topic,
                    cmd(&format!("cheatsheet {}", section_key(&title))),
                    title,
                    body.trim()
                ),
            ));
        }
    }
    if let Some(b) = builtins::lookup(name) {
        return Ok(Doc::new(Style::Function, function_help(b)));
    }
    if lower == "functions" || lower == "builtins" {
        let mut out = String::new();
        for (key, title) in CATEGORIES {
            out.push_str(category_help(key, title).trim_end_matches(details_hint().as_str()));
            out.push('\n');
        }
        out.push_str(details_hint().trim_start());
        return Ok(Doc::new(Style::Listing, out));
    }
    if lower == "cheatsheet" || lower == "all" {
        return cheatsheet(None);
    }
    if lower == "tutorial" {
        return tutorial(None);
    }
    if let Some((key, title)) = CATEGORIES.iter().find(|c| c.0 == lower) {
        return Ok(Doc::new(Style::Listing, category_help(key, title)));
    }
    if let Some((title, body)) = find_section(&lower) {
        return Ok(Doc::new(Style::Markdown, format!("## {}\n\n{}", title, body.trim())));
    }
    // Last resort: functions that mention every word asked for ("balm help json", "balm help time
    // zone") in their name or first sentence; if none does, those that mention them further down.
    let words: Vec<&str> = lower.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| w.len() >= 3).collect();
    let mentions = |text: &str, word: &str| text.to_lowercase().split(|c: char| !c.is_alphanumeric()).any(|w| w.starts_with(word));
    let mut related: Vec<&Builtin> = builtins::all().iter().filter(|b| words.iter().all(|w| b.name.contains(w) || mentions(&summary(b), w))).collect();
    if related.is_empty() {
        related = builtins::all().iter().filter(|b| words.iter().all(|w| mentions(b.sig, w) || mentions(b.doc, w))).collect();
    }
    if !related.is_empty() && !words.is_empty() {
        let width = related.iter().map(|b| b.sig.len()).max().unwrap_or(0).min(46);
        let mut out = format!("Functions related to `{}`:\n\n", topic);
        for b in related {
            out.push_str(&format!("  {:<width$}  {}\n", b.sig, summary(b), width = width));
        }
        out.push_str(&details_hint());
        return Ok(Doc::new(Style::Listing, out));
    }
    let mut candidates: Vec<&str> = builtins::names().collect();
    candidates.extend(CATEGORIES.iter().map(|c| c.0));
    let mut out = format!("No help for `{}`.", topic);
    if let Some(s) = closest(name, candidates.into_iter()) {
        out.push_str(&format!(" Did you mean `{}`?", s));
    }
    out.push_str(&format!("\nRun `{}` to see all topics and functions.", cmd("help")));
    Err(out)
}

/// The built-in function reference as Markdown (docs/builtins.md is generated from this).
pub fn markdown_reference() -> String {
    let mut out = String::from(
        "# Built-in function reference\n\n\
         <!-- Generated by `balm help --markdown`. Do not edit by hand. -->\n\n\
         Every function can also be called as a method: `value.name(args)` is the same as `name(value, args)`.\n\
         A `?` after a parameter means it is optional. From the command line, `balm help <name>` shows the same text.\n\n",
    );
    for (key, title) in CATEGORIES {
        let items: Vec<&Builtin> = in_category(key).collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("- [{}](#{}): ", title, title.to_lowercase().replace(' ', "-")));
        out.push_str(&items.iter().map(|b| format!("[`{}`](#{})", b.name, b.name)).collect::<Vec<_>>().join(" "));
        out.push('\n');
    }
    for (key, title) in CATEGORIES {
        let items: Vec<&Builtin> = in_category(key).collect();
        if items.is_empty() {
            continue;
        }
        out.push_str(&format!("\n## {}\n", title));
        for b in items {
            out.push_str(&format!("\n### {}\n\n```\n{}\n```\n\n", b.name, b.sig));
            let mut in_code = false;
            for line in b.doc.lines() {
                let is_example = line.starts_with("  ");
                if is_example && !in_code {
                    out.push_str("\n```balm\n");
                    in_code = true;
                } else if !is_example && in_code {
                    out.push_str("```\n\n");
                    in_code = false;
                }
                if is_example {
                    out.push_str(line.strip_prefix("  ").unwrap_or(line));
                    out.push('\n');
                } else {
                    out.push_str(line);
                    out.push_str("  \n");
                }
            }
            if in_code {
                out.push_str("```\n");
            }
        }
    }
    out
}
