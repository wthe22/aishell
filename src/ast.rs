//! Abstract syntax tree.

use crate::error::Span;
use crate::lexer::RedirKind;
use std::rc::Rc;

#[derive(Clone)]
pub struct Expr {
    pub kind: ExprKind,
    pub span: Span,
}

#[derive(Clone)]
pub enum StrSeg {
    Lit(String),
    Expr(Box<Expr>, Option<String>),
}

/// A list element or call argument, possibly spread with `...`.
#[derive(Clone)]
pub struct Elem {
    pub spread: bool,
    pub expr: Expr,
}

#[derive(Clone)]
pub enum RecEntry {
    Pair(String, Expr),
    Computed(Expr, Expr),
    Spread(Expr),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum BinOp {
    Add,
    Sub,
    Mul,
    Div,
    FloorDiv,
    Mod,
    Pow,
    Eq,
    Ne,
    Lt,
    Le,
    Gt,
    Ge,
    In,
}

impl BinOp {
    pub fn symbol(self) -> &'static str {
        match self {
            BinOp::Add => "+",
            BinOp::Sub => "-",
            BinOp::Mul => "*",
            BinOp::Div => "/",
            BinOp::FloorDiv => "//",
            BinOp::Mod => "%",
            BinOp::Pow => "**",
            BinOp::Eq => "==",
            BinOp::Ne => "!=",
            BinOp::Lt => "<",
            BinOp::Le => "<=",
            BinOp::Gt => ">",
            BinOp::Ge => ">=",
            BinOp::In => "in",
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
pub enum UnOp {
    Neg,
    Not,
}

#[derive(Clone)]
pub enum ExprKind {
    Null,
    Bool(bool),
    Int(i64),
    Float(f64),
    Str(Vec<StrSeg>),
    Ident(String),
    List(Vec<Elem>),
    Record(Vec<RecEntry>),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    And(Box<Expr>, Box<Expr>),
    Or(Box<Expr>, Box<Expr>),
    Coalesce(Box<Expr>, Box<Expr>),
    Range { start: Option<Box<Expr>>, end: Option<Box<Expr>>, inclusive: bool },
    Index(Box<Expr>, Box<Expr>),
    /// `obj?.[key]`: null when obj is null, the key is missing or the index is out of range.
    SafeIndex(Box<Expr>, Box<Expr>),
    Member { obj: Box<Expr>, name: String, safe: bool },
    Call { callee: Box<Expr>, args: Vec<Elem> },
    MethodCall { obj: Box<Expr>, name: String, args: Vec<Elem>, safe: bool },
    Lambda(Rc<FuncDef>),
    If { cond: Box<Expr>, then: Block, els: Option<Box<Expr>> },
    Match { subject: Box<Expr>, arms: Vec<Arm> },
    Try { body: Block, catch: Option<(Option<String>, Block)>, finally: Option<Block> },
    Block(Block),
    Cmd(Box<Cmd>),
    /// `throw`, `return`, `break`, `continue` in expression position (`x ?? throw "missing"`).
    Throw(Box<Expr>),
    Return(Option<Box<Expr>>),
    Break,
    Continue,
}

pub type Block = Vec<Stmt>;

#[derive(Clone)]
pub struct Stmt {
    pub kind: StmtKind,
    pub span: Span,
}

#[derive(Clone)]
pub enum StmtKind {
    Expr(Expr),
    Let(Pattern, Expr),
    Assign { target: Expr, op: Option<BinOp>, value: Expr },
    Fn(Rc<FuncDef>),
    While(Expr, Block),
    For { vars: Vec<Pattern>, iter: Expr, body: Block },
    Return(Option<Expr>),
    Break,
    Continue,
    Throw(Expr),
    Defer(Rc<Expr>),
}

impl Pattern {
    /// The pattern as source text, for signatures in error messages.
    pub fn describe(&self) -> String {
        match self {
            Pattern::Name(n) => n.clone(),
            Pattern::Ignore => "_".to_string(),
            Pattern::List(items, rest) => {
                let mut parts: Vec<String> = items.iter().map(|p| p.describe()).collect();
                if let Some(r) = rest {
                    parts.push(format!("...{}", r));
                }
                format!("[{}]", parts.join(", "))
            }
            Pattern::Record(fields) => {
                let parts: Vec<String> = fields
                    .iter()
                    .map(|(k, p, _)| match p {
                        Pattern::Name(n) if n == k => k.clone(),
                        other => format!("{}: {}", k, other.describe()),
                    })
                    .collect();
                format!("{{{}}}", parts.join(", "))
            }
        }
    }
}

/// Binding pattern for `let`, `for` and function parameters.
#[derive(Clone)]
pub enum Pattern {
    Name(String),
    Ignore,
    List(Vec<Pattern>, Option<String>),
    /// `{key}`, `{key: pattern}`, `{key = default}`, `{key: pattern = default}`
    Record(Vec<(String, Pattern, Option<Expr>)>),
}

pub struct Param {
    /// The parameter's name; for a destructuring parameter, its pattern written out (`[a, b]`).
    pub name: String,
    pub default: Option<Expr>,
    /// `([a, b]) => ...` / `fn f({host, port}) { ... }`: the argument is destructured.
    pub pattern: Option<Pattern>,
}

pub struct FuncDef {
    pub name: Option<String>,
    pub params: Vec<Param>,
    pub rest: Option<String>,
    pub body: Expr,
}

impl FuncDef {
    pub fn signature(&self) -> String {
        let mut parts: Vec<String> = self
            .params
            .iter()
            .map(|p| if p.default.is_some() { format!("{}?", p.name) } else { p.name.clone() })
            .collect();
        if let Some(r) = &self.rest {
            parts.push(format!("...{}", r));
        }
        format!("{}({})", self.name.as_deref().unwrap_or("fn"), parts.join(", "))
    }
}

#[derive(Clone)]
pub enum MatchPat {
    Wildcard,
    Bind(String),
    Value(Expr),
}

#[derive(Clone)]
pub struct Arm {
    pub pats: Vec<MatchPat>,
    pub guard: Option<Expr>,
    pub body: Expr,
}

// ------------------------------------------------------------------ commands

#[derive(Clone)]
pub enum WordSeg {
    Bare(String),
    Lit(String),
    Expr(Expr),
    Str(Vec<StrSeg>),
}

#[derive(Clone)]
pub struct CmdWord {
    pub segs: Vec<WordSeg>,
    pub span: Span,
}

#[derive(Clone)]
pub struct CmdRedir {
    pub kind: RedirKind,
    pub target: Option<CmdWord>,
    pub span: Span,
}

#[derive(Clone)]
pub struct CmdStage {
    pub env: Vec<(String, CmdWord)>,
    pub words: Vec<CmdWord>,
    pub redirs: Vec<CmdRedir>,
}

#[derive(Clone)]
pub struct Cmd {
    pub capture: bool,
    pub check: bool,
    pub stages: Vec<CmdStage>,
}
