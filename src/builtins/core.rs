//! Core builtins: output, input, type conversion, assertions, modules.

use super::{Args, Builtin};
use crate::error::{add_source, err, err_hint, io_err, locate, BalmError, Ctl};
use crate::interp::{Interp, Scope};
use crate::reg;
use crate::value::Value;
use indexmap::IndexMap;
use std::io::{BufRead, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};

fn render(a: &Args) -> String {
    let parts: Vec<String> = a
        .vals
        .iter()
        .map(|v| match v {
            Value::List(_) | Value::Record(_) => v.pretty(100),
            _ => v.display(),
        })
        .collect();
    parts.join(" ")
}

pub fn deep_clone(v: &Value) -> Value {
    match v {
        Value::List(l) => Value::list(l.borrow().iter().map(deep_clone).collect()),
        Value::Record(r) => Value::record(r.borrow().iter().map(|(k, v)| (k.clone(), deep_clone(v))).collect()),
        other => other.clone(),
    }
}

pub fn parse_int(s: &str) -> Option<i64> {
    let s = s.trim();
    let (neg, body) = match s.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, s.strip_prefix('+').unwrap_or(s)),
    };
    if body.is_empty() {
        return None;
    }
    let lower = body.to_ascii_lowercase();
    let (radix, digits) = if let Some(d) = lower.strip_prefix("0x") {
        (16, d.to_string())
    } else if let Some(d) = lower.strip_prefix("0b") {
        (2, d.to_string())
    } else if let Some(d) = lower.strip_prefix("0o") {
        (8, d.to_string())
    } else {
        (10, lower.clone())
    };
    let digits: String = digits.chars().filter(|c| *c != '_').collect();
    if digits.is_empty() {
        return None;
    }
    let text = if neg { format!("-{}", digits) } else { digits };
    i64::from_str_radix(&text, radix).ok()
}

/// Should ANSI colors be written to this stream?
pub fn use_color(is_tty: bool) -> bool {
    if std::env::var_os("NO_COLOR").map(|v| !v.is_empty()).unwrap_or(false) {
        return false;
    }
    if std::env::var_os("FORCE_COLOR").map(|v| !v.is_empty() && v != "0").unwrap_or(false) {
        return true;
    }
    is_tty
}

fn style_codes(spec: &str) -> Result<String, String> {
    let mut codes = Vec::new();
    for word in spec.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()) {
        let code = match word {
            "bold" => "1",
            "dim" => "2",
            "italic" => "3",
            "underline" => "4",
            "reverse" => "7",
            "black" => "30",
            "red" => "31",
            "green" => "32",
            "yellow" => "33",
            "blue" => "34",
            "magenta" => "35",
            "cyan" => "36",
            "white" => "37",
            "gray" | "grey" => "90",
            "bg_red" => "41",
            "bg_green" => "42",
            "bg_yellow" => "43",
            "bg_blue" => "44",
            other => {
                return Err(format!(
                    "unknown style `{}` (use: bold dim italic underline reverse black red green yellow blue magenta cyan white gray bg_red bg_green bg_yellow bg_blue)",
                    other
                ))
            }
        };
        codes.push(code);
    }
    Ok(codes.join(";"))
}

/// Render rows (records or lists) as an aligned text table.
/// Number of characters a string takes on screen, not counting ANSI style sequences from style().
fn visible_width(s: &str) -> usize {
    let mut n = 0;
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // skip "ESC [ ... letter"
            for d in chars.by_ref() {
                if d.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            n += 1;
        }
    }
    n
}

