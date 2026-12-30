//! Tree-walking evaluator.

use crate::ast::*;
use crate::builtins::{self, Args};
use crate::error::{self, closest, err, err_hint, locate, BalmError, Ctl, Res, Span};
use crate::exec::{self, ErrDest, OutDest, Pipeline, Stage, StdinSrc};
use crate::lexer::RedirKind;
use crate::value::{Func, Value};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::cmp::Ordering;
use std::collections::HashMap;
use std::io::Write;
use std::rc::Rc;
use std::time::Instant;

/// A fast, simple hasher for variable names (FxHash). Variable lookup is the interpreter's
/// hottest path, and names in a script are not attacker-controlled, so SipHash is not needed.
#[derive(Default)]
pub struct NameHasher(u64);

impl NameHasher {
    #[inline]
    fn mix(&mut self, word: u64) {
        self.0 = (self.0.rotate_left(5) ^ word).wrapping_mul(0x517c_c1b7_2722_0a95);
    }
}

impl std::hash::Hasher for NameHasher {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for chunk in bytes.chunks(8) {
            let mut buf = [0u8; 8];
            buf[..chunk.len()].copy_from_slice(chunk);
            self.mix(u64::from_le_bytes(buf));
        }
    }
    fn write_u8(&mut self, i: u8) {
        self.mix(i as u64);
    }
}

type Vars = HashMap<String, Value, std::hash::BuildHasherDefault<NameHasher>>;

pub struct Scope {
    pub vars: Vars,
    pub parent: Option<ScopeRef>,
}

pub type ScopeRef = Rc<RefCell<Scope>>;

impl Scope {
    pub fn new(parent: Option<ScopeRef>) -> ScopeRef {
        Rc::new(RefCell::new(Scope { vars: Vars::default(), parent }))
    }

    // Both walk outward through the scopes without counting a reference for each step: this
    // is the most used code of the interpreter. (The chain is as long as blocks and functions
    // are nested in the source, not as calls are deep.)
    pub fn lookup(scope: &ScopeRef, name: &str) -> Option<Value> {
        let s = scope.borrow();
        match s.vars.get(name) {
            Some(v) => Some(v.clone()),
            None => s.parent.as_ref().and_then(|p| Scope::lookup(p, name)),
        }
    }

    pub fn assign(scope: &ScopeRef, name: &str, value: Value) -> bool {
        let mut s = scope.borrow_mut();
        if let Some(slot) = s.vars.get_mut(name) {
            // the old value is dropped after the scope is let go of
            let _old = std::mem::replace(slot, value);
            drop(s);
            return true;
        }
        match &s.parent {
            Some(p) => Scope::assign(p, name, value),
            None => false,
        }
    }

    pub fn define(scope: &ScopeRef, name: &str, value: Value) {
        let mut s = scope.borrow_mut();
        match s.vars.get_mut(name) {
            Some(slot) => *slot = value,
            None => {
                s.vars.insert(name.to_string(), value);
            }
        }
    }

    fn names(scope: &ScopeRef) -> Vec<String> {
        let mut out = Vec::new();
        let mut cur = Some(scope.clone());
        while let Some(s) = cur {
            out.extend(s.borrow().vars.keys().cloned());
            cur = s.borrow().parent.clone();
        }
        out
    }
}

/// Does a block put names into its own scope? Only `let` and `fn` do.
fn declares(stmts: &[Stmt]) -> bool {
    stmts.iter().any(|s| matches!(s.kind, StmtKind::Let(..) | StmtKind::Fn(_)))
}

/// The scope for the next iteration of a loop. Each iteration has its own, so that a function
/// made in the body keeps the values of its iteration. But when nothing kept the last one (the
/// usual case), it is emptied and used again, which saves making one per iteration: the loop
/// variables keep their place, and what the body declared is forgotten.
fn loop_scope(last: &mut Option<ScopeRef>, outer: &ScopeRef, vars: &[Pattern]) -> ScopeRef {
    if let Some(scope) = last {
        if Rc::strong_count(scope) == 1 {
            let mut s = scope.borrow_mut();
            let is_var = |name: &String| vars.iter().any(|p| matches!(p, Pattern::Name(n) if n == name));
            if s.vars.keys().any(|k| !is_var(k)) {
                s.vars.retain(|k, _| is_var(k));
            }
            drop(s);
            return scope.clone();
        }
    }
    let scope = Scope::new(Some(outer.clone()));
    *last = Some(scope.clone());
    scope
}

/// How deep calls may nest. The native program runs on a thread with a stack sized for this;
/// in a browser the stack belongs to the JavaScript engine and is much smaller.
const MAX_DEPTH: usize = if cfg!(target_family = "wasm") { 200 } else { 1000 };

pub struct Interp {
    pub globals: ScopeRef,
    pub regex_cache: HashMap<String, regex::Regex>,
    /// Active `timeout()` deadlines, innermost last.
    pub deadlines: Vec<(Instant, f64)>,
    pub depth: usize,
    pub script_path: Option<String>,
    pub defers: Vec<Vec<(Rc<Expr>, ScopeRef)>>,
    pub rng: u64,
    pub modules: HashMap<String, Value>,
}

