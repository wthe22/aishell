//! Errors, source spans, and control-flow signals.

use crate::value::Value;
use std::cell::RefCell;
use std::rc::Rc;

/// A region of a source file. `src` indexes the global source table.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub start: u32,
    pub end: u32,
    pub src: u16,
}

impl Span {
    pub fn new(start: usize, end: usize, src: u16) -> Span {
        Span { start: start as u32, end: end as u32, src }
    }
    pub fn to(self, other: Span) -> Span {
        Span { start: self.start.min(other.start), end: self.end.max(other.end), src: self.src }
    }
}

pub struct Source {
    pub name: String,
    pub text: Rc<str>,
}

thread_local! {
    static SOURCES: RefCell<Vec<Source>> = const { RefCell::new(Vec::new()) };
}

pub fn add_source(name: &str, text: &str) -> (u16, Rc<str>) {
    SOURCES.with(|s| {
        let mut s = s.borrow_mut();
        let text: Rc<str> = Rc::from(text);
        s.push(Source { name: name.to_string(), text: text.clone() });
        ((s.len() - 1) as u16, text)
    })
}

/// (file name, line, column, line text) for a span start. Lines and columns are 1-based.
pub fn locate(span: Span) -> Option<(String, usize, usize, String)> {
    SOURCES.with(|s| {
        let s = s.borrow();
        let src = s.get(span.src as usize)?;
        let text: &str = &src.text;
        let start = (span.start as usize).min(text.len());
        let line_start = text[..start].rfind('\n').map(|i| i + 1).unwrap_or(0);
        let line_end = text[start..].find('\n').map(|i| i + start).unwrap_or(text.len());
        let line_no = text[..start].matches('\n').count() + 1;
        let col = text[line_start..start].chars().count() + 1;
        let line_text = text[line_start..line_end].trim_end_matches('\r').to_string();
        Some((src.name.clone(), line_no, col, line_text))
    })
}

/// The source text a span covers.
pub fn text(span: Span) -> Option<String> {
    SOURCES.with(|s| {
        let s = s.borrow();
        let text: &str = &s.get(span.src as usize)?.text;
        text.get(span.start as usize..span.end as usize).map(str::to_string)
    })
}

fn span_text_len(span: Span) -> usize {
    SOURCES.with(|s| {
        let s = s.borrow();
        match s.get(span.src as usize) {
            Some(src) => {
                let text: &str = &src.text;
                let a = (span.start as usize).min(text.len());
                let b = (span.end as usize).min(text.len()).max(a);
                let seg = &text[a..b];
                let first_line = seg.split('\n').next().unwrap_or("");
                first_line.trim_end_matches('\r').chars().count().max(1)
            }
            None => 1,
        }
    })
}

#[derive(Clone)]
pub struct BalmError {
    /// Category: "error", "syntax", "type", "command", "io", "timeout", "assert", ...
    pub kind: String,
    pub msg: String,
    pub span: Option<Span>,
    pub hint: Option<String>,
    /// Extra fields exposed to `catch e` (e.g. `code`, `cmd`, `status`).
    pub extra: Vec<(String, Value)>,
    pub trace: Vec<String>,
}

impl BalmError {
    pub fn new(msg: impl Into<String>) -> BalmError {
        BalmError { kind: "error".into(), msg: msg.into(), span: None, hint: None, extra: vec![], trace: vec![] }
    }
    pub fn kind(mut self, kind: &str) -> BalmError {
        self.kind = kind.to_string();
        self
    }
    pub fn hint(mut self, hint: impl Into<String>) -> BalmError {
        self.hint = Some(hint.into());
        self
    }
    pub fn span(mut self, span: Span) -> BalmError {
        self.span = Some(span);
        self
    }
    /// Attach a span only if the error does not already carry one.
    pub fn at(mut self, span: Span) -> BalmError {
        if self.span.is_none() {
            self.span = Some(span);
        }
        self
    }
    pub fn with(mut self, key: &str, value: Value) -> BalmError {
        self.extra.push((key.to_string(), value));
        self
    }