/// Text that reads as a number, optionally with separators and a short unit:
/// "42", "-1,299.00", "25.6%", "1.5 KB", "250ms". Such table columns are right-aligned.
fn looks_numeric(s: &str) -> bool {
    let s = s.trim();
    let s = s.strip_prefix(['-', '+']).unwrap_or(s);
    let digits_end = s.find(|c: char| !(c.is_ascii_digit() || c == ',' || c == '_')).unwrap_or(s.len());
    if digits_end == 0 || !s.as_bytes()[0].is_ascii_digit() {
        return false;
    }
    let mut rest = &s[digits_end..];
    if let Some(frac) = rest.strip_prefix('.') {
        let frac_end = frac.find(|c: char| !c.is_ascii_digit()).unwrap_or(frac.len());
        if frac_end == 0 {
            return false;
        }
        rest = &frac[frac_end..];
    }
    let unit = rest.strip_prefix(' ').unwrap_or(rest);
    unit == "%" || (unit.len() <= 3 && unit.chars().all(|c| c.is_ascii_alphabetic()))
}

pub fn table(rows: &[Value], columns: Option<Vec<String>>) -> Result<String, String> {
    let mut cols: Vec<String> = columns.unwrap_or_default();
    let records = rows.iter().all(|r| matches!(r, Value::Record(_)));
    if cols.is_empty() && records {
        for r in rows {
            if let Value::Record(r) = r {
                for k in r.borrow().keys() {
                    if !cols.contains(k) {
                        cols.push(k.clone());
                    }
                }
            }
        }
    }
    let mut grid: Vec<Vec<String>> = Vec::new();
    let mut numeric: Vec<bool> = Vec::new();
    let cell = |v: &Value| -> String {
        match v {
            Value::Null => String::new(),
            other => other.display().replace('\n', "\\n"),
        }
    };
    for row in rows {
        let cells: Vec<Value> = match row {
            Value::Record(r) => cols.iter().map(|c| r.borrow().get(c).cloned().unwrap_or(Value::Null)).collect(),
            Value::List(l) => l.borrow().clone(),
            other => vec![other.clone()],
        };
        if numeric.len() < cells.len() {
            numeric.resize(cells.len(), true);
        }
        for (i, c) in cells.iter().enumerate() {
            let is_number = match c {
                Value::Int(_) | Value::Float(_) | Value::Null => true,
                Value::Str(s) => looks_numeric(s),
                _ => false,
            };
            if !is_number {
                numeric[i] = false;
            }
        }
        grid.push(cells.iter().map(cell).collect());
    }
    let ncols = grid.iter().map(|r| r.len()).max().unwrap_or(0).max(cols.len());
    numeric.resize(ncols, false);
    let mut widths = vec![0usize; ncols];
    for (i, c) in cols.iter().enumerate() {
        widths[i] = visible_width(c);
    }
    for r in &grid {
        for (i, c) in r.iter().enumerate() {
            widths[i] = widths[i].max(visible_width(c));
        }
    }
    let fmt_row = |cells: &[String]| -> String {
        let mut line = String::new();
        for i in 0..ncols {
            let text = cells.get(i).map(|s| s.as_str()).unwrap_or("");
            let pad = " ".repeat(widths[i].saturating_sub(visible_width(text)));
            if i > 0 {
                line.push_str("  ");
            }
            if numeric[i] {
                line.push_str(&pad);
                line.push_str(text);
            } else {
                line.push_str(text);
                line.push_str(&pad);
            }
        }
        line.trim_end().to_string()
    };
    let mut out = Vec::new();
    if !cols.is_empty() {
        out.push(fmt_row(&cols));
        out.push(widths.iter().map(|w| "-".repeat((*w).max(1))).collect::<Vec<_>>().join("  "));
    }
    for r in &grid {
        out.push(fmt_row(r));
    }
    Ok(out.join("\n"))
}

/// Has anything been read from stdin yet? What a program is given there may begin with a byte
/// order mark (Windows PowerShell 5.1 puts one in front of what it pipes): it marks the encoding
/// and is not part of the text, so the first read drops it, as read() does for a file.
static STDIN_READ: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn first_read_of_stdin() -> bool {
    !STDIN_READ.swap(true, std::sync::atomic::Ordering::Relaxed)
}

