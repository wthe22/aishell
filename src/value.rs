//! Runtime values.

use crate::ast::FuncDef;
use crate::builtins::Builtin;
use crate::interp::ScopeRef;
use indexmap::IndexMap;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::rc::Rc;

pub type ListRef = Rc<RefCell<Vec<Value>>>;
pub type RecRef = Rc<RefCell<IndexMap<String, Value>>>;

/// A user-defined function together with the scope it closes over.
pub struct Func {
    pub def: Rc<FuncDef>,
    pub closure: ScopeRef,
}

/// A background process started with `spawn()`.
pub struct ProcHandle {
    pub child: Option<std::process::Child>,
    pub pid: u32,
    pub cmd: String,
    pub out: Option<std::thread::JoinHandle<Vec<u8>>>,
    pub err: Option<std::thread::JoinHandle<Vec<u8>>>,
    pub result: Option<Value>,
}

#[derive(Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Rc<str>),
    List(ListRef),
    Record(RecRef),
    Func(Rc<Func>),
    Builtin(&'static Builtin),
    Proc(Rc<RefCell<ProcHandle>>),
    /// The process environment, exposed as the global `env`.
    Env,
}

impl Value {
    pub fn str(s: impl AsRef<str>) -> Value {
        Value::Str(Rc::from(s.as_ref()))
    }
    pub fn list(v: Vec<Value>) -> Value {
        Value::List(Rc::new(RefCell::new(v)))
    }
    pub fn record(m: IndexMap<String, Value>) -> Value {
        Value::Record(Rc::new(RefCell::new(m)))
    }
    pub fn strs<I: IntoIterator<Item = S>, S: AsRef<str>>(items: I) -> Value {
        Value::list(items.into_iter().map(Value::str).collect())
    }

    pub fn type_name(&self) -> &'static str {
        match self {
            Value::Null => "null",
            Value::Bool(_) => "bool",
            Value::Int(_) => "int",
            Value::Float(_) => "float",
            Value::Str(_) => "str",
            Value::List(_) => "list",
            Value::Record(_) => "record",
            Value::Func(_) | Value::Builtin(_) => "fn",
            Value::Proc(_) => "process",
            Value::Env => "env",
        }
    }

    pub fn is_callable(&self) -> bool {
        matches!(self, Value::Func(_) | Value::Builtin(_))
    }

    pub fn is_null(&self) -> bool {
        matches!(self, Value::Null)
    }

    /// Structural equality. Ints and floats compare numerically.
    pub fn equals(&self, other: &Value) -> bool {
        match (self, other) {
            (Value::Null, Value::Null) => true,
            (Value::Bool(a), Value::Bool(b)) => a == b,
            (Value::Int(a), Value::Int(b)) => a == b,
            (Value::Float(a), Value::Float(b)) => a == b,
            (Value::Int(a), Value::Float(b)) | (Value::Float(b), Value::Int(a)) => (*a as f64) == *b,
            (Value::Str(a), Value::Str(b)) => a == b,
            (Value::List(a), Value::List(b)) => {
                if Rc::ptr_eq(a, b) {
                    return true;
                }
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len() && a.iter().zip(b.iter()).all(|(x, y)| x.equals(y))
            }
            (Value::Record(a), Value::Record(b)) => {
                if Rc::ptr_eq(a, b) {
                    return true;
                }
                let (a, b) = (a.borrow(), b.borrow());
                a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).map(|w| v.equals(w)).unwrap_or(false))
            }
            (Value::Func(a), Value::Func(b)) => Rc::ptr_eq(a, b),
            (Value::Builtin(a), Value::Builtin(b)) => a.name == b.name,
            (Value::Proc(a), Value::Proc(b)) => Rc::ptr_eq(a, b),
            (Value::Env, Value::Env) => true,
            _ => false,
        }
    }

    /// Ordering for `<`, `sort`, `min`, `max`. Mixed types are an error.
    pub fn compare(&self, other: &Value) -> Result<Ordering, String> {
        match (self, other) {
            (Value::Int(a), Value::Int(b)) => Ok(a.cmp(b)),
            (Value::Int(_) | Value::Float(_), Value::Int(_) | Value::Float(_)) => {
                let (a, b) = (self.as_f64().unwrap(), other.as_f64().unwrap());
                a.partial_cmp(&b).ok_or_else(|| "cannot order nan".to_string())
            }
            (Value::Str(a), Value::Str(b)) => Ok(a.cmp(b)),
            (Value::Bool(a), Value::Bool(b)) => Ok(a.cmp(b)),
            (Value::List(a), Value::List(b)) => {
                let (a, b) = (a.borrow(), b.borrow());
                for (x, y) in a.iter().zip(b.iter()) {
                    let o = x.compare(y)?;
                    if o != Ordering::Equal {
                        return Ok(o);
                    }
                }
                Ok(a.len().cmp(&b.len()))
            }
            _ => Err(format!("cannot compare {} with {}", self.type_name(), other.type_name())),
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Int(i) => Some(*i as f64),
            Value::Float(f) => Some(*f),
            _ => None,
        }
    }

    /// The text you get from `str(x)`, `print(x)` and string interpolation.
    pub fn display(&self) -> String {
        match self {
            Value::Str(s) => s.to_string(),
            _ => self.repr(),
        }
    }

    /// Balm literal notation: strings are quoted.
    pub fn repr(&self) -> String {
        let mut out = String::new();
        write_repr(self, &mut out, 0);
        out
    }

    /// Like `repr`, but breaks long lists/records over multiple lines.
    pub fn pretty(&self, width: usize) -> String {
        let mut out = String::new();
        write_pretty(self, &mut out, 0, width);
        out
    }
}