impl Interp {
    pub fn new(args: Vec<String>) -> Interp {
        let globals = Scope::new(None);
        Scope::define(&globals, "args", Value::strs(args));
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as u64)
            .unwrap_or(0x9E3779B97F4A7C15)
            ^ ((crate::exec::process_id() as u64) << 32);
        Interp {
            globals,
            regex_cache: HashMap::new(),
            deadlines: vec![],
            depth: 0,
            script_path: None,
            defers: vec![vec![]],
            rng: seed | 1,
            modules: HashMap::new(),
        }
    }

    /// Run top-level statements in the global scope; returns the last statement's value.
    pub fn run(&mut self, stmts: &[Stmt]) -> Res<Value> {
        let globals = self.globals.clone();
        self.exec_stmts(stmts, &globals)
    }

    /// Run the top-level `defer`s (at script exit).
    pub fn finish(&mut self) -> Res<()> {
        let deferred = std::mem::take(&mut self.defers[0]);
        self.run_defers(deferred)
    }

    pub fn run_defers(&mut self, deferred: Vec<(Rc<Expr>, ScopeRef)>) -> Res<()> {
        let mut first: Option<Ctl> = None;
        for (e, scope) in deferred.into_iter().rev() {
            if let Err(c) = self.eval(&e, &scope) {
                if first.is_none() {
                    first = Some(c);
                }
            }
        }
        match first {
            Some(c) => Err(c),
            None => Ok(()),
        }
    }

    pub fn deadline(&self) -> Option<Instant> {
        self.deadlines.iter().map(|d| d.0).min()
    }

    /// Called at loop iterations and calls: stops for an expired `timeout()` or Ctrl-C in the REPL.
    pub fn check_deadline(&self) -> Res<()> {
        if crate::shell::take_interrupt() {
            return Err(BalmError::new("interrupted").kind("interrupt").into());
        }
        if self.deadlines.is_empty() {
            return Ok(());
        }
        let now = Instant::now();
        for (d, secs) in &self.deadlines {
            if now >= *d {
                return Err(self.timeout_error(*secs));
            }
        }
        Ok(())
    }

    pub fn timeout_error(&self, secs: f64) -> Ctl {
        BalmError::new(format!("timed out after {}s", crate::value::fmt_float(secs).trim_end_matches(".0")))
            .kind("timeout")
            .into()
    }

    // --------------------------------------------------------- statements

    pub fn exec_block(&mut self, stmts: &[Stmt], scope: &ScopeRef) -> Res<Value> {
        // Only `let` and `fn` put a name into the scope they are in. A block without them needs
        // no scope of its own, and most blocks inside a loop are such.
        if !declares(stmts) {
            return self.exec_stmts(stmts, scope);
        }
        let inner = Scope::new(Some(scope.clone()));
        self.exec_stmts(stmts, &inner)
    }

    pub fn exec_stmts(&mut self, stmts: &[Stmt], scope: &ScopeRef) -> Res<Value> {
        let mut last = Value::Null;
        for s in stmts {
            last = self.exec_stmt(s, scope)?;
        }
        Ok(last)
    }

    fn exec_stmt(&mut self, s: &Stmt, scope: &ScopeRef) -> Res<Value> {
        match &s.kind {
            StmtKind::Expr(e) => self.eval(e, scope),
            StmtKind::Let(pat, e) => {
                let v = self.eval(e, scope)?;
                self.bind(pat, v, scope).map_err(|c| at(c, s.span))?;
                Ok(Value::Null)
            }
            StmtKind::Assign { target, op, value } => {
                let mut v = self.eval(value, scope)?;
                if let Some(op) = op {
                    let cur = self.eval(target, scope).map_err(|c| match c {
                        // `counts[word] += 1` for a word that is not counted yet
                        Ctl::Err(e) if e.kind == "key" && matches!(target.kind, ExprKind::Index(..)) => Ctl::Err(Box::new((*e).hint(
                            "an assignment like `+=` reads the old value first, so the key must be there; \
                             under a key that may be new: record.inc(key, n) adds a number, record.push_to(key, item) appends to a list",
                        ))),
                        other => other,
                    })?;
                    v = binary(*op, &cur, &v).map_err(|e| Ctl::from(e.at(s.span)))?;
                }
                self.assign(target, v, scope).map_err(|c| at(c, target.span))?;
                Ok(Value::Null)
            }
            StmtKind::Fn(def) => {
                let f = Value::Func(Rc::new(Func { def: def.clone(), closure: scope.clone() }));
                Scope::define(scope, def.name.as_deref().unwrap_or(""), f);
                Ok(Value::Null)
            }
            StmtKind::While(cond, body) => {
                let declares = declares(body);
                let mut inner: Option<ScopeRef> = None;
                loop {
                    self.check_deadline().map_err(|c| at(c, s.span))?;
                    if !self.eval_bool(cond, scope, "`while` condition")? {
                        break;
                    }
                    let result = if declares {
                        let inner = loop_scope(&mut inner, scope, &[]);
                        self.exec_stmts(body, &inner)
                    } else {
                        self.exec_stmts(body, scope)
                    };
                    match result {
                        Ok(_) | Err(Ctl::Continue) => {}
                        Err(Ctl::Break) => break,
                        Err(e) => return Err(e),
                    }
                }
                Ok(Value::Null)
            }
            StmtKind::For { vars, iter, body } => {
                self.exec_for(vars, iter, body, scope, s.span)?;
                Ok(Value::Null)
            }
            StmtKind::Return(e) => {
                let v = match e {
                    Some(e) => self.eval(e, scope)?,
                    None => Value::Null,
                };
                Err(Ctl::Return(v))
            }
            StmtKind::Break => Err(Ctl::Break),
            StmtKind::Continue => Err(Ctl::Continue),
            StmtKind::Throw(e) => {
                let v = self.eval(e, scope)?;
                Err(Ctl::Err(Box::new(thrown(v).at(s.span))))
            }
            StmtKind::Defer(e) => {
                if let Some(frame) = self.defers.last_mut() {
                    frame.push((e.clone(), scope.clone()));
                }
                Ok(Value::Null)
            }
        }
    }

    fn exec_for(&mut self, vars: &[Pattern], iter: &Expr, body: &Block, scope: &ScopeRef, span: Span) -> Res<()> {
        // Fast path: `for i in a..b` without building a list.
        if let (ExprKind::Range { start: Some(a), end: Some(b), inclusive }, 1) = (&iter.kind, vars.len()) {
            let a = self.eval(a, scope)?;
            let b = self.eval(b, scope)?;
            let (Value::Int(a), Value::Int(b)) = (&a, &b) else {
                return Err(BalmError::new(format!("range bounds must be int, got {} and {}", a.type_name(), b.type_name()))
                    .kind("type")
                    .span(iter.span)
                    .into());
            };
            let end = if *inclusive { b.saturating_add(1) } else { *b };
            let mut i = *a;
            let mut inner = None;
            while i < end {
                if !self.iteration(vars, Value::Int(i), None, body, &mut inner, scope, span)? {
                    break;
                }
                i += 1;
            }
            return Ok(());
        }
        let it = self.eval(iter, scope)?;
        let two = vars.len() == 2;
        let mut inner = None;
        match &it {
            Value::List(l) => {
                let mut i = 0usize;
                loop {
                    let item = {
                        let l = l.borrow();
                        if i >= l.len() {
                            break;
                        }
                        l[i].clone()
                    };
                    let (first, second) = if two { (Value::Int(i as i64), Some(item)) } else { (item, None) };
                    if !self.iteration(vars, first, second, body, &mut inner, scope, span)? {
                        break;
                    }
                    i += 1;
                }
            }
            Value::Record(r) => {
                let entries: Vec<(String, Value)> = r.borrow().iter().map(|(k, v)| (k.clone(), v.clone())).collect();
                for (k, v) in entries {
                    let second = if two { Some(v) } else { None };
                    if !self.iteration(vars, Value::str(k), second, body, &mut inner, scope, span)? {
                        break;
                    }
                }
            }
            Value::Str(s) => {
                for (i, c) in s.chars().enumerate() {
                    let ch = Value::str(c.to_string());
                    let (first, second) = if two { (Value::Int(i as i64), Some(ch)) } else { (ch, None) };
                    if !self.iteration(vars, first, second, body, &mut inner, scope, span)? {
                        break;
                    }
                }
            }
            Value::Env => {
                let mut entries: Vec<(String, String)> = std::env::vars().collect();
                entries.sort();
                for (k, v) in entries {
                    let second = if two { Some(Value::str(v)) } else { None };
                    if !self.iteration(vars, Value::str(k), second, body, &mut inner, scope, span)? {
                        break;
                    }
                }
            }
            other => {
                return Err(BalmError::new(format!("cannot iterate over {}", other.type_name()))
                    .kind("type")
                    .span(iter.span)
                    .hint("`for` loops over lists, records, strings and ranges like 0..10")
                    .into())
            }
        }
        Ok(())
    }

    /// Run one loop iteration. Returns false when the loop should stop.
    #[allow(clippy::too_many_arguments)]
    fn iteration(
        &mut self,
        vars: &[Pattern],
        first: Value,
        second: Option<Value>,
        body: &Block,
        inner: &mut Option<ScopeRef>,
        scope: &ScopeRef,
        span: Span,
    ) -> Res<bool> {
        self.check_deadline().map_err(|c| at(c, span))?;
        let inner = loop_scope(inner, scope, vars);
        // `for a, b in list`: the name that holds the index
        let index = match (&first, &second, vars.first()) {
            (Value::Int(_), Some(_), Some(Pattern::Name(name))) => Some(name.as_str()),
            _ => None,
        };
        for (p, v) in vars.iter().zip(std::iter::once(first).chain(second)) {
            self.bind(p, v, &inner).map_err(|c| at(c, span))?;
        }
        match self.exec_stmts(body, &inner) {
            Ok(_) | Err(Ctl::Continue) => Ok(true),
            Err(Ctl::Break) => Ok(false),
            Err(Ctl::Err(e)) => Err(Ctl::Err(match index {
                Some(name) => index_hint(e, name, span),
                None => e,
            })),
            Err(e) => Err(e),
        }
    }

    fn bind(&mut self, pat: &Pattern, v: Value, scope: &ScopeRef) -> Res<()> {
        match pat {
            Pattern::Name(n) => {
                Scope::define(scope, n, v);
            }
            Pattern::Ignore => {}
            Pattern::List(items, rest) => {
                let Value::List(l) = &v else {
                    return err_kind_type(format!("cannot destructure {} as a list", v.type_name()));
                };
                let l = l.borrow().clone();
                if l.len() < items.len() || (rest.is_none() && l.len() > items.len()) {
                    return err_hint(
                        format!("the pattern has {} name(s) but the list has {} item(s)", items.len(), l.len()),
                        "collect extra items with a rest pattern: let [first, ...others] = list",
                    );
                }
                for (p, x) in items.iter().zip(l.iter()) {
                    self.bind(p, x.clone(), scope)?;
                }
                if let Some(r) = rest {
                    Scope::define(scope, r, Value::list(l[items.len()..].to_vec()));
                }
            }
            Pattern::Record(fields) => {
                let Value::Record(r) = &v else {
                    return err_kind_type(format!("cannot destructure {} as a record", v.type_name()));
                };
                for (k, p, default) in fields {
                    let x = r.borrow().get(k).cloned();
                    match (x, default) {
                        (Some(x), _) => self.bind(p, x, scope)?,
                        (None, Some(d)) => {
                            let x = self.eval(d, scope)?;
                            self.bind(p, x, scope)?
                        }
                        (None, None) => {
                            return err_hint(
                                format!("the record has no field `{}`", k),
                                format!("give it a default in the pattern: {{{} = some_value}}", k),
                            )
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn assign(&mut self, target: &Expr, value: Value, scope: &ScopeRef) -> Res<()> {
        match &target.kind {
            ExprKind::Ident(name) => {
                if !Scope::assign(scope, name, value) {
                    return err_hint(
                        format!("cannot assign to undefined variable `{}`", name),
                        format!("declare it first: let {} = ...", name),
                    );
                }
            }
            ExprKind::Index(obj, idx) => {
                let o = self.eval(obj, scope)?;
                let i = self.eval(idx, scope)?;
                match (&o, &i) {
                    (Value::List(l), Value::Int(n)) => {
                        let mut l = l.borrow_mut();
                        let len = l.len() as i64;
                        let k = if *n < 0 { n + len } else { *n };
                        if k < 0 || k >= len {
                            return err_hint(
                                format!("index {} is out of range for a list of length {}", n, len),
                                "add to the end of a list with push(list, value)",
                            );
                        }
                        l[k as usize] = value;
                    }
                    (Value::Record(r), Value::Str(k)) => {
                        r.borrow_mut().insert(k.to_string(), value);
                    }
                    (Value::Env, Value::Str(k)) => set_env(k, &value)?,
                    _ => {
                        return err_kind_type(format!(
                            "cannot assign into {} with an index of type {}",
                            o.type_name(),
                            i.type_name()
                        ))
                    }
                }
            }
            ExprKind::Member { obj, name, .. } => {
                let o = self.eval(obj, scope)?;
                match &o {
                    Value::Record(r) => {
                        r.borrow_mut().insert(name.clone(), value);
                    }
                    Value::Env => set_env(name, &value)?,
                    other => return err_kind_type(format!("cannot set field `{}` on {}", name, other.type_name())),
                }
            }
            _ => return err("cannot assign to this expression"),
        }
        Ok(())
    }

    // -------------------------------------------------------- expressions

    pub fn eval(&mut self, e: &Expr, scope: &ScopeRef) -> Res<Value> {
        match self.eval_inner(e, scope) {
            Err(Ctl::Err(mut b)) => {
                if b.span.is_none() {
                    b.span = Some(e.span);
                }
                Err(Ctl::Err(b))
            }
            other => other,
        }
    }

    fn eval_bool(&mut self, e: &Expr, scope: &ScopeRef, what: &str) -> Res<bool> {
        match self.eval(e, scope)? {
            Value::Bool(b) => Ok(b),
            other => Err(BalmError::new(format!("{} must be a bool, got {}", what, other.type_name()))
                .kind("type")
                .span(e.span)
                .hint(truthiness_hint(&other))
                .into()),
        }
    }

    pub fn eval_str(&mut self, segs: &[StrSeg], scope: &ScopeRef) -> Res<String> {
        let mut out = String::new();
        for seg in segs {
            match seg {
                StrSeg::Lit(s) => out.push_str(s),
                StrSeg::Expr(e, spec) => {
                    let v = self.eval(e, scope)?;
                    match spec {
                        Some(spec) => {
                            let s = crate::fmt::format_value(&v, spec).map_err(|m| {
                                Ctl::from(BalmError::new(m).kind("format").span(e.span).hint(
                                    "in a string, `{value:spec}` formats a value; if this `{` was meant literally \
                                     (JSON, code), write `\\{` or use a raw string '...'",
                                ))
                            })?;
                            out.push_str(&s);
                        }
                        None => out.push_str(&v.display()),
                    }
                }
            }
        }
        Ok(out)
    }

    fn eval_elems(&mut self, elems: &[Elem], scope: &ScopeRef) -> Res<Vec<Value>> {
        let mut out = Vec::with_capacity(elems.len());
        for el in elems {
            let v = self.eval(&el.expr, scope)?;
            if el.spread {
                match &v {
                    Value::List(l) => out.extend(l.borrow().iter().cloned()),
                    other => {
                        return Err(BalmError::new(format!("`...` can only spread a list here, got {}", other.type_name()))
                            .kind("type")
                            .span(el.expr.span)
                            .into())
                    }
                }
            } else {
                out.push(v);
            }
        }
        Ok(out)
    }

    fn eval_inner(&mut self, e: &Expr, scope: &ScopeRef) -> Res<Value> {
        match &e.kind {
            ExprKind::Null => Ok(Value::Null),
            ExprKind::Bool(b) => Ok(Value::Bool(*b)),
            ExprKind::Int(i) => Ok(Value::Int(*i)),
            ExprKind::Float(f) => Ok(Value::Float(*f)),
            ExprKind::Str(segs) => {
                if let [StrSeg::Lit(s)] = segs.as_slice() {
                    return Ok(Value::str(s));
                }
                Ok(Value::str(self.eval_str(segs, scope)?))
            }
            ExprKind::Ident(name) => self.lookup(name, scope),
            ExprKind::List(elems) => Ok(Value::list(self.eval_elems(elems, scope)?)),
            ExprKind::Record(entries) => {
                let mut m = IndexMap::new();
                for entry in entries {
                    match entry {
                        RecEntry::Pair(k, v) => {
                            let v = self.eval(v, scope)?;
                            m.insert(k.clone(), v);
                        }
                        RecEntry::Computed(k, v) => {
                            let k = match self.eval(k, scope)? {
                                Value::Str(s) => s.to_string(),
                                Value::Int(i) => i.to_string(),
                                other => {
                                    return Err(BalmError::new(format!("record keys must be str, got {}", other.type_name()))
                                        .kind("type")
                                        .span(k.span)
                                        .into())
                                }
                            };
                            let v = self.eval(v, scope)?;
                            m.insert(k, v);
                        }
                        RecEntry::Spread(x) => match self.eval(x, scope)? {
                            Value::Record(r) => {
                                for (k, v) in r.borrow().iter() {
                                    m.insert(k.clone(), v.clone());
                                }
                            }
                            Value::Env => {
                                let mut vars: Vec<(String, String)> = std::env::vars().collect();
                                vars.sort();
                                for (k, v) in vars {
                                    m.insert(k, Value::str(v));
                                }
                            }
                            other => {
                                return Err(BalmError::new(format!(
                                    "`...` can only spread a record here, got {}",
                                    other.type_name()
                                ))
                                .kind("type")
                                .span(x.span)
                                .into())
                            }
                        },
                    }
                }
                Ok(Value::record(m))
            }
            ExprKind::Unary(op, x) => {
                let v = self.eval(x, scope)?;
                match (op, &v) {
                    (UnOp::Neg, Value::Int(i)) => i.checked_neg().map(Value::Int).ok_or_else(|| overflow().into()),
                    (UnOp::Neg, Value::Float(f)) => Ok(Value::Float(-f)),
                    (UnOp::Not, Value::Bool(b)) => Ok(Value::Bool(!b)),
                    (UnOp::Neg, other) => err_kind_type(format!("cannot negate {}", other.type_name())),
                    (UnOp::Not, other) => Err(BalmError::new(format!("`!` needs a bool, got {}", other.type_name()))
                        .kind("type")
                        .hint(truthiness_hint(other))
                        .into()),
                }
            }
            ExprKind::Binary(op, l, r) => {
                let lv = self.eval(l, scope)?;
                // `x in a..b` tests the bounds (as a `match` range does) instead of building the list:
                // it is fast for huge ranges and true for floats inside the interval.
                if let (BinOp::In, ExprKind::Range { start: Some(a), end: Some(b), inclusive }) = (op, &r.kind) {
                    let a = self.eval(a, scope)?;
                    let b = self.eval(b, scope)?;
                    let hit = match (lv.compare(&a), lv.compare(&b)) {
                        (Ok(lo), Ok(hi)) => lo != Ordering::Less && (hi == Ordering::Less || (*inclusive && hi == Ordering::Equal)),
                        _ => false,
                    };
                    return Ok(Value::Bool(hit));
                }
                let rv = self.eval(r, scope)?;
                Ok(binary(*op, &lv, &rv)?)
            }
            ExprKind::And(l, r) => {
                if !self.eval_bool(l, scope, "the left side of `&&`")? {
                    return Ok(Value::Bool(false));
                }
                Ok(Value::Bool(self.eval_bool(r, scope, "the right side of `&&`")?))
            }
            ExprKind::Or(l, r) => {
                if self.eval_bool(l, scope, "the left side of `||`")? {
                    return Ok(Value::Bool(true));
                }
                Ok(Value::Bool(self.eval_bool(r, scope, "the right side of `||`")?))
            }
            ExprKind::Coalesce(l, r) => {
                let v = self.eval(l, scope)?;
                if v.is_null() {
                    self.eval(r, scope)
                } else {
                    Ok(v)
                }
            }
            ExprKind::Range { start, end, inclusive } => {
                let (Some(a), Some(b)) = (start, end) else {
                    return err_hint("open-ended ranges are only allowed when slicing", "for example: items[2..] or text[..5]");
                };
                let a = self.eval(a, scope)?;
                let b = self.eval(b, scope)?;
                match (&a, &b) {
                    (Value::Int(a), Value::Int(b)) => {
                        let end = if *inclusive { b.saturating_add(1) } else { *b };
                        if end.saturating_sub(*a) > 50_000_000 {
                            return err("range is too large to build as a list (over 50 million items)");
                        }
                        Ok(Value::list((*a..end).map(Value::Int).collect()))
                    }
                    _ => err_kind_type(format!("range bounds must be int, got {} and {}", a.type_name(), b.type_name())),
                }
            }
            ExprKind::Index(obj, idx) => {
                let o = self.eval(obj, scope)?;
                if let ExprKind::Range { start, end, inclusive } = &idx.kind {
                    let a = match start {
                        Some(x) => Some(self.eval(x, scope)?),
                        None => None,
                    };
                    let b = match end {
                        Some(x) => Some(self.eval(x, scope)?),
                        None => None,
                    };
                    return Ok(slice_value(&o, a.as_ref(), b.as_ref(), *inclusive)?);
                }
                let i = self.eval(idx, scope)?;
                Ok(index_value(&o, &i)?)
            }
            ExprKind::SafeIndex(obj, idx) => {
                let o = self.eval(obj, scope)?;
                if matches!(o, Value::Null) {
                    return Ok(Value::Null);
                }
                let i = self.eval(idx, scope)?;
                match index_value(&o, &i) {
                    Ok(v) => Ok(v),
                    Err(e) if e.kind == "index" || e.kind == "key" => Ok(Value::Null),
                    Err(e) => Err(e.into()),
                }
            }
            ExprKind::Member { obj, name, safe } => {
                let o = self.eval(obj, scope)?;
                self.member(&o, name, *safe)
            }
            ExprKind::Call { callee, args } => {
                let f = match &callee.kind {
                    ExprKind::Ident(name) => match Scope::lookup(scope, name) {
                        Some(v) if v.is_callable() => v,
                        Some(v) => match builtins::lookup(name) {
                            Some(b) => Value::Builtin(b),
                            None => {
                                return Err(BalmError::new(format!("`{}` is a {}, not a function", name, v.type_name()))
                                    .kind("type")
                                    .span(callee.span)
                                    .into())
                            }
                        },
                        None => match builtins::lookup(name) {
                            Some(b) => Value::Builtin(b),
                            None => return Err(self.undefined(name, scope, true).span(callee.span).into()),
                        },
                    },
                    _ => self.eval(callee, scope)?,
                };
                let argv = self.eval_elems(args, scope)?;
                if let ExprKind::Ident(name) = &callee.kind {
                    if let Some(error) = hides_builtin(name, &f, argv.len()) {
                        return Err(error.span(e.span).into());
                    }
                }
                self.call_value(&f, argv, e.span)
            }
            ExprKind::MethodCall { obj, name, args, safe } => {
                let recv = self.eval(obj, scope)?;
                if *safe && recv.is_null() {
                    return Ok(Value::Null);
                }
                // 1. a callable stored in a record field
                if let Value::Record(r) = &recv {
                    let field = r.borrow().get(name).cloned();
                    if let Some(f) = field {
                        if f.is_callable() {
                            let argv = self.eval_elems(args, scope)?;
                            return self.call_value(&f, argv, e.span);
                        }
                    }
                }
                // 2. a function in scope, 3. a builtin: both receive the value as first argument
                let f = match Scope::lookup(scope, name) {
                    Some(v) if v.is_callable() => Some(v),
                    _ => builtins::lookup(name).map(Value::Builtin),
                };
                let Some(f) = f else {
                    let mut er = BalmError::new(format!("no function `{}` to call on {}", name, recv.type_name())).kind("name");
                    if let Some(s) = closest(name, builtins::names()) {
                        er = er.hint(format!("did you mean `.{}()`?", s));
                    } else {
                        er = er.hint("`value.name(args)` calls the function `name(value, args)`; see `balm help` for the built-in functions");
                    }
                    return Err(er.span(e.span).into());
                };
                let mut argv = Vec::with_capacity(args.len() + 1);
                argv.push(recv);
                argv.extend(self.eval_elems(args, scope)?);
                if let Some(error) = hides_builtin(name, &f, argv.len()) {
                    return Err(error.span(e.span).into());
                }
                self.call_value(&f, argv, e.span)
            }
            ExprKind::Lambda(def) => Ok(Value::Func(Rc::new(Func { def: def.clone(), closure: scope.clone() }))),
            ExprKind::If { cond, then, els } => {
                if self.eval_bool(cond, scope, "`if` condition")? {
                    self.exec_block(then, scope)
                } else if let Some(els) = els {
                    self.eval(els, scope)
                } else {
                    Ok(Value::Null)
                }
            }
            ExprKind::Match { subject, arms } => {
                let v = self.eval(subject, scope)?;
                for arm in arms {
                    let inner = Scope::new(Some(scope.clone()));
                    let mut hit = false;
                    for pat in &arm.pats {
                        match pat {
                            MatchPat::Wildcard => hit = true,
                            MatchPat::Bind(n) => {
                                Scope::define(&inner, n, v.clone());
                                hit = true;
                            }
                            MatchPat::Value(pe) => {
                                if let ExprKind::Range { start: Some(a), end: Some(b), inclusive } = &pe.kind {
                                    let a = self.eval(a, &inner)?;
                                    let b = self.eval(b, &inner)?;
                                    if let (Ok(lo), Ok(hi)) = (v.compare(&a), v.compare(&b)) {
                                        hit = lo != Ordering::Less
                                            && (hi == Ordering::Less || (*inclusive && hi == Ordering::Equal));
                                    }
                                } else {
                                    let pv = self.eval(pe, &inner)?;
                                    hit = v.equals(&pv);
                                }
                            }
                        }
                        if hit {
                            break;
                        }
                    }
                    if !hit {
                        continue;
                    }
                    if let Some(g) = &arm.guard {
                        if !self.eval_bool(g, &inner, "match guard")? {
                            continue;
                        }
                    }
                    return self.eval(&arm.body, &inner);
                }
                err_hint(
                    format!("no `match` arm matched the value {}", short_repr(&v)),
                    "add a catch-all arm: _ => ...",
                )
            }
            ExprKind::Try { body, catch, finally } => {
                let mut result = self.exec_block(body, scope);
                if let Some((name, cblock)) = catch {
                    if matches!(result, Err(Ctl::Err(_))) {
                        let Err(Ctl::Err(error)) = result else { unreachable!() };
                        let inner = Scope::new(Some(scope.clone()));
                        if let Some(n) = name {
                            Scope::define(&inner, n, error_to_value(&error));
                        }
                        result = self.exec_stmts(cblock, &inner);
                    }
                }
                if let Some(f) = finally {
                    self.exec_block(f, scope)?;
                } else if catch.is_none() && matches!(result, Err(Ctl::Err(_))) {
                    // bare `try { ... }`: a failure becomes null
                    result = Ok(Value::Null);
                }
                result
            }
            ExprKind::Block(b) => self.exec_block(b, scope),
            ExprKind::Cmd(c) => self.run_cmd(c, scope),
            ExprKind::Throw(inner) => {
                let v = self.eval(inner, scope)?;
                Err(Ctl::Err(Box::new(thrown(v).at(e.span))))
            }
            ExprKind::Return(value) => {
                let v = match value {
                    Some(inner) => self.eval(inner, scope)?,
                    None => Value::Null,
                };
                Err(Ctl::Return(v))
            }
            ExprKind::Break => Err(Ctl::Break),
            ExprKind::Continue => Err(Ctl::Continue),
        }
    }

    fn lookup(&mut self, name: &str, scope: &ScopeRef) -> Res<Value> {
        if let Some(v) = Scope::lookup(scope, name) {
            return Ok(v);
        }
        if name == "env" {
            return Ok(Value::Env);
        }
        if let Some(b) = builtins::lookup(name) {
            return Ok(Value::Builtin(b));
        }
        Err(self.undefined(name, scope, false).into())
    }

    fn undefined(&self, name: &str, scope: &ScopeRef, call: bool) -> BalmError {
        let what = if call { "function" } else { "variable" };
        let mut e = BalmError::new(format!("undefined {} `{}`", what, name)).kind("name");
        let names = Scope::names(scope);
        let mut candidates: Vec<&str> = names.iter().map(|s| s.as_str()).collect();
        for b in builtins::names() {
            candidates.push(b);
        }
        let foreign = match name {
            "None" | "nil" | "Nil" | "NULL" | "Null" | "undefined" | "nullptr" => Some("\"no value\" is written `null` in Balm"),
            "True" | "False" | "TRUE" | "FALSE" | "yes" | "no" => Some("the booleans are written `true` and `false`"),
            "println" | "puts" | "printf" | "console" | "echo" if call || name == "console" => Some("to print, call print(a, b, ...)"),
            _ => None,
        };
        if let Some(hint) = foreign {
            e = e.hint(hint);
        } else if let Some(s) = closest(name, candidates.into_iter()) {
            e = e.hint(format!("did you mean `{}`?", s));
        } else if !call && exec::which(name).is_some() {
            e = e.hint(format!("to run the program `{name}`, start the line with a dollar sign: `$ {name} ...`"));
        } else if !call {
            e = e.hint(format!("define it first: let {} = ...", name));
        }
        e
    }

    fn member(&mut self, o: &Value, name: &str, safe: bool) -> Res<Value> {
        match o {
            Value::Record(r) => {
                let r = r.borrow();
                match r.get(name) {
                    Some(v) => Ok(v.clone()),
                    None if safe => Ok(Value::Null),
                    None => {
                        let mut e = BalmError::new(format!("the record has no field `{}`", name)).kind("key");
                        let keys: Vec<&str> = r.keys().map(|k| k.as_str()).collect();
                        if let Some(s) = closest(name, keys.iter().copied()) {
                            e = e.hint(format!("did you mean `{}`? (use `?.{}` to get null for a missing field)", s, name));
                        } else if builtins::lookup(name).is_some() {
                            e = e.hint(format!("to call the function, add parentheses: .{}()", name));
                        } else if keys.is_empty() {
                            e = e.hint("the record is empty");
                        } else {
                            let shown: Vec<&str> = keys.iter().take(12).copied().collect();
                            let more = if keys.len() > shown.len() { ", ..." } else { "" };
                            e = e.hint(format!(
                                "available fields: {}{}\nuse `?.{}` to get null for a missing field",
                                shown.join(", "),
                                more,
                                name
                            ));
                        }
                        Err(e.into())
                    }
                }
            }
            Value::Env => Ok(std::env::var(name).map(Value::str).unwrap_or(Value::Null)),
            Value::Null if safe => Ok(Value::Null),
            Value::Null => err_hint(
                format!("cannot read field `{}` of null", name),
                format!("use `?.{}` to get null instead of an error", name),
            ),
            other => {
                let mut e = BalmError::new(format!("{} has no field `{}`", other.type_name(), name)).kind("type");
                if builtins::lookup(name).is_some() {
                    e = e.hint(format!("to call the function, add parentheses: .{}()", name));
                }
                Err(e.into())
            }
        }
    }

    // -------------------------------------------------------------- calls

    pub fn call_value(&mut self, f: &Value, args: Vec<Value>, span: Span) -> Res<Value> {
        match f {
            Value::Builtin(b) => {
                let mut a = Args { name: b.name, vals: args, span };
                (b.f)(self, &mut a)
            }
            Value::Func(func) => self.call_func(func, args, span),
            other => err_kind_type(format!("cannot call a value of type {}", other.type_name())),
        }
    }

    fn call_func(&mut self, func: &Rc<Func>, args: Vec<Value>, span: Span) -> Res<Value> {
        let def = &func.def;
        if let Some(message) = wrong_arity(def, args.len()) {
            return err(message);
        }
        if self.depth >= MAX_DEPTH {
            return err_hint(
                format!("maximum call depth ({}) exceeded", MAX_DEPTH),
                "this usually means a function calls itself forever",
            );
        }
        self.check_deadline()?;
        let scope = Scope::new(Some(func.closure.clone()));
        let mut it = args.into_iter();
        for p in &def.params {
            let v = match it.next() {
                Some(v) => v,
                None => match &p.default {
                    Some(d) => self.eval(d, &scope)?,
                    None => Value::Null,
                },
            };
            match &p.pattern {
                None => Scope::define(&scope, &p.name, v),
                Some(pat) => self.bind(pat, v, &scope).map_err(|c| match c {
                    Ctl::Err(e) => {
                        let msg = format!("{}: argument for parameter {}: {}", def.signature(), p.name, e.msg);
                        Ctl::Err(Box::new(BalmError { msg, ..*e }))
                    }
                    other => other,
                })?,
            }
        }
        if let Some(rest) = &def.rest {
            Scope::define(&scope, rest, Value::list(it.collect()));
        }
        self.depth += 1;
        self.defers.push(vec![]);
        let result = match &def.body.kind {
            ExprKind::Block(stmts) => self.exec_stmts(stmts, &scope),
            _ => self.eval(&def.body, &scope),
        };
        let deferred = self.defers.pop().unwrap_or_default();
        let dres = self.run_defers(deferred);
        self.depth -= 1;
        let result = match result {
            Ok(v) | Err(Ctl::Return(v)) => Ok(v),
            Err(Ctl::Break) | Err(Ctl::Continue) => err("`break` and `continue` can only be used inside a loop"),
            Err(Ctl::Err(mut e)) => {
                if e.trace.len() < 8 {
                    let name = def.name.as_deref().unwrap_or("<lambda>");
                    let at = locate(span).map(|(f, l, _, _)| format!(" (called at {}:{})", f, l)).unwrap_or_default();
                    e.trace.push(format!("in {}{}", name, at));
                }
                Err(Ctl::Err(e))
            }
            Err(other) => Err(other),
        };
        match (result, dres) {
            (Err(e), _) => Err(e),
            (Ok(_), Err(e)) => Err(e),
            (Ok(v), Ok(())) => Ok(v),
        }
    }

    // ----------------------------------------------------------- commands

    fn arg_string(&self, v: &Value) -> Res<String> {
        match v {
            Value::Str(s) => Ok(s.to_string()),
            Value::Int(_) | Value::Float(_) | Value::Bool(_) => Ok(v.display()),
            Value::Null => Err(BalmError::new("null cannot be used as a command argument")
                .kind("type")
                .hint("provide a fallback with `??`, e.g. {name ?? \"default\"}, or skip the argument with an empty list: {[]}")
                .into()),
            other => Err(BalmError::new(format!("a {} cannot be used as a command argument", other.type_name()))
                .kind("type")
                .hint("arguments must be strings or numbers; a list splices into several arguments when `{list}` is the whole word")
                .into()),
        }
    }

    /// Expand one command word into zero or more arguments. No word splitting, ever:
    /// a string is exactly one argument; only a list (as the whole word) or a glob produces several.
    fn expand_word(&mut self, w: &CmdWord, scope: &ScopeRef, out: &mut Vec<String>) -> Res<()> {
        if let [WordSeg::Expr(e)] = w.segs.as_slice() {
            let v = self.eval(e, scope)?;
            match &v {
                Value::List(l) => {
                    for item in l.borrow().iter() {
                        out.push(self.arg_string(item).map_err(|c| at(c, w.span))?);
                    }
                }
                _ => out.push(self.arg_string(&v).map_err(|c| at(c, w.span))?),
            }
            return Ok(());
        }
        let mut parts: Vec<(String, bool)> = Vec::with_capacity(w.segs.len());
        let mut has_glob = false;
        for (k, seg) in w.segs.iter().enumerate() {
            match seg {
                WordSeg::Bare(s) => {
                    let mut text = s.as_str();
                    if k == 0 && (text == "~" || text.starts_with("~/") || text.starts_with("~\\")) {
                        parts.push((builtins::fs::home_dir(), false));
                        text = &text[1..];
                    }
                    if text.contains('*') {
                        has_glob = true;
                    }
                    parts.push((text.to_string(), true));
                }
                WordSeg::Lit(s) => parts.push((s.clone(), false)),
                WordSeg::Expr(e) => {
                    let v = self.eval(e, scope)?;
                    if matches!(v, Value::List(_)) {
                        return Err(BalmError::new("a list cannot be interpolated inside a larger word")
                            .kind("type")
                            .span(e.span)
                            .hint("a list splices into separate arguments only when `{list}` is the whole word;\njoin it explicitly otherwise: {list.join(\",\")}")
                            .into());
                    }
                    parts.push((self.arg_string(&v).map_err(|c| at(c, e.span))?, false));
                }
                WordSeg::Str(segs) => parts.push((self.eval_str(segs, scope)?, false)),
            }
        }
        if has_glob {
            let pat = crate::glob::from_parts(&parts, false);
            let found = crate::glob::expand(&pat);
            if found.is_empty() {
                let text: String = parts.iter().map(|p| p.0.as_str()).collect();
                return Err(BalmError::new(format!("no files match `{}`", text))
                    .kind("glob")
                    .span(w.span)
                    .hint(format!("to pass the text literally, quote it: '{}'", text))
                    .into());
            }
            out.extend(found);
        } else {
            out.push(parts.into_iter().map(|p| p.0).collect());
        }
        Ok(())
    }

    /// Expand a word that must produce exactly one string (redirect targets, env values).
    /// Returns None when the word is an interpolated null (meaning "discard"/"unset").
    fn single_word(&mut self, w: &CmdWord, scope: &ScopeRef) -> Res<Option<String>> {
        if let [WordSeg::Expr(e)] = w.segs.as_slice() {
            let v = self.eval(e, scope)?;
            if v.is_null() {
                return Ok(None);
            }
            return Ok(Some(self.arg_string(&v).map_err(|c| at(c, w.span))?));
        }
        let mut out = Vec::new();
        self.expand_word(w, scope, &mut out)?;
        if out.len() != 1 {
            return Err(BalmError::new(format!("expected exactly one path here, but the pattern matched {}", out.len()))
                .span(w.span)
                .into());
        }
        Ok(out.pop())
    }

    fn run_cmd(&mut self, c: &Cmd, scope: &ScopeRef) -> Res<Value> {
        let n = c.stages.len();
        let mut stages = Vec::with_capacity(n);
        let mut stdin = StdinSrc::Inherit;
        let mut stdout = if c.capture { OutDest::Capture } else { OutDest::Inherit };
        for (i, st) in c.stages.iter().enumerate() {
            let mut argv = Vec::new();
            for w in &st.words {
                self.expand_word(w, scope, &mut argv)?;
            }
            if argv.is_empty() || argv[0].is_empty() {
                return Err(BalmError::new("the command name is empty after expansion").span(st.words[0].span).into());
            }
            let mut env = Vec::new();
            for (name, w) in &st.env {
                env.push((name.clone(), self.single_word(w, scope)?));
            }
            let mut stderr = ErrDest::Default;
            for r in &st.redirs {
                let target = match &r.target {
                    // a here-string takes any value (a list becomes lines), so it is expanded below
                    Some(w) if !matches!(r.kind, RedirKind::HereStr) => self.single_word(w, scope)?,
                    _ => None,
                };
                let is_null = target.as_deref().map(exec::is_null_path).unwrap_or(true);
                let misplaced = |what: &str, place: &str| -> Ctl {
                    BalmError::new(format!("{} redirection is only allowed on the {} command of a pipeline", what, place))
                        .span(r.span)
                        .into()
                };
                match r.kind {
                    RedirKind::In => {
                        if i != 0 {
                            return Err(misplaced("input", "first"));
                        }
                        stdin = if is_null { StdinSrc::Null } else { StdinSrc::File(target.unwrap()) };
                    }
                    RedirKind::HereStr => {
                        if i != 0 {
                            return Err(misplaced("input", "first"));
                        }
                        let w = r.target.as_ref().unwrap();
                        let mut text = match w.segs.as_slice() {
                            [WordSeg::Expr(e)] => match self.eval(e, scope)? {
                                Value::List(l) => {
                                    l.borrow().iter().map(|x| x.display()).collect::<Vec<_>>().join("\n")
                                }
                                Value::Null => String::new(),
                                other => other.display(),
                            },
                            _ => self.single_word(w, scope)?.unwrap_or_default(),
                        };
                        if !text.is_empty() && !text.ends_with('\n') {
                            text.push('\n');
                        }
                        stdin = StdinSrc::Text(text.into_bytes());
                    }
                    RedirKind::Out | RedirKind::Append | RedirKind::All | RedirKind::AllAppend => {
                        if i != n - 1 {
                            return Err(misplaced("output", "last"));
                        }
                        let append = matches!(r.kind, RedirKind::Append | RedirKind::AllAppend);
                        stdout = if is_null { OutDest::Null } else { OutDest::File(target.unwrap(), append) };
                        if matches!(r.kind, RedirKind::All | RedirKind::AllAppend) {
                            stderr = ErrDest::ToStdout;
                        }
                    }
                    RedirKind::Err | RedirKind::ErrAppend => {
                        stderr = if is_null {
                            ErrDest::Null
                        } else {
                            ErrDest::File(target.unwrap(), r.kind == RedirKind::ErrAppend)
                        };
                    }
                    RedirKind::ErrToOut => stderr = ErrDest::ToStdout,
                }
            }
            stages.push(Stage { argv, env, stderr });
        }

        let display = stages.iter().map(|s| exec::display_argv(&s.argv)).collect::<Vec<_>>().join(" | ");
        let names: Vec<String> = stages.iter().map(|s| s.argv[0].clone()).collect();
        let _ = std::io::stdout().flush();
        self.check_deadline()?;
        if crate::dry::on() {
            // A dry run starts no program, unless every stage was allowed and no file is written.
            let mut writes = false;
            let mut shown = Vec::new();
            for st in &stages {
                let mut text = exec::display_argv(&st.argv);
                if let ErrDest::File(path, append) = &st.stderr {
                    writes = true;
                    text.push_str(&format!(" {} {}", if *append { "2>>" } else { "2>" }, crate::dry::path(path)));
                }
                shown.push(text);
            }
            let mut shown = shown.join(" | ");
            if let OutDest::File(path, append) = &stdout {
                writes = true;
                shown.push_str(&format!(" {} {}", if *append { ">>" } else { ">" }, crate::dry::path(path)));
            }
            let allowed = !writes && stages.iter().all(|st| crate::dry::may_run(&st.argv));
            let no_place = if allowed { crate::dry::no_place_to_run(None) } else { None };
            if allowed && no_place.is_none() {
                crate::dry::count_run();
            } else {
                // each program is looked up as in a real run, so a name that does not exist still fails
                for st in &stages {
                    match exec::resolve(&st.argv[0]) {
                        Ok(_) => {}
                        Err(e) if !c.check => {
                            let code = e.extra.iter().find(|(k, _)| k == "code").map(|(_, v)| v.clone()).unwrap_or(Value::Int(127));
                            return Ok(result_record(false, code, "", &e.msg));
                        }
                        Err(e) => return Err(e.into()),
                    }
                }
                crate::dry::skip(|| format!("run {}{}", shown, no_place.unwrap_or_default()));
                // the files its output goes to would be there afterwards
                for st in &stages {
                    if let ErrDest::File(path, _) = &st.stderr {
                        crate::vfs::made_file(path, crate::vfs::FROM_A_PROGRAM);
                    }
                }
                if let OutDest::File(path, _) = &stdout {
                    crate::vfs::made_file(path, crate::vfs::FROM_A_PROGRAM);
                }
                return Ok(match (c.check, c.capture) {
                    (true, true) => Value::str(""),
                    (true, false) => Value::Null,
                    (false, _) => result_record(true, Value::Int(0), "", ""),
                });
            }
        }
        let pipeline =
            Pipeline { stages, stdin, stdout, capture_stderr: c.capture && !c.check, cwd: None, deadline: self.deadline() };
        let outcome = match exec::run_pipeline(pipeline) {
            Ok(o) => o,
            Err(e) if e.kind == "timeout" => {
                self.check_deadline()?;
                return Err(e.into());
            }
            Err(e) if !c.check && e.kind == "command" => {
                // `$?` never fails for a missing or unrunnable program: report it in the result.
                let code = e.extra.iter().find(|(k, _)| k == "code").map(|(_, v)| v.clone()).unwrap_or(Value::Int(127));
                return Ok(result_record(false, code, "", &e.msg));
            }
            Err(e) => return Err(e.into()),
        };
        let code = outcome.code();
        if c.check {
            if code != 0 {
                let stage = outcome.failed_stage().unwrap_or(0);
                let mut msg = format!("command failed with exit code {}: {}", code, display);
                if n > 1 {
                    msg = format!("command failed with exit code {} (`{}` in the pipeline): {}", code, names[stage], display);
                }
                let mut e = BalmError::new(msg)
                    .kind("command")
                    .with("code", Value::Int(code as i64))
                    .with("cmd", Value::str(&display));
                if c.capture {
                    e = e.with("out", Value::str(exec::decode_output(&outcome.out)));
                }
                let prog = std::path::Path::new(&names[stage])
                    .file_stem()
                    .map(|s| s.to_string_lossy().to_lowercase())
                    .unwrap_or_default();
                if code == 1 && matches!(prog.as_str(), "grep" | "egrep" | "fgrep" | "rg" | "findstr" | "diff" | "cmp" | "test") {
                    e = e.hint(format!(
                        "`{}` exits with 1 for \"no match\" / \"different\"; to inspect the result instead of failing, use `$?(...)` and check `.code`",
                        prog
                    ));
                } else {
                    e = e.hint("to handle failures yourself, use `$?` (returns {ok, code, out, err}) or try/catch");
                }
                return Err(e.into());
            }
            if c.capture {
                Ok(Value::str(exec::decode_output(&outcome.out)))
            } else {
                Ok(Value::Null)
            }
        } else {
            Ok(result_record(
                code == 0,
                Value::Int(code as i64),
                &exec::decode_output(&outcome.out),
                &exec::decode_output(&outcome.err),
            ))
        }
    }
}

pub fn result_record(ok: bool, code: Value, out: &str, errs: &str) -> Value {
    let mut m = IndexMap::new();
    m.insert("ok".to_string(), Value::Bool(ok));
    m.insert("code".to_string(), code);
    m.insert("out".to_string(), Value::str(out));
    m.insert("err".to_string(), Value::str(errs));
    Value::record(m)
}

fn at(c: Ctl, span: Span) -> Ctl {
    match c {
        Ctl::Err(mut e) => {
            if e.span.is_none() {
                e.span = Some(span);
            }
            Ctl::Err(e)
        }
        other => other,
    }
}

/// A type error about an int, in an expression of the loop `for a, b in list` that uses `a`: the
/// names were most likely written as (item, index), so the hint says which one the index is.
fn index_hint(mut e: Box<BalmError>, name: &str, loop_span: Span) -> Box<BalmError> {
    let Some(span) = e.span else { return e };
    let inside = span.src == loop_span.src && span.start >= loop_span.start && span.end <= loop_span.end;
    if e.kind != "type" || !inside || e.hint.as_deref().is_some_and(|h| h.contains("(index, item)")) {
        return e;
    }
    let has_word = |text: &str, word: &str| text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|w| w == word);
    if !has_word(&e.msg, "int") || !error::text(span).is_some_and(|t| has_word(&t, name)) {
        return e;
    }
    let note = format!("`{name}` is the index here: `for a, b in list` gives (index, item)");
    e.hint = Some(match e.hint.take() {
        Some(h) => format!("{note}\n{h}"),
        None => note,
    });
    e
}

fn err_kind_type<T>(msg: String) -> Res<T> {
    Err(BalmError::new(msg).kind("type").into())
}

fn overflow() -> BalmError {
    BalmError::new("integer overflow").kind("math").hint("ints are 64-bit; use float(x) for very large numbers")
}

fn truthiness_hint(v: &Value) -> String {
    match v {
        Value::Null => "Balm has no truthiness; compare explicitly: `x != null`".into(),
        Value::Str(_) => "Balm has no truthiness; compare explicitly: `s != \"\"` or `!s.is_empty()`".into(),
        Value::List(_) | Value::Record(_) => "Balm has no truthiness; compare explicitly: `!x.is_empty()` or `len(x) > 0`".into(),
        Value::Int(_) | Value::Float(_) => "Balm has no truthiness; compare explicitly: `n != 0`".into(),
        _ => "conditions must be `true` or `false`".into(),
    }
}

fn short_repr(v: &Value) -> String {
    let s = v.repr();
    if s.chars().count() > 60 {
        format!("{}...", s.chars().take(57).collect::<String>())
    } else {
        s
    }
}

fn set_env(name: &str, value: &Value) -> Res<()> {
    if name.is_empty() || name.contains('=') || name.contains('\0') {
        return err(format!("invalid environment variable name: {:?}", name));
    }
    match value {
        Value::Null => std::env::remove_var(name),
        Value::Str(_) | Value::Int(_) | Value::Float(_) | Value::Bool(_) => std::env::set_var(name, value.display()),
        other => {
            return Err(BalmError::new(format!("environment variables must be strings, got {}", other.type_name()))
                .kind("type")
                .hint("convert it first, e.g. with str(x), join(list, \";\") or to_json(x)")
                .into())
        }
    }
    Ok(())
}

/// Build the error raised by `throw value`.
pub fn thrown(v: Value) -> BalmError {
    match &v {
        Value::Str(s) => BalmError::new(s.to_string()),
        Value::Record(r) => {
            let r = r.borrow();
            let msg = match r.get("msg") {
                Some(Value::Str(s)) => s.to_string(),
                Some(other) => other.display(),
                None => v.repr(),
            };
            let mut e = BalmError::new(msg);
            if let Some(Value::Str(k)) = r.get("kind") {
                e.kind = k.to_string();
            }
            if let Some(Value::Str(h)) = r.get("hint") {
                e.hint = Some(h.to_string());
            }
            for (k, val) in r.iter() {
                if !matches!(k.as_str(), "msg" | "kind" | "hint" | "line" | "col" | "file") {
                    e.extra.push((k.clone(), val.clone()));
                }
            }
            e
        }
        other => BalmError::new(other.display()).with("value", v.clone()),
    }
}

/// The record bound by `catch e`.
pub fn error_to_value(e: &BalmError) -> Value {
    let mut m = IndexMap::new();
    // These six fields are always present, so a handler can read them without `?.`.
    m.insert("msg".to_string(), Value::str(&e.msg));
    m.insert("kind".to_string(), Value::str(&e.kind));
    let place = e.span.and_then(locate);
    m.insert("file".to_string(), place.as_ref().map(|p| Value::str(&p.0)).unwrap_or(Value::Null));
    m.insert("line".to_string(), place.as_ref().map(|p| Value::Int(p.1 as i64)).unwrap_or(Value::Null));
    m.insert("col".to_string(), place.as_ref().map(|p| Value::Int(p.2 as i64)).unwrap_or(Value::Null));
    m.insert("hint".to_string(), e.hint.as_ref().map(Value::str).unwrap_or(Value::Null));
    for (k, v) in &e.extra {
        m.insert(k.clone(), v.clone());
    }
    Value::record(m)
}

// ------------------------------------------------------------- operators

fn floor_div(a: i64, b: i64) -> Option<i64> {
    let q = a.checked_div(b)?;
    if a.wrapping_rem(b) != 0 && ((a < 0) != (b < 0)) {
        Some(q - 1)
    } else {
        Some(q)
    }
}

fn floor_mod(a: i64, b: i64) -> i64 {
    let r = a.wrapping_rem(b);
    if r != 0 && ((r < 0) != (b < 0)) {
        r + b
    } else {
        r
    }
}

pub fn binary(op: BinOp, l: &Value, r: &Value) -> Result<Value, BalmError> {
    use Value::*;
    let type_err = || {
        let mut e = BalmError::new(format!("cannot apply `{}` to {} and {}", op.symbol(), l.type_name(), r.type_name()))
            .kind("type");
        if op == BinOp::Add && (matches!(l, Str(_)) || matches!(r, Str(_))) {
            e = e.hint("to build text, interpolate: \"{a}{b}\", or convert with str(x)");
        } else if op == BinOp::Add && matches!((l, r), (Record(_), Record(_))) {
            e = e.hint("merge records with spread: {...a, ...b}");
        } else if l.is_null() || r.is_null() {
            e = e.hint("one side is null; provide a default with `??`, e.g. (x ?? 0)");
        }
        e
    };
    let div_zero = || BalmError::new("division by zero").kind("math");
    match op {
        BinOp::Eq => Ok(Bool(l.equals(r))),
        BinOp::Ne => Ok(Bool(!l.equals(r))),
        BinOp::Lt | BinOp::Le | BinOp::Gt | BinOp::Ge => {
            let o = l.compare(r).map_err(|m| BalmError::new(m).kind("type"))?;
            Ok(Bool(match op {
                BinOp::Lt => o == Ordering::Less,
                BinOp::Le => o != Ordering::Greater,
                BinOp::Gt => o == Ordering::Greater,
                _ => o != Ordering::Less,
            }))
        }
        BinOp::In => contains(r, l).map(Bool),
        BinOp::Add => match (l, r) {
            (Int(a), Int(b)) => a.checked_add(*b).map(Int).ok_or_else(overflow),
            (Int(_) | Float(_), Int(_) | Float(_)) => Ok(Float(l.as_f64().unwrap() + r.as_f64().unwrap())),
            (Str(a), Str(b)) => {
                let mut s = String::with_capacity(a.len() + b.len());
                s.push_str(a);
                s.push_str(b);
                Ok(Value::str(s))
            }
            (List(a), List(b)) => {
                let mut v = a.borrow().clone();
                v.extend(b.borrow().iter().cloned());
                Ok(Value::list(v))
            }
            _ => Err(type_err()),
        },
        BinOp::Sub => match (l, r) {
            (Int(a), Int(b)) => a.checked_sub(*b).map(Int).ok_or_else(overflow),
            (Int(_) | Float(_), Int(_) | Float(_)) => Ok(Float(l.as_f64().unwrap() - r.as_f64().unwrap())),
            _ => Err(type_err()),
        },
        BinOp::Mul => match (l, r) {
            (Int(a), Int(b)) => a.checked_mul(*b).map(Int).ok_or_else(overflow),
            (Int(_) | Float(_), Int(_) | Float(_)) => Ok(Float(l.as_f64().unwrap() * r.as_f64().unwrap())),
            (Str(s), Int(n)) | (Int(n), Str(s)) => Ok(Value::str(s.repeat((*n).max(0) as usize))),
            (List(a), Int(n)) | (Int(n), List(a)) => {
                let a = a.borrow();
                let mut v = Vec::with_capacity(a.len() * (*n).max(0) as usize);
                for _ in 0..(*n).max(0) {
                    v.extend(a.iter().cloned());
                }
                Ok(Value::list(v))
            }
            _ => Err(type_err()),
        },
        BinOp::Div => match (l, r) {
            (Int(_) | Float(_), Int(_) | Float(_)) => {
                let d = r.as_f64().unwrap();
                if d == 0.0 {
                    return Err(div_zero());
                }
                Ok(Float(l.as_f64().unwrap() / d))
            }
            _ => Err(type_err()),
        },
        BinOp::FloorDiv => match (l, r) {
            (Int(a), Int(b)) => {
                if *b == 0 {
                    return Err(div_zero());
                }
                floor_div(*a, *b).map(Int).ok_or_else(overflow)
            }
            (Int(_) | Float(_), Int(_) | Float(_)) => {
                let d = r.as_f64().unwrap();
                if d == 0.0 {
                    return Err(div_zero());
                }
                Ok(Float((l.as_f64().unwrap() / d).floor()))
            }
            _ => Err(type_err()),
        },
        BinOp::Mod => match (l, r) {
            (Int(a), Int(b)) => {
                if *b == 0 {
                    return Err(div_zero());
                }
                Ok(Int(floor_mod(*a, *b)))
            }
            (Int(_) | Float(_), Int(_) | Float(_)) => {
                let (a, b) = (l.as_f64().unwrap(), r.as_f64().unwrap());
                if b == 0.0 {
                    return Err(div_zero());
                }
                Ok(Float(a - b * (a / b).floor()))
            }
            _ => Err(type_err()),
        },
        BinOp::Pow => match (l, r) {
            (Int(a), Int(b)) if *b >= 0 => {
                let exp = u32::try_from(*b).map_err(|_| overflow())?;
                a.checked_pow(exp).map(Int).ok_or_else(overflow)
            }
            (Int(_) | Float(_), Int(_) | Float(_)) => Ok(Float(l.as_f64().unwrap().powf(r.as_f64().unwrap()))),
            _ => Err(type_err()),
        },
    }
}

/// `item in container`
pub fn contains(container: &Value, item: &Value) -> Result<bool, BalmError> {
    match (container, item) {
        (Value::List(l), _) => Ok(l.borrow().iter().any(|x| x.equals(item))),
        (Value::Str(s), Value::Str(sub)) => Ok(s.contains(&**sub)),
        (Value::Record(r), Value::Str(k)) => Ok(r.borrow().contains_key(&**k)),
        (Value::Env, Value::Str(k)) => Ok(std::env::var_os(&**k).is_some()),
        _ => Err(BalmError::new(format!(
            "cannot check whether {} is in {}",
            item.type_name(),
            container.type_name()
        ))
        .kind("type")),
    }
}

/// The message for a call with a number of arguments the function does not take, if that is so.
fn wrong_arity(def: &crate::ast::FuncDef, given: usize) -> Option<String> {
    let required = def.params.iter().filter(|p| p.default.is_none()).count();
    if given >= required && (def.rest.is_some() || given <= def.params.len()) {
        return None;
    }
    let want = if required == def.params.len() && def.rest.is_none() {
        format!("{}", required)
    } else if def.rest.is_some() {
        format!("at least {}", required)
    } else {
        format!("{} to {}", required, def.params.len())
    };
    Some(crate::error::arity_message(&def.signature(), &want, given))
}

/// A call by a built-in's name that reached a function of the script instead, with a number of
/// arguments that function does not take: most likely the built-in was meant (`m.get(k, 0)`
/// after `let get = h => ...`). The error says which function answered, and where it is from.
fn hides_builtin(name: &str, f: &Value, given: usize) -> Option<BalmError> {
    let Value::Func(func) = f else { return None };
    builtins::lookup(name)?;
    let message = wrong_arity(&func.def, given)?;
    let line = locate(func.def.body.span).map(|(_, line, _, _)| format!(", defined on line {}", line)).unwrap_or_default();
    Some(BalmError::new(message).hint(format!(
        "`{name}` is a function of this script{line}: it took the place of the built-in {name}() here. Give yours another name to use both."
    )))
}

pub fn index_value(o: &Value, i: &Value) -> Result<Value, BalmError> {
    match (o, i) {
        (Value::List(l), Value::Int(n)) => {
            let l = l.borrow();
            let len = l.len() as i64;
            let k = if *n < 0 { n + len } else { *n };
            if k < 0 || k >= len {
                return Err(BalmError::new(format!("index {} is out of range for a list of length {}", n, len))
                    .kind("index")
                    .hint("use get(list, i) to get null for a missing index, or first()/last()"));
            }
            Ok(l[k as usize].clone())
        }
        (Value::Str(s), Value::Int(n)) => {
            let len = s.chars().count() as i64;
            let k = if *n < 0 { n + len } else { *n };
            if k < 0 || k >= len {
                return Err(BalmError::new(format!("index {} is out of range for a string of length {}", n, len)).kind("index"));
            }
            Ok(Value::str(s.chars().nth(k as usize).unwrap().to_string()))
        }
        (Value::Record(r), Value::Str(k)) => {
            let r = r.borrow();
            match r.get(&**k) {
                Some(v) => Ok(v.clone()),
                None => {
                    let mut e = BalmError::new(format!("the record has no key {}", crate::value::quote_str(k))).kind("key");
                    if let Some(s) = closest(k, r.keys().map(|k| k.as_str())) {
                        e = e.hint(format!("did you mean {}? (use get(record, key) to get null for a missing key)", crate::value::quote_str(&s)));
                    } else {
                        e = e.hint("use get(record, key) or get(record, key, default) for keys that may be missing");
                    }
                    Err(e)
                }
            }
        }
        (Value::Env, Value::Str(k)) => Ok(std::env::var(&**k).map(Value::str).unwrap_or(Value::Null)),
        (Value::Null, _) => Err(BalmError::new("cannot index null").kind("type")),
        _ => Err(BalmError::new(format!("cannot index {} with {}", o.type_name(), i.type_name()))
            .kind("type")
            .hint("lists and strings are indexed by int, records by str")),
    }
}

pub fn slice_value(o: &Value, a: Option<&Value>, b: Option<&Value>, inclusive: bool) -> Result<Value, BalmError> {
    let bound = |v: Option<&Value>| -> Result<Option<i64>, BalmError> {
        match v {
            None | Some(Value::Null) => Ok(None),
            Some(Value::Int(i)) => Ok(Some(*i)),
            Some(other) => Err(BalmError::new(format!("slice bounds must be int, got {}", other.type_name())).kind("type")),
        }
    };
    let (a, b) = (bound(a)?, bound(b)?);
    let clamp = |len: usize| -> (usize, usize) {
        let len = len as i64;
        let norm = |x: i64| if x < 0 { (x + len).max(0) } else { x.min(len) };
        let start = a.map(norm).unwrap_or(0);
        let mut end = match b {
            Some(x) => {
                let e = norm(x);
                if inclusive {
                    (e + 1).min(len)
                } else {
                    e
                }
            }
            None => len,
        };
        if end < start {
            end = start;
        }
        (start as usize, end as usize)
    };
    match o {
        Value::List(l) => {
            let l = l.borrow();
            let (s, e) = clamp(l.len());
            Ok(Value::list(l[s..e].to_vec()))
        }
        Value::Str(st) => {
            let chars: Vec<char> = st.chars().collect();
            let (s, e) = clamp(chars.len());
            Ok(Value::str(chars[s..e].iter().collect::<String>()))
        }
        other => Err(BalmError::new(format!("cannot slice {}", other.type_name())).kind("type")),
    }
}
