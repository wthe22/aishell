//! Built-in functions: the registry, argument helpers, and the category modules.

use crate::error::{closest, BalmError, Ctl, Res, Span};
use crate::interp::Interp;
use crate::value::{ListRef, RecRef, Value};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::OnceLock;

pub mod core;
pub mod data;
pub mod fs;
pub mod lists;
pub mod net;
pub mod strings;
pub mod sys;

pub type BuiltinFn = fn(&mut Interp, &mut Args) -> Res<Value>;

pub struct Builtin {
    pub name: &'static str,
    /// Human-readable signature, e.g. `split(text, sep?) -> list`.
    pub sig: &'static str,
    /// First line is a summary; further lines are details and examples.
    pub doc: &'static str,
    pub cat: &'static str,
    pub f: BuiltinFn,
}

/// Categories in the order they appear in `balm help` and the generated reference.
pub const CATEGORIES: &[(&str, &str)] = &[
    ("output", "Output and input"),
    ("types", "Types and conversion"),
    ("strings", "Strings"),
    ("regex", "Regular expressions"),
    ("lists", "Lists"),
    ("records", "Records"),
    ("math", "Math"),
    ("files", "Files and directories"),
    ("paths", "Paths"),
    ("process", "Processes"),
    ("system", "System and environment"),
    ("time", "Time"),
    ("data", "Data formats and encoding"),
    ("net", "Network"),
    ("control", "Control and testing"),
];

static REGISTRY: OnceLock<Vec<Builtin>> = OnceLock::new();
static INDEX: OnceLock<HashMap<&'static str, usize>> = OnceLock::new();

pub fn all() -> &'static [Builtin] {
    REGISTRY.get_or_init(|| {
        let mut v = Vec::new();
        core::register(&mut v);
        strings::register(&mut v);
        lists::register(&mut v);
        fs::register(&mut v);
        sys::register(&mut v);
        data::register(&mut v);
        net::register(&mut v);
        v
    })
}

pub fn lookup(name: &str) -> Option<&'static Builtin> {
    let idx = INDEX.get_or_init(|| all().iter().enumerate().map(|(i, b)| (b.name, i)).collect());
    idx.get(name).map(|i| &all()[*i])
}

pub fn names() -> impl Iterator<Item = &'static str> {
    all().iter().map(|b| b.name)
}

/// Register a builtin: `reg!(v, "category", "name", "signature", "doc", |it, a| { ... })`.
#[macro_export]
macro_rules! reg {
    ($v:expr, $cat:expr, $name:expr, $sig:expr, $doc:expr, $f:expr) => {
        $v.push($crate::builtins::Builtin { name: $name, sig: $sig, doc: $doc, cat: $cat, f: $f });
    };
}

// Value holds Rc and so is not Sync; this static only ever holds the unit-like Null variant.
struct SyncNull(Value);
unsafe impl Sync for SyncNull {}
static SYNC_NULL: SyncNull = SyncNull(Value::Null);

/// Arguments of a builtin call, with typed accessors that produce helpful errors.
pub struct Args {
    pub name: &'static str,
    pub vals: Vec<Value>,
    pub span: Span,
}

impl Args {
    pub fn len(&self) -> usize {
        self.vals.len()
    }

    fn usage(&self) -> String {
        match lookup(self.name) {
            Some(b) => format!("usage: {}", b.sig),
            None => String::new(),
        }
    }

    /// Check the number of arguments.
    pub fn arity(&self, min: usize, max: usize) -> Res<()> {
        let n = self.vals.len();
        if n < min || n > max {
            let want = if min == max {
                format!("{}", min)
            } else if max == usize::MAX {
                format!("at least {}", min)
            } else {
                format!("{} to {}", min, max)
            };
            return Err(BalmError::new(crate::error::arity_message(&format!("{}()", self.name), &want, n))
                .hint(self.usage())
                .into());
        }
        Ok(())
    }

    pub fn get(&self, i: usize) -> &Value {
        self.vals.get(i).unwrap_or(&SYNC_NULL.0)
    }

    /// True when argument `i` was passed and is not null.
    pub fn has(&self, i: usize) -> bool {
        !self.get(i).is_null()
    }

    pub fn bad<T>(&self, i: usize, want: &str) -> Res<T> {
        let msg = if i >= self.vals.len() {
            format!("{}() is missing argument {} ({})", self.name, i + 1, want)
        } else {
            format!("{}(): argument {} must be {}, got {}", self.name, i + 1, want, self.get(i).type_name())
        };
        Err(BalmError::new(msg).kind("type").hint(self.usage()).into())
    }

    pub fn fail<T>(&self, msg: impl Into<String>) -> Res<T> {
        Err(BalmError::new(format!("{}(): {}", self.name, msg.into())).into())
    }

    pub fn str(&self, i: usize) -> Res<Rc<str>> {
        match self.get(i) {
            Value::Str(s) => Ok(s.clone()),
            _ => self.bad(i, "a str"),
        }
    }

    pub fn opt_str(&self, i: usize) -> Res<Option<Rc<str>>> {
        match self.get(i) {
            Value::Null => Ok(None),
            Value::Str(s) => Ok(Some(s.clone())),
            _ => self.bad(i, "a str"),
        }
    }

    pub fn int(&self, i: usize) -> Res<i64> {
        match self.get(i) {
            Value::Int(n) => Ok(*n),
            Value::Float(f) if f.fract() == 0.0 && f.abs() < 9e15 => Ok(*f as i64),
            _ => self.bad(i, "an int"),
        }
    }