pub fn fmt_float(f: f64) -> String {
    if f.is_nan() {
        "nan".into()
    } else if f.is_infinite() {
        if f > 0.0 { "inf".into() } else { "-inf".into() }
    } else if f.fract() == 0.0 && f.abs() < 1e16 {
        format!("{:.1}", f)
    } else if f.abs() >= 1e16 || (f != 0.0 && f.abs() < 1e-5) {
        format!("{:e}", f)
    } else {
        format!("{}", f)
    }
}

pub fn is_ident(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// Quote a string as a Balm literal. Prefers a raw `'...'` form when that is cleaner.
pub fn quote_str(s: &str) -> String {
    let needs_escape = s.contains(['"', '\\', '{']);
    let raw_ok = !s.contains('\'') && !s.chars().any(|c| c.is_control());
    if needs_escape && raw_ok {
        return format!("'{}'", s);
    }
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '{' => out.push_str("\\{"),
            '\x1b' => out.push_str("\\e"),
            c if c.is_control() => out.push_str(&format!("\\u{{{:x}}}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn write_key(k: &str, out: &mut String) {
    if is_ident(k) {
        out.push_str(k);
    } else {
        out.push_str(&quote_str(k));
    }
}

fn write_repr(v: &Value, out: &mut String, depth: usize) {
    if depth > 64 {
        out.push_str("...");
        return;
    }
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => out.push_str(&fmt_float(*f)),
        Value::Str(s) => out.push_str(&quote_str(s)),
        Value::List(l) => match l.try_borrow() {
            Ok(l) => {
                out.push('[');
                for (i, x) in l.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    write_repr(x, out, depth + 1);
                }
                out.push(']');
            }
            Err(_) => out.push_str("[...]"),
        },
        Value::Record(r) => match r.try_borrow() {
            Ok(r) => {
                out.push('{');
                for (i, (k, x)) in r.iter().enumerate() {
                    if i > 0 {
                        out.push_str(", ");
                    }
                    write_key(k, out);
                    out.push_str(": ");
                    write_repr(x, out, depth + 1);
                }
                out.push('}');
            }
            Err(_) => out.push_str("{...}"),
        },
        Value::Func(f) => match &f.def.name {
            Some(n) => out.push_str(&format!("<fn {}>", n)),
            None => out.push_str("<fn>"),
        },
        Value::Builtin(b) => out.push_str(&format!("<builtin {}>", b.name)),
        Value::Proc(p) => out.push_str(&format!("<process {}>", p.borrow().pid)),
        Value::Env => out.push_str("<env>"),
    }
}

fn write_pretty(v: &Value, out: &mut String, indent: usize, width: usize) {
    let flat = v.repr();
    if flat.chars().count() + indent <= width {
        out.push_str(&flat);
        return;
    }
    let pad = " ".repeat(indent + 2);
    let close = " ".repeat(indent);
    match v {
        // A long list of plain values (numbers, strings, ...) fills each line, like a paragraph,
        // instead of taking one line per item.
        Value::List(l) if !l.borrow().is_empty() && l.borrow().iter().all(|x| !matches!(x, Value::List(_) | Value::Record(_))) => {
            out.push_str("[\n");
            let mut line = pad.clone();
            for x in l.borrow().iter() {
                let item = format!("{},", x.repr());
                if line.len() > pad.len() && line.chars().count() + 1 + item.chars().count() > width {
                    out.push_str(line.trim_end());
                    out.push('\n');
                    line = pad.clone();
                }
                if line.len() > pad.len() {
                    line.push(' ');
                }
                line.push_str(&item);
            }
            out.push_str(line.trim_end());
            out.push('\n');
            out.push_str(&close);
            out.push(']');
        }
        Value::List(l) if !l.borrow().is_empty() => {
            out.push_str("[\n");
            for x in l.borrow().iter() {
                out.push_str(&pad);
                write_pretty(x, out, indent + 2, width);
                out.push_str(",\n");
            }
            out.push_str(&close);
            out.push(']');
        }
        Value::Record(r) if !r.borrow().is_empty() => {
            out.push_str("{\n");
            for (k, x) in r.borrow().iter() {
                out.push_str(&pad);
                write_key(k, out);
                out.push_str(": ");
                write_pretty(x, out, indent + 2, width);
                out.push_str(",\n");
            }
            out.push_str(&close);
            out.push('}');
        }
        _ => out.push_str(&flat),
    }
}