    /// Render a human-friendly report with a source excerpt.
    pub fn render(&self, color: bool) -> String {
        let (red, blue, bold, dim, reset) =
            if color { ("\x1b[1;31m", "\x1b[1;34m", "\x1b[1m", "\x1b[2m", "\x1b[0m") } else { ("", "", "", "", "") };
        let mut out = String::new();
        let label = match self.kind.as_str() {
            "error" => "error".to_string(),
            k => format!("{} error", k),
        };
        out.push_str(&format!("{red}{label}:{reset} {bold}{}{reset}\n", self.msg));
        if let Some(span) = self.span {
            if let Some((file, line, col, text)) = locate(span) {
                let num = line.to_string();
                let pad = " ".repeat(num.len());
                out.push_str(&format!("{pad}{blue}-->{reset} {file}:{line}:{col}\n"));
                out.push_str(&format!("{pad} {blue}|{reset}\n"));
                out.push_str(&format!("{blue}{num} |{reset} {}\n", text.replace('\t', " ")));
                let width = span_text_len(span).min(text.chars().count().saturating_sub(col - 1).max(1));
                out.push_str(&format!(
                    "{pad} {blue}|{reset} {}{red}{}{reset}\n",
                    " ".repeat(col - 1),
                    "^".repeat(width)
                ));
            }
        }
        if let Some(h) = &self.hint {
            for (i, l) in h.lines().enumerate() {
                if i == 0 {
                    out.push_str(&format!("{blue}hint:{reset} {l}\n"));
                } else {
                    out.push_str(&format!("      {l}\n"));
                }
            }
        }
        for t in &self.trace {
            out.push_str(&format!("{dim}  {t}{reset}\n"));
        }
        out
    }
}

/// Non-local control flow. Everything that unwinds the evaluator goes through here.
pub enum Ctl {
    Err(Box<BalmError>),
    Break,
    Continue,
    Return(Value),
    Exit(i32),
}

impl From<BalmError> for Ctl {
    fn from(e: BalmError) -> Ctl {
        Ctl::Err(Box::new(e))
    }
}

pub type Res<T> = Result<T, Ctl>;

pub fn err<T>(msg: impl Into<String>) -> Res<T> {
    Err(Ctl::Err(Box::new(BalmError::new(msg))))
}

pub fn err_hint<T>(msg: impl Into<String>, hint: impl Into<String>) -> Res<T> {
    Err(Ctl::Err(Box::new(BalmError::new(msg).hint(hint))))
}

/// "f() takes 2 arguments, but 1 was given"
pub fn arity_message(callee: &str, want: &str, given: usize) -> String {
    let noun = if want == "1" { "argument" } else { "arguments" };
    let verb = if given == 1 { "was" } else { "were" };
    format!("{} takes {} {}, but {} {} given", callee, want, noun, given, verb)
}

/// Convert an io::Error for a path into a readable Balm error.
pub fn io_err(action: &str, path: &str, e: std::io::Error) -> Ctl {
    let why = match e.kind() {
        std::io::ErrorKind::NotFound => "no such file or directory".to_string(),
        std::io::ErrorKind::PermissionDenied => "permission denied".to_string(),
        std::io::ErrorKind::AlreadyExists => "already exists".to_string(),
        _ => e.to_string(),
    };
    Ctl::Err(Box::new(
        BalmError::new(format!("cannot {action} '{path}': {why}")).kind("io").with("path", Value::str(path)),
    ))
}

/// Suggest the closest name from a list (for "did you mean" hints).
pub fn closest<'a>(name: &str, candidates: impl Iterator<Item = &'a str>) -> Option<String> {
    let mut best: Option<(usize, &str)> = None;
    for c in candidates {
        let d = edit_distance(name, c);
        // very short names are all "close" to each other; only suggest a difference in case for those
        let limit = if name.chars().count() <= 2 { 0 } else { (name.len().max(c.len()) / 3).max(1) };
        if d <= limit && best.map(|(bd, _)| d < bd).unwrap_or(true) {
            best = Some((d, c));
        }
    }
    best.map(|(_, c)| c.to_string())
}

/// Edit distance where swapping two neighbouring letters counts as one edit, like an insertion,
/// deletion or substitution does (swaps are the most common typo: `coutn` for `count`).
/// Comparison ignores ASCII case.
fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().map(|c| c.to_ascii_lowercase()).collect();
    let b: Vec<char> = b.chars().map(|c| c.to_ascii_lowercase()).collect();
    let mut before: Vec<usize> = vec![0; b.len() + 1];
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for i in 1..=a.len() {
        let mut cur = vec![i; b.len() + 1];
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                cur[j] = cur[j].min(before[j - 2] + 1);
            }
        }
        before = prev;
        prev = cur;
    }
    prev[b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_counts_a_swap_as_one_edit() {
        assert_eq!(edit_distance("count", "count"), 0);
        assert_eq!(edit_distance("coutn", "count"), 1);
        assert_eq!(edit_distance("nmae", "name"), 1);
        assert_eq!(edit_distance("uper", "upper"), 1);
        assert_eq!(edit_distance("Upper", "upper"), 0);
        assert_eq!(edit_distance("abc", "xyz"), 3);
        assert_eq!(edit_distance("", "abc"), 3);
    }

    #[test]
    fn closest_suggests_only_near_misses() {
        let names = ["print", "printn", "push", "count"];
        assert_eq!(closest("pritn", names.iter().copied()), Some("print".to_string()));
        assert_eq!(closest("coutn", names.iter().copied()), Some("count".to_string()));
        assert_eq!(closest("zebra", names.iter().copied()), None);
        assert_eq!(closest("x", names.iter().copied()), None);
    }
}