pub fn without_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// The next line of stdin with its line ending, or None at the end of input.
fn stdin_line() -> std::io::Result<Option<String>> {
    let first = first_read_of_stdin();
    let mut line = String::new();
    if std::io::stdin().lock().read_line(&mut line)? == 0 {
        return Ok(None);
    }
    Ok(Some(if first { without_bom(&line).to_string() } else { line }))
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "output", "print", "print(...values)",
        "Print values to stdout, separated by spaces, followed by a newline.\nStrings print as-is; lists and records print in Balm notation (long ones over several lines).\n  print(\"built\", count, \"files\")",
        |_it, a| {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(render(a).as_bytes());
            let _ = out.write_all(b"\n");
            let _ = out.flush();
            Ok(Value::Null)
        });
    reg!(v, "output", "printn", "printn(...values)",
        "Like print(), but without the trailing newline (for prompts and progress).\n  printn(\"working... \")",
        |_it, a| {
            let mut out = std::io::stdout().lock();
            let _ = out.write_all(render(a).as_bytes());
            let _ = out.flush();
            Ok(Value::Null)
        });
    reg!(v, "output", "eprint", "eprint(...values)",
        "Print values to stderr (for warnings and diagnostics that should not mix with output).\n  eprint(\"warning: config not found\")",
        |_it, a| {
            let mut out = std::io::stderr().lock();
            let _ = out.write_all(render(a).as_bytes());
            let _ = out.write_all(b"\n");
            Ok(Value::Null)
        });
    reg!(v, "output", "dbg", "dbg(value, label?) -> value",
        "Print a value in Balm notation to stderr with its source location, and return it unchanged.\n  let n = dbg(len(files), \"count\")   # [build.balm:3] count = 12",
        |_it, a| {
            a.arity(1, 2)?;
            let loc = locate(a.span)
                .map(|(f, l, _, _)| format!("[{}:{}] ", f.rsplit(['/', '\\']).next().unwrap_or(&f), l))
                .unwrap_or_default();
            let label = a.opt_str(1)?.map(|l| format!("{} = ", l)).unwrap_or_default();
            eprintln!("{}{}{}", loc, label, a.get(0).pretty(100));
            Ok(a.get(0).clone())
        });
    reg!(v, "output", "input", "input(prompt?) -> str | null",
        "Read one line from stdin (without the newline). Returns null at end of input.\nThe prompt goes to stderr, so it never ends up in captured or redirected output.\n  let name = input(\"Your name: \") ?? \"anonymous\"",
        |_it, a| {
            a.arity(0, 1)?;
            if let Some(p) = a.opt_str(0)? {
                let _ = std::io::stdout().flush();
                eprint!("{}", p);
                let _ = std::io::stderr().flush();
            }
            match stdin_line() {
                Ok(None) => Ok(Value::Null),
                Ok(Some(line)) => Ok(Value::str(line.trim_end_matches(['\n', '\r']))),
                Err(e) => err(format!("input(): {}", e)),
            }
        });
    reg!(v, "output", "read_stdin", "read_stdin() -> str",
        "Read all of stdin as text (for scripts used in a pipeline).\n  let data = from_json(read_stdin())",
        |_it, a| {
            a.arity(0, 0)?;
            let first = first_read_of_stdin();
            let mut buf = Vec::new();
            std::io::stdin().lock().read_to_end(&mut buf).map_err(|e| Ctl::from(BalmError::new(format!("read_stdin(): {}", e))))?;
            let text = String::from_utf8_lossy(&buf);
            Ok(Value::str(if first { without_bom(&text) } else { &text }))
        });
    reg!(v, "output", "confirm", "confirm(question) -> bool",
        "Ask a yes/no question (shown on stderr with \" [y/N] \" appended). Returns true for y/yes; false for anything else,\nincluding end of input, so a script run without a terminal takes the safe answer.\n  if confirm(\"Delete build directory?\") { rm(\"build\") }",
        |_it, a| {
            a.arity(1, 1)?;
            let _ = std::io::stdout().flush();
            eprint!("{} [y/N] ", a.str(0)?);
            let _ = std::io::stderr().flush();
            let line = stdin_line().ok().flatten().unwrap_or_default();
            Ok(Value::Bool(matches!(line.trim().to_lowercase().as_str(), "y" | "yes")))
        });
    reg!(v, "output", "style", "style(text, styles) -> str",
        "Wrap text in ANSI styles when stdout is a terminal (plain text otherwise; honors NO_COLOR / FORCE_COLOR).\nStyles: bold dim italic underline reverse, black red green yellow blue magenta cyan white gray, bg_red bg_green bg_yellow bg_blue.\n  print(style(\"FAILED\", \"red bold\"))",
        |_it, a| {
            a.arity(2, 2)?;
            let text = a.get(0).display();
            let codes = style_codes(&a.str(1)?).map_err(|m| Ctl::from(BalmError::new(format!("style(): {}", m))))?;
            if codes.is_empty() || !use_color(std::io::stdout().is_terminal()) {
                return Ok(Value::str(text));
            }
            Ok(Value::str(format!("\x1b[{}m{}\x1b[0m", codes, text)))
        });
    reg!(v, "output", "table", "table(rows, columns?) -> str",
        "Format a list of records (or a list of lists) as an aligned text table.\nA column is right-aligned when all its values are numbers or number-like text (\"1,299.00\", \"25.6%\", \"1.5 KB\").\n`columns` picks and orders the record fields to show.\n  print(table([{name: \"a.txt\", size: 120}, {name: \"b.txt\", size: 7}]))",
        |_it, a| {
            a.arity(1, 2)?;
            let rows = a.items(0)?;
            let cols = if a.has(1) {
                Some(a.items(1)?.iter().map(|c| c.display()).collect())
            } else {
                None
            };
            table(&rows, cols).map(Value::str).map_err(|m| BalmError::new(m).into())
        });

    // ------------------------------------------------------------ types
    reg!(v, "types", "type", "type(value) -> str",
        "The type name of a value: null, bool, int, float, str, list, record, fn, process, env.\n  if type(x) == \"list\" { ... }",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::str(a.get(0).type_name()))
        });
    reg!(v, "types", "str", "str(value) -> str",
        "Convert any value to its text form (what print and interpolation show).\n  str(42)  # \"42\"",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::str(a.get(0).display()))
        });
    reg!(v, "types", "repr", "repr(value) -> str",
        "Balm literal notation of a value: strings are quoted and escaped.\n  repr(\"a b\")  # \"\\\"a b\\\"\"",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::str(a.get(0).repr()))
        });
    reg!(v, "types", "int", "int(value, fallback?) -> int",
        "Convert to an integer. Strings are parsed (\"42\", \"-7\", \"0xff\", \"1_000\"); floats are truncated.\nFails if the value is not a valid integer, unless a fallback is given.\n  int(\"42\")  # 42\n  int(\"abc\", 0)  # 0",
        |_it, a| {
            a.arity(1, 2)?;
            let r = match a.get(0) {
                Value::Int(i) => Some(*i),
                Value::Float(f) if f.is_finite() && f.abs() < 9.2e18 => Some(f.trunc() as i64),
                Value::Bool(b) => Some(*b as i64),
                Value::Str(s) => parse_int(s),
                _ => None,
            };
            match r {
                Some(i) => Ok(Value::Int(i)),
                None if a.len() == 2 => Ok(a.get(1).clone()),
                None => err_hint(
                    format!("int(): cannot convert {} to an int", a.get(0).repr()),
                    "pass a fallback to avoid the error: int(text, 0)",
                ),
            }
        });
    reg!(v, "types", "float", "float(value, fallback?) -> float",
        "Convert to a float. Strings are parsed (\"3.14\", \"1e9\").\nFails if the value is not a number, unless a fallback is given.\n  float(\"2.5\")  # 2.5",
        |_it, a| {
            a.arity(1, 2)?;
            let r = match a.get(0) {
                Value::Int(i) => Some(*i as f64),
                Value::Float(f) => Some(*f),
                Value::Str(s) => s.trim().replace('_', "").parse::<f64>().ok(),
                _ => None,
            };
            match r {
                Some(f) => Ok(Value::Float(f)),
                None if a.len() == 2 => Ok(a.get(1).clone()),
                None => err_hint(
                    format!("float(): cannot convert {} to a float", a.get(0).repr()),
                    "pass a fallback to avoid the error: float(text, 0.0)",
                ),
            }
        });
    reg!(v, "types", "len", "len(value) -> int",
        "Number of characters in a string, items in a list, or fields in a record.\n  len(\"héllo\")  # 5",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::Int(match a.get(0) {
                Value::Str(s) => s.chars().count() as i64,
                Value::List(l) => l.borrow().len() as i64,
                Value::Record(r) => r.borrow().len() as i64,
                _ => return a.bad(0, "a str, list or record"),
            }))
        });
    reg!(v, "types", "is_empty", "is_empty(value) -> bool",
        "True for \"\", [], {} and null.\n  if args.is_empty() { print(\"usage: ...\") }",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::Bool(match a.get(0) {
                Value::Null => true,
                Value::Str(s) => s.is_empty(),
                Value::List(l) => l.borrow().is_empty(),
                Value::Record(r) => r.borrow().is_empty(),
                _ => return a.bad(0, "a str, list, record or null"),
            }))
        });
    reg!(v, "types", "clone", "clone(value) -> value",
        "Deep copy of a list or record. (Lists and records are shared by reference; clone() gives an independent copy.)\n  let copy = clone(config)",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(deep_clone(a.get(0)))
        });
    reg!(v, "types", "range", "range(end) | range(start, end, step?) -> list",
        "A list of integers from start (default 0) up to but not including end. Same as `start..end` when step is 1.\n  range(3)         # [0, 1, 2]\n  range(10, 0, -5) # [10, 5]",
        |_it, a| {
            a.arity(1, 3)?;
            let (start, end) = if a.len() == 1 { (0, a.int(0)?) } else { (a.int(0)?, a.int(1)?) };
            let step = a.opt_int(2)?.unwrap_or(1);
            if step == 0 {
                return a.fail("step cannot be 0");
            }
            let count = if step > 0 { (end - start + step - 1).max(0) / step } else { (start - end - step - 1).max(0) / (-step) };
            if count > 50_000_000 {
                return a.fail("range is too large (over 50 million items)");
            }
            let mut out = Vec::with_capacity(count as usize);
            let mut i = start;
            while (step > 0 && i < end) || (step < 0 && i > end) {
                out.push(Value::Int(i));
                i += step;
            }
            Ok(Value::list(out))
        });

    // ---------------------------------------------------------- control
    reg!(v, "control", "assert", "assert(condition, message?)",
        "Fail with an error unless the condition is true.\n  assert(exists(\"Cargo.toml\"), \"run this from the project root\")",
        |_it, a| {
            a.arity(1, 2)?;
            if a.bool(0)? {
                return Ok(Value::Null);
            }
            let msg = match a.get(1) {
                Value::Null => "assertion failed".to_string(),
                m => format!("assertion failed: {}", m.display()),
            };
            Err(BalmError::new(msg).kind("assert").into())
        });
    reg!(v, "control", "assert_eq", "assert_eq(actual, expected, message?)",
        "Fail unless the two values are equal; the error shows both.\n  assert_eq(add(2, 2), 4)",
        |_it, a| {
            a.arity(2, 3)?;
            if a.get(0).equals(a.get(1)) {
                return Ok(Value::Null);
            }
            let label = match a.get(2) {
                Value::Null => String::new(),
                m => format!(" ({})", m.display()),
            };
            Err(BalmError::new(format!(
                "assertion failed{}: values differ\n  actual:   {}\n  expected: {}",
                label,
                a.get(0).repr(),
                a.get(1).repr()
            ))
            .kind("assert")
            .into())
        });
    reg!(v, "control", "exit", "exit(code?)",
        "Stop the script with an exit code (default 0). Deferred blocks still run.\n  exit(2)",
        |_it, a| {
            a.arity(0, 1)?;
            Err(Ctl::Exit(a.opt_int(0)?.unwrap_or(0) as i32))
        });
    reg!(v, "control", "help", "help(name?)",
        "Print help: an overview, a topic, or the documentation of one function.\n  help(\"split\")",
        |_it, a| {
            a.arity(0, 1)?;
            let topic = match a.get(0) {
                Value::Null => None,
                Value::Builtin(b) => Some(b.name.to_string()),
                other => Some(other.display()),
            };
            match crate::help::find(topic.as_deref()) {
                Ok(doc) => doc.print(),
                Err(not_found) => println!("{}", not_found),
            }
            Ok(Value::Null)
        });
    reg!(v, "control", "import", "import(path) -> record",
        "Run another Balm file and return its top-level names as a record. Paths are relative to the importing file.\nNames starting with `_` stay private. Each file is loaded once.\n  let util = import(\"lib/util.balm\")\n  util.greet(\"world\")",
        |it, a| {
            a.arity(1, 1)?;
            let p = a.str(0)?;
            let base = it.script_path.as_ref().and_then(|s| Path::new(s).parent().map(|d| d.to_path_buf()));
            let full: PathBuf = match base {
                Some(b) if !Path::new(&*p).is_absolute() => b.join(&*p),
                _ => PathBuf::from(&*p),
            };
            let key = std::path::absolute(&full).unwrap_or_else(|_| full.clone()).to_string_lossy().to_string();
            if let Some(m) = it.modules.get(&key) {
                return Ok(m.clone());
            }
            // through vfs: in a dry run the file may be one the script itself would have written
            let bytes = crate::vfs::read(&full.to_string_lossy()).map_err(|e| io_err("import", &p, e))?;
            let text = String::from_utf8(bytes).map_err(|_| io_err("import", &p, std::io::Error::new(std::io::ErrorKind::InvalidData, "it is not UTF-8 text")))?;
            let (id, src) = add_source(&p, &text);
            let stmts = crate::parser::parse_program(&src, id)?;
            let scope = Scope::new(None);
            Scope::define(&scope, "args", Value::list(vec![]));
            let saved = it.script_path.replace(key.clone());
            it.defers.push(vec![]);
            let r = it.exec_stmts(&stmts, &scope);
            let deferred = it.defers.pop().unwrap_or_default();
            let d = it.run_defers(deferred);
            it.script_path = saved;
            match r {
                Ok(_) | Err(Ctl::Return(_)) => {}
                Err(e) => return Err(e),
            }
            d?;
            let mut names: Vec<(String, Value)> = scope
                .borrow()
                .vars
                .iter()
                .filter(|(k, _)| k.as_str() != "args" && !k.starts_with('_'))
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect();
            names.sort_by(|x, y| x.0.cmp(&y.0));
            let m: IndexMap<String, Value> = names.into_iter().collect();
            let module = Value::record(m);
            it.modules.insert(key, module.clone());
            Ok(module)
        });
}

#[allow(dead_code)]
fn _keep(_: &Interp) {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_looking_text() {
        for yes in ["42", "-7", "1,299.00", "25.6%", "1.5 KB", "250ms", "5.0s", "+3", "1_000"] {
            assert!(looks_numeric(yes), "{yes}");
        }
        for no in ["", "abc", "1.2.3", "2026-03-01", "09:00:21", "1h 2m", "holiday-001", "v2", "1.", ".5", "12 bytes"] {
            assert!(!looks_numeric(no), "{no}");
        }
    }

    #[test]
    fn width_ignores_style_codes() {
        assert_eq!(visible_width("abc"), 3);
        assert_eq!(visible_width("\x1b[31mabc\x1b[0m"), 3);
        assert_eq!(visible_width("h\u{e9}llo"), 5);
    }
}