    pub fn opt_int(&self, i: usize) -> Res<Option<i64>> {
        if self.has(i) {
            self.int(i).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn num(&self, i: usize) -> Res<f64> {
        match self.get(i) {
            Value::Int(n) => Ok(*n as f64),
            Value::Float(f) => Ok(*f),
            _ => self.bad(i, "a number"),
        }
    }

    pub fn opt_num(&self, i: usize) -> Res<Option<f64>> {
        if self.has(i) {
            self.num(i).map(Some)
        } else {
            Ok(None)
        }
    }

    pub fn bool(&self, i: usize) -> Res<bool> {
        match self.get(i) {
            Value::Bool(b) => Ok(*b),
            _ => self.bad(i, "a bool"),
        }
    }

    pub fn list(&self, i: usize) -> Res<ListRef> {
        match self.get(i) {
            Value::List(l) => Ok(l.clone()),
            _ => self.bad(i, "a list"),
        }
    }

    /// A snapshot of the list argument's items.
    pub fn items(&self, i: usize) -> Res<Vec<Value>> {
        Ok(self.list(i)?.borrow().clone())
    }

    pub fn record(&self, i: usize) -> Res<RecRef> {
        match self.get(i) {
            Value::Record(r) => Ok(r.clone()),
            _ => self.bad(i, "a record"),
        }
    }

    pub fn func(&self, i: usize) -> Res<Value> {
        match self.get(i) {
            v if v.is_callable() => Ok(v.clone()),
            _ => self.bad(i, "a function"),
        }
    }

    pub fn opt_func(&self, i: usize) -> Res<Option<Value>> {
        if self.has(i) {
            self.func(i).map(Some)
        } else {
            Ok(None)
        }
    }

    /// An options record at position `i` (may be omitted). Unknown keys are an error.
    pub fn opts(&self, i: usize, allowed: &[&str]) -> Res<Opts> {
        match self.get(i) {
            Value::Null => Ok(Opts { name: self.name, rec: None }),
            Value::Record(r) => {
                for k in r.borrow().keys() {
                    if !allowed.contains(&k.as_str()) {
                        let mut e = BalmError::new(format!("{}(): unknown option `{}`", self.name, k));
                        e = match closest(k, allowed.iter().copied()) {
                            Some(s) => e.hint(format!("did you mean `{}`? valid options: {}", s, allowed.join(", "))),
                            None => e.hint(format!("valid options: {}", allowed.join(", "))),
                        };
                        return Err(e.into());
                    }
                }
                Ok(Opts { name: self.name, rec: Some(r.clone()) })
            }
            _ => self.bad(i, "an options record"),
        }
    }
}

/// Typed access to an options record such as `{timeout: 5, cwd: "x"}`.
pub struct Opts {
    name: &'static str,
    rec: Option<RecRef>,
}

impl Opts {
    pub fn get(&self, key: &str) -> Option<Value> {
        let v = self.rec.as_ref()?.borrow().get(key).cloned()?;
        if v.is_null() {
            None
        } else {
            Some(v)
        }
    }

    fn bad<T>(&self, key: &str, want: &str, got: &Value) -> Res<T> {
        Err(BalmError::new(format!("{}(): option `{}` must be {}, got {}", self.name, key, want, got.type_name()))
            .kind("type")
            .into())
    }

    pub fn str(&self, key: &str) -> Res<Option<String>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s.to_string())),
            Some(v) => self.bad(key, "a str", &v),
        }
    }

    pub fn bool(&self, key: &str, default: bool) -> Res<bool> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(b),
            Some(v) => self.bad(key, "a bool", &v),
        }
    }

    pub fn num(&self, key: &str) -> Res<Option<f64>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Int(i)) => Ok(Some(i as f64)),
            Some(Value::Float(f)) => Ok(Some(f)),
            Some(v) => self.bad(key, "a number", &v),
        }
    }

    pub fn int(&self, key: &str) -> Res<Option<i64>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Int(i)) => Ok(Some(i)),
            Some(v) => self.bad(key, "an int", &v),
        }
    }

    pub fn record(&self, key: &str) -> Res<Option<RecRef>> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Record(r)) => Ok(Some(r)),
            Some(v) => self.bad(key, "a record", &v),
        }
    }
}

/// True if a callback also wants the second argument (the index, or a record key): a user function
/// whose second parameter is required. A second parameter with a default keeps its default, so
/// `fn pad(x, width = 8)` can be passed to map() without `width` silently becoming the index.
pub fn wants_two(f: &Value) -> bool {
    matches!(f, Value::Func(func) if func.def.params.get(1).map(|p| p.default.is_none()).unwrap_or(false))
}

/// Call a callback with one item (and its index, if the function requires two parameters).
pub fn call_item(it: &mut Interp, f: &Value, item: Value, index: usize, span: Span) -> Res<Value> {
    if wants_two(f) {
        it.call_value(f, vec![item, Value::Int(index as i64)], span)
    } else {
        it.call_value(f, vec![item], span)
    }
}

/// Expect a bool from a predicate callback.
pub fn truthy(name: &str, v: Value) -> Res<bool> {
    match v {
        Value::Bool(b) => Ok(b),
        other => Err(BalmError::new(format!("{}(): the function must return a bool, got {}", name, other.type_name()))
            .kind("type")
            .into()),
    }
}

pub fn type_err(msg: impl Into<String>) -> Ctl {
    BalmError::new(msg).kind("type").into()
}
