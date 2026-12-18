//! Recursive-descent parser: tokens -> AST.

use crate::ast::*;
use crate::error::{BalmError, Span};
use crate::lexer::{CmdTok, Lexer, StrPart, Tok, Token, Word, WordPart};
use crate::value::Value;
use std::rc::Rc;

type PResult<T> = Result<T, BalmError>;

pub struct Parser<'a> {
    src: &'a str,
    src_id: u16,
    toks: Vec<Token>,
    pos: usize,
}

/// Parse a whole program (a script, a `-c` string, or a REPL entry).
pub fn parse_program(src: &str, src_id: u16) -> PResult<Vec<Stmt>> {
    let toks = Lexer::new(src, 0, src.len(), src_id).tokenize()?;
    let mut p = Parser { src, src_id, toks, pos: 0 };
    let mut stmts = Vec::new();
    p.skip_terminators();
    while !p.at(&Tok::Eof) {
        stmts.push(p.statement()?);
        p.end_of_statement(stmts.last())?;
        p.skip_terminators();
    }
    Ok(stmts)
}

/// A statement that ended too early is often syntax carried over from another language.
/// `before` is the lone name the statement consisted of, `found` the word that came next.
fn foreign_habit(before: Option<&str>, found: Option<&str>) -> Option<&'static str> {
    if let Some(hint) = match before.unwrap_or("") {
        "def" | "function" | "func" | "fun" => Some("functions are defined with `fn`: fn name(a, b) { ... }"),
        "var" | "const" | "local" | "set" | "auto" => Some("variables are declared with `let`: let name = value"),
        "not" => Some("the logical operators are `!`, `&&` and `||`: !ready"),
        "elif" | "elsif" | "elseif" => Some("write `else if`: if a { ... } else if b { ... }"),
        "class" | "struct" => Some("Balm has no classes; use a record: let point = {x: 1, y: 2}"),
        "echo" => Some("to print, call print(\"text\"); to run the program, write `$ echo text`"),
        _ => None,
    } {
        return Some(hint);
    }
    match found.unwrap_or("") {
        "and" | "or" | "not" => Some("the logical operators are `&&`, `||` and `!`: a && b"),
        "elif" | "elsif" | "elseif" => Some("write `else if`: if a { ... } else if b { ... }"),
        "then" | "do" => Some("blocks use braces, with no `then` or `do`: if ready { ... }"),
        "is" => Some("compare with `==` and `!=`: x == null"),
        _ => None,
    }
}

impl<'a> Parser<'a> {
    // ------------------------------------------------------------ helpers

    fn peek(&self) -> &Tok {
        &self.toks[self.pos.min(self.toks.len() - 1)].tok
    }

    fn peek_at(&self, n: usize) -> &Tok {
        &self.toks[(self.pos + n).min(self.toks.len() - 1)].tok
    }

    fn span(&self) -> Span {
        self.toks[self.pos.min(self.toks.len() - 1)].span
    }

    fn prev_span(&self) -> Span {
        self.toks[self.pos.saturating_sub(1).min(self.toks.len() - 1)].span
    }

    fn at(&self, t: &Tok) -> bool {
        self.peek() == t
    }

    fn advance(&mut self) -> Token {
        let t = self.toks[self.pos.min(self.toks.len() - 1)].clone();
        if self.pos < self.toks.len() - 1 {
            self.pos += 1;
        }
        t
    }

    fn eat(&mut self, t: &Tok) -> bool {
        if self.at(t) {
            self.advance();
            true
        } else {
            false
        }
    }

    fn error(&self, msg: impl Into<String>) -> BalmError {
        let e = BalmError::new(msg).kind("syntax").span(self.span());
        if self.at(&Tok::Eof) {
            e.with("incomplete", Value::Bool(true))
        } else {
            e
        }
    }

    fn expect(&mut self, t: &Tok, context: &str) -> PResult<Token> {
        if self.at(t) {
            Ok(self.advance())
        } else {
            Err(self.error(format!("expected {} {}, found {}", t.describe(), context, self.peek().describe())))
        }
    }

    fn skip_newlines(&mut self) {
        while self.at(&Tok::Newline) {
            self.advance();
        }
    }

    fn skip_terminators(&mut self) {
        while matches!(self.peek(), Tok::Newline | Tok::Semi) {
            self.advance();
        }
    }

    fn mk(&self, kind: ExprKind, start: Span) -> Expr {
        Expr { kind, span: start.to(self.prev_span()) }
    }

    fn end_of_statement(&mut self, last: Option<&Stmt>) -> PResult<()> {
        match self.peek() {
            Tok::Newline | Tok::Semi | Tok::Eof | Tok::RBrace => Ok(()),
            other => {
                let found = match other {
                    Tok::Ident(name) => Some(name.clone()),
                    _ => None,
                };
                let mut e = self.error(format!("expected end of statement, found {}", other.describe()));
                let before = match last {
                    Some(Stmt { kind: StmtKind::Expr(Expr { kind: ExprKind::Ident(name), .. }), .. }) => Some(name.as_str()),
                    _ => None,
                };
                if let Some(hint) = foreign_habit(before, found.as_deref()) {
                    e = e.hint(hint);
                } else if let (Some(_), Tok::Comma) = (before, other) {
                    // `a, b = 1, 2`
                    e = e.hint("several names at once are a list pattern: let [a, b] = [1, 2]");
                } else if let Some(name) = before {
                    e = e.hint(format!(
                        "to run the external command `{name}`, start the line with a dollar sign: `$ {name} ...`"
                    ));
                }
                Err(e)
            }
        }
    }

    /// Parse the source byte range `[start, end)` as a single expression (for interpolation).
    /// Parse the expression of a `{...}` interpolation. Code that fails to parse here is very often a
    /// literal brace that was not meant as an interpolation, so the error says how to write one.
    fn sub_expr(&self, start: usize, end: usize) -> PResult<Expr> {
        self.sub_expr_inner(start, end).map_err(|e| {
            if e.hint.is_some() {
                e
            } else {
                e.hint("this is inside a `{...}` interpolation; for a literal brace write `\\{` or use a raw string '...'")
            }
        })
    }

    fn sub_expr_inner(&self, start: usize, end: usize) -> PResult<Expr> {
        let toks = Lexer::new(self.src, start, end, self.src_id).tokenize()?;
        let mut p = Parser { src: self.src, src_id: self.src_id, toks, pos: 0 };
        p.skip_newlines();
        let e = p.expr()?;
        p.skip_newlines();
        if !p.at(&Tok::Eof) {
            return Err(BalmError::new(format!("unexpected {} in interpolation", p.peek().describe()))
                .kind("syntax")
                .span(p.span())
                .hint("an interpolation holds one expression: {expr} or {expr:format}"));
        }
        Ok(e)
    }

    fn str_segs(&self, parts: &[StrPart]) -> PResult<Vec<StrSeg>> {
        let mut segs = Vec::with_capacity(parts.len());
        for p in parts {
            segs.push(match p {
                StrPart::Lit(s) => StrSeg::Lit(s.clone()),
                StrPart::Expr { start, end, spec } => StrSeg::Expr(Box::new(self.sub_expr(*start, *end)?), spec.clone()),
            });
        }
        Ok(segs)
    }

    // --------------------------------------------------------- statements

    fn block(&mut self) -> PResult<Block> {
        self.expect(&Tok::LBrace, "to start a block").map_err(|e| {
            e.hint("blocks are always written with braces (no `then`, `do` or `:`): if ready { ... } else { ... }")
        })?;
        let mut stmts = Vec::new();
        self.skip_terminators();
        while !self.at(&Tok::RBrace) {
            if self.at(&Tok::Eof) {
                return Err(self.error("expected `}` to close the block"));
            }
            stmts.push(self.statement()?);
            self.end_of_statement(stmts.last())?;
            self.skip_terminators();
        }
        self.advance();
        Ok(stmts)
    }

    fn statement(&mut self) -> PResult<Stmt> {
        let start = self.span();
        let kind = match self.peek() {
            Tok::Let => {
                self.advance();
                let pat = self.pattern()?;
                if !self.at(&Tok::Eq) {
                    return Err(self
                        .error(format!("expected `=` after the name in `let`, found {}", self.peek().describe()))
                        .hint("every variable starts with a value: `let name = value`"));
                }
                self.advance();
                self.skip_newlines();
                let value = self.expr()?;
                StmtKind::Let(pat, value)
            }
            Tok::Fn if matches!(self.peek_at(1), Tok::Ident(_)) => {
                self.advance();
                let Tok::Ident(name) = self.advance().tok else { unreachable!() };
                StmtKind::Fn(self.func_rest(Some(name))?)
            }
            Tok::While => {
                self.advance();
                let cond = self.expr()?;
                let body = self.block()?;
                StmtKind::While(cond, body)
            }
            Tok::For => {
                self.advance();
                let mut vars = vec![self.pattern()?];
                if self.eat(&Tok::Comma) {
                    vars.push(self.pattern()?);
                }
                self.expect(&Tok::In, "in `for` loop (for x in items { ... })")?;
                let iter = self.expr()?;
                let body = self.block()?;
                StmtKind::For { vars, iter, body }
            }
            Tok::Return => {
                self.advance();
                if matches!(self.peek(), Tok::Newline | Tok::Semi | Tok::Eof | Tok::RBrace) {
                    StmtKind::Return(None)
                } else {
                    StmtKind::Return(Some(self.expr()?))
                }
            }
            Tok::Break => {
                self.advance();
                StmtKind::Break
            }
            Tok::Continue => {
                self.advance();
                StmtKind::Continue
            }
            Tok::Throw => {
                self.advance();
                StmtKind::Throw(self.expr()?)
            }
            Tok::Defer => {
                self.advance();
                StmtKind::Defer(Rc::new(self.expr()?))
            }
            _ => {
                let target = self.expr()?;
                let op = match self.peek() {
                    Tok::Eq => Some(None),
                    Tok::PlusEq => Some(Some(BinOp::Add)),
                    Tok::MinusEq => Some(Some(BinOp::Sub)),
                    Tok::StarEq => Some(Some(BinOp::Mul)),
                    Tok::SlashEq => Some(Some(BinOp::Div)),
                    _ => None,
                };
                match op {
                    None => StmtKind::Expr(target),
                    Some(op) => {
                        let ok = matches!(
                            target.kind,
                            ExprKind::Ident(_) | ExprKind::Index(..) | ExprKind::Member { safe: false, .. }
                        );
                        if !ok {
                            return Err(BalmError::new("cannot assign to this expression")
                                .kind("syntax")
                                .span(target.span)
                                .hint("assignment targets are variables, `list[i]`, `record.field` or `record[key]`"));
                        }
                        self.advance();
                        self.skip_newlines();
                        let value = self.expr()?;
                        StmtKind::Assign { target, op, value }
                    }
                }
            }
        };
        Ok(Stmt { kind, span: start.to(self.prev_span()) })
    }

    fn pattern(&mut self) -> PResult<Pattern> {
        match self.peek().clone() {
            Tok::Ident(n) => {
                self.advance();
                Ok(if n == "_" { Pattern::Ignore } else { Pattern::Name(n) })
            }
            Tok::LBracket => {
                self.advance();
                let mut items = Vec::new();
                let mut rest = None;
                while !self.at(&Tok::RBracket) {
                    if self.eat(&Tok::Ellipsis) {
                        match self.advance().tok {
                            Tok::Ident(n) => rest = Some(n),
                            _ => return Err(self.error("expected a name after `...`")),
                        }
                        break;
                    }
                    items.push(self.pattern()?);
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                self.expect(&Tok::RBracket, "to close the list pattern")?;
                Ok(Pattern::List(items, rest))
            }
            Tok::LBrace => {
                self.advance();
                self.skip_newlines();
                let mut fields = Vec::new();
                while !self.at(&Tok::RBrace) {
                    let key = match self.advance().tok {
                        Tok::Ident(n) => n,
                        Tok::Str(parts) => match parts.as_slice() {
                            [StrPart::Lit(s)] => s.clone(),
                            _ => return Err(self.error("record pattern keys must be plain names")),
                        },
                        _ => {
                            self.pos -= 1;
                            return Err(self.error(format!("expected a field name, found {}", self.peek().describe())));
                        }
                    };
                    let pat = if self.eat(&Tok::Colon) { self.pattern()? } else { Pattern::Name(key.clone()) };
                    let default = if self.eat(&Tok::Eq) { Some(self.expr()?) } else { None };
                    fields.push((key, pat, default));
                    self.skip_newlines();
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                    self.skip_newlines();
                }
                self.expect(&Tok::RBrace, "to close the record pattern")?;
                Ok(Pattern::Record(fields))
            }
            other => {
                let mut e = self.error(format!("expected a variable name, found {}", other.describe()));
                if other.is_keyword() {
                    e = e.hint(format!("`{}` is a reserved word; pick another name", other.text()));
                }
                Err(e)
            }
        }
    }

    /// Parse `(params) { body }` after `fn` / `fn name`.
    fn func_rest(&mut self, name: Option<String>) -> PResult<Rc<FuncDef>> {
        let (params, rest) = self.params()?;
        let start = self.span();
        let body = self.block()?;
        let body = self.mk(ExprKind::Block(body), start);
        Ok(Rc::new(FuncDef { name, params, rest, body }))
    }

    fn params(&mut self) -> PResult<(Vec<Param>, Option<String>)> {
        self.expect(&Tok::LParen, "to start the parameter list")?;
        let mut params = Vec::new();
        let mut rest = None;
        while !self.at(&Tok::RParen) {
            if self.eat(&Tok::Ellipsis) {
                match self.advance().tok {
                    Tok::Ident(n) => rest = Some(n),
                    _ => return Err(self.error("expected a parameter name after `...`")),
                }
                break;
            }
            let (name, pattern) = match self.peek().clone() {
                Tok::Ident(n) => {
                    self.advance();
                    (n, None)
                }
                // a destructuring parameter: ([key, value]) => ...   fn f({host, port}) { ... }
                Tok::LBracket | Tok::LBrace => {
                    let pat = self.pattern()?;
                    (pat.describe(), Some(pat))
                }
                other => return Err(self.error(format!("expected a parameter name, found {}", other.describe()))),
            };
            let default = if self.eat(&Tok::Eq) { Some(self.expr()?) } else { None };
            if default.is_none() && params.iter().any(|p: &Param| p.default.is_some()) {
                return Err(self.error("parameters without a default must come before parameters with one"));
            }
            params.push(Param { name, default, pattern });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        self.expect(&Tok::RParen, "to close the parameter list")?;
        Ok((params, rest))
    }

    // -------------------------------------------------------- expressions

    pub fn expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        let lhs = self.or()?;
        if self.eat(&Tok::QQ) {
            self.skip_newlines();
            let rhs = self.expr()?;
            return Ok(self.mk(ExprKind::Coalesce(Box::new(lhs), Box::new(rhs)), start));
        }
        Ok(lhs)
    }

    fn or(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.and()?;
        while self.eat(&Tok::OrOr) {
            self.skip_newlines();
            let rhs = self.and()?;
            lhs = self.mk(ExprKind::Or(Box::new(lhs), Box::new(rhs)), start);
        }
        Ok(lhs)
    }

    fn and(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.comparison()?;
        while self.eat(&Tok::AndAnd) {
            self.skip_newlines();
            let rhs = self.comparison()?;
            lhs = self.mk(ExprKind::And(Box::new(lhs), Box::new(rhs)), start);
        }
        Ok(lhs)
    }

    fn comparison(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.range()?;
        loop {
            let op = match self.peek() {
                Tok::EqEq => BinOp::Eq,
                Tok::NotEq => BinOp::Ne,
                Tok::Lt => BinOp::Lt,
                Tok::Le => BinOp::Le,
                Tok::Gt => BinOp::Gt,
                Tok::Ge => BinOp::Ge,
                Tok::In => BinOp::In,
                _ => break,
            };
            self.advance();
            self.skip_newlines();
            let rhs = self.range()?;
            lhs = self.mk(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), start);
        }
        Ok(lhs)
    }

    fn range(&mut self) -> PResult<Expr> {
        let start = self.span();
        let lhs = self.additive()?;
        if matches!(self.peek(), Tok::DotDot | Tok::DotDotEq) {
            let inclusive = self.at(&Tok::DotDotEq);
            self.advance();
            let end = if self.at(&Tok::RBracket) { None } else { Some(Box::new(self.additive()?)) };
            return Ok(self.mk(ExprKind::Range { start: Some(Box::new(lhs)), end, inclusive }, start));
        }
        Ok(lhs)
    }

    fn additive(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.multiplicative()?;
        loop {
            let op = match self.peek() {
                Tok::Plus => BinOp::Add,
                Tok::Minus => BinOp::Sub,
                _ => break,
            };
            self.advance();
            self.skip_newlines();
            let rhs = self.multiplicative()?;
            lhs = self.mk(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), start);
        }
        Ok(lhs)
    }

    fn multiplicative(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut lhs = self.unary()?;
        loop {
            let op = match self.peek() {
                Tok::Star => BinOp::Mul,
                Tok::Slash => BinOp::Div,
                Tok::SlashSlash => BinOp::FloorDiv,
                Tok::Percent => BinOp::Mod,
                _ => break,
            };
            self.advance();
            self.skip_newlines();
            let rhs = self.unary()?;
            lhs = self.mk(ExprKind::Binary(op, Box::new(lhs), Box::new(rhs)), start);
        }
        Ok(lhs)
    }

    fn unary(&mut self) -> PResult<Expr> {
        let start = self.span();
        match self.peek() {
            Tok::Minus => {
                self.advance();
                let e = self.unary()?;
                Ok(self.mk(ExprKind::Unary(UnOp::Neg, Box::new(e)), start))
            }
            Tok::Bang => {
                self.advance();
                let e = self.unary()?;
                Ok(self.mk(ExprKind::Unary(UnOp::Not, Box::new(e)), start))
            }
            _ => self.power(),
        }
    }

    fn power(&mut self) -> PResult<Expr> {
        let start = self.span();
        let base = self.postfix()?;
        if self.eat(&Tok::StarStar) {
            self.skip_newlines();
            let exp = self.unary()?;
            return Ok(self.mk(ExprKind::Binary(BinOp::Pow, Box::new(base), Box::new(exp)), start));
        }
        Ok(base)
    }

    fn postfix(&mut self) -> PResult<Expr> {
        let start = self.span();
        let mut e = self.primary()?;
        loop {
            match self.peek() {
                Tok::LParen => {
                    let args = self.args()?;
                    e = self.mk(ExprKind::Call { callee: Box::new(e), args }, start);
                }
                Tok::LBracket => {
                    self.advance();
                    let istart = self.span();
                    let idx = if matches!(self.peek(), Tok::DotDot | Tok::DotDotEq) {
                        let inclusive = self.at(&Tok::DotDotEq);
                        self.advance();
                        let end = if self.at(&Tok::RBracket) { None } else { Some(Box::new(self.additive()?)) };
                        self.mk(ExprKind::Range { start: None, end, inclusive }, istart)
                    } else {
                        self.expr()?
                    };
                    self.expect(&Tok::RBracket, "to close the index")?;
                    e = self.mk(ExprKind::Index(Box::new(e), Box::new(idx)), start);
                }
                Tok::QDot if matches!(self.peek_at(1), Tok::LBracket) => {
                    self.advance();
                    self.advance();
                    let idx = self.expr()?;
                    self.expect(&Tok::RBracket, "to close the index")?;
                    e = self.mk(ExprKind::SafeIndex(Box::new(e), Box::new(idx)), start);
                }
                Tok::Dot | Tok::QDot => {
                    let safe = self.at(&Tok::QDot);
                    self.advance();
                    let name = match self.peek().clone() {
                        Tok::Ident(n) => n,
                        t if t.is_keyword() => t.text().to_string(),
                        other => {
                            return Err(self.error(format!("expected a field or method name after `.`, found {}", other.describe())))
                        }
                    };
                    self.advance();
                    if self.at(&Tok::LParen) {
                        let args = self.args()?;
                        e = self.mk(ExprKind::MethodCall { obj: Box::new(e), name, args, safe }, start);
                    } else {
                        e = self.mk(ExprKind::Member { obj: Box::new(e), name, safe }, start);
                    }
                }
                _ => break,
            }
        }
        Ok(e)
    }

    fn args(&mut self) -> PResult<Vec<Elem>> {
        self.expect(&Tok::LParen, "to start the arguments")?;
        let mut args = Vec::new();
        while !self.at(&Tok::RParen) {
            let spread = self.eat(&Tok::Ellipsis);
            let expr = self.expr()?;
            args.push(Elem { spread, expr });
            if !self.eat(&Tok::Comma) {
                break;
            }
        }
        if !self.at(&Tok::RParen) {
            return Err(self.error(format!("expected `,` or `)` in the argument list, found {}", self.peek().describe())));
        }
        self.advance();
        Ok(args)
    }

    fn primary(&mut self) -> PResult<Expr> {
        let start = self.span();
        match self.peek().clone() {
            Tok::Int(i) => {
                self.advance();
                Ok(self.mk(ExprKind::Int(i), start))
            }
            Tok::Float(f) => {
                self.advance();
                Ok(self.mk(ExprKind::Float(f), start))
            }
            Tok::Str(parts) => {
                self.advance();
                let segs = self.str_segs(&parts)?;
                Ok(self.mk(ExprKind::Str(segs), start))
            }
            Tok::True => {
                self.advance();
                Ok(self.mk(ExprKind::Bool(true), start))
            }
            Tok::False => {
                self.advance();
                Ok(self.mk(ExprKind::Bool(false), start))
            }
            Tok::Null => {
                self.advance();
                Ok(self.mk(ExprKind::Null, start))
            }
            Tok::Ident(name) => {
                self.advance();
                if self.at(&Tok::Arrow) {
                    self.advance();
                    let params = vec![Param { name, default: None, pattern: None }];
                    return self.lambda_body(params, None, start);
                }
                Ok(self.mk(ExprKind::Ident(name), start))
            }
            Tok::LParen => {
                if self.lambda_ahead() {
                    let (params, rest) = self.params()?;
                    self.expect(&Tok::Arrow, "after the lambda parameters")?;
                    return self.lambda_body(params, rest, start);
                }
                self.advance();
                let e = self.expr()?;
                self.expect(&Tok::RParen, "to close the parenthesis")?;
                Ok(Expr { kind: e.kind, span: start.to(self.prev_span()) })
            }
            Tok::LBracket => {
                self.advance();
                let mut items = Vec::new();
                while !self.at(&Tok::RBracket) {
                    let spread = self.eat(&Tok::Ellipsis);
                    let expr = self.expr()?;
                    items.push(Elem { spread, expr });
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                }
                if !self.at(&Tok::RBracket) {
                    return Err(self.error(format!("expected `,` or `]` in the list, found {}", self.peek().describe())));
                }
                self.advance();
                Ok(self.mk(ExprKind::List(items), start))
            }
            Tok::LBrace => {
                // `{name}` where a value is expected is the record {name: name}; a block that
                // only names a variable says nothing more than the name does
                let one_name = matches!(self.peek_at(1), Tok::Ident(_)) && matches!(self.peek_at(2), Tok::RBrace);
                if one_name || self.looks_like_record() {
                    self.record(start)
                } else {
                    let b = self.block()?;
                    Ok(self.mk(ExprKind::Block(b), start))
                }
            }
            Tok::If => self.if_expr(),
            Tok::Match => self.match_expr(),
            Tok::Try => self.try_expr(),
            Tok::Fn => {
                self.advance();
                let def = self.func_rest(None)?;
                Ok(self.mk(ExprKind::Lambda(def), start))
            }
            Tok::Cmd(c) => {
                self.advance();
                let cmd = self.cmd(&c)?;
                Ok(self.mk(ExprKind::Cmd(Box::new(cmd)), start))
            }
            Tok::Throw => {
                self.advance();
                let e = self.expr()?;
                Ok(self.mk(ExprKind::Throw(Box::new(e)), start))
            }
            Tok::Return => {
                self.advance();
                let value = if matches!(
                    self.peek(),
                    Tok::Newline | Tok::Semi | Tok::Eof | Tok::RBrace | Tok::RParen | Tok::RBracket | Tok::Comma
                ) {
                    None
                } else {
                    Some(Box::new(self.expr()?))
                };
                Ok(self.mk(ExprKind::Return(value), start))
            }
            Tok::Break => {
                self.advance();
                Ok(self.mk(ExprKind::Break, start))
            }
            Tok::Continue => {
                self.advance();
                Ok(self.mk(ExprKind::Continue, start))
            }
            other => {
                let mut e = self.error(format!("expected an expression, found {}", other.describe()));
                if matches!(other, Tok::Else) {
                    e = e.hint("`else` must follow the closing `}` of an `if` block");
                }
                if matches!(other, Tok::SlashSlash) {
                    e = e.hint("comments start with `#` in Balm (`//` is integer division)");
                }
                // `x %= 2`: the operator was read, and then `=` where its right side should be
                if matches!(other, Tok::Eq) && self.pos > 0 {
                    let op = match &self.toks[self.pos - 1].tok {
                        Tok::Percent => Some("%"),
                        Tok::SlashSlash => Some("//"),
                        Tok::StarStar => Some("**"),
                        _ => None,
                    };
                    if let Some(op) = op {
                        e = e.hint(format!("there is no `{op}=` (only `+=` `-=` `*=` `/=`): write x = x {op} ..."));
                    }
                }
                Err(e)
            }
        }
    }

    /// At `(`: is this `(a, b) => ...`?
    fn lambda_ahead(&self) -> bool {
        let mut depth = 0usize;
        let mut i = self.pos;
        while i < self.toks.len() {
            match &self.toks[i].tok {
                Tok::LParen | Tok::LBracket | Tok::LBrace => depth += 1,
                Tok::RParen | Tok::RBracket | Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        return matches!(self.toks.get(i + 1).map(|t| &t.tok), Some(Tok::Arrow));
                    }
                }
                Tok::Eof => return false,
                _ => {}
            }
            i += 1;
        }
        false
    }

    fn lambda_body(&mut self, params: Vec<Param>, rest: Option<String>, start: Span) -> PResult<Expr> {
        self.skip_newlines();
        let body = if self.at(&Tok::LBrace) && (matches!(self.peek_at(1), Tok::RBrace) || !self.looks_like_record()) {
            let bstart = self.span();
            let b = self.block()?;
            self.mk(ExprKind::Block(b), bstart)
        } else {
            self.expr()?
        };
        let def = Rc::new(FuncDef { name: None, params, rest, body });
        Ok(self.mk(ExprKind::Lambda(def), start))
    }

    /// At `{`: record literal (`{}`, `{key: ...}`, `{name, ...}`, `{...spread}`, `{[expr]: ...}`)
    /// or block?
    fn looks_like_record(&self) -> bool {
        let mut i = self.pos + 1;
        while matches!(self.toks.get(i).map(|t| &t.tok), Some(Tok::Newline)) {
            i += 1;
        }
        let Some(first) = self.toks.get(i).map(|t| &t.tok) else { return false };
        let second = self.toks.get(i + 1).map(|t| &t.tok);
        match first {
            Tok::RBrace | Tok::Ellipsis => true,
            Tok::Ident(_) => matches!(second, Some(Tok::Colon | Tok::Comma)),
            Tok::Str(_) | Tok::Int(_) => matches!(second, Some(Tok::Colon)),
            t if t.is_keyword() => matches!(second, Some(Tok::Colon)),
            Tok::LBracket => {
                let mut depth = 0usize;
                let mut j = i;
                while let Some(t) = self.toks.get(j).map(|t| &t.tok) {
                    match t {
                        Tok::LBracket | Tok::LParen | Tok::LBrace => depth += 1,
                        Tok::RBracket | Tok::RParen | Tok::RBrace => {
                            depth -= 1;
                            if depth == 0 {
                                return matches!(self.toks.get(j + 1).map(|t| &t.tok), Some(Tok::Colon));
                            }
                        }
                        Tok::Eof => return false,
                        _ => {}
                    }
                    j += 1;
                }
                false
            }
            _ => false,
        }
    }

    fn record(&mut self, start: Span) -> PResult<Expr> {
        self.advance();
        self.skip_newlines();
        let mut entries = Vec::new();
        while !self.at(&Tok::RBrace) {
            if self.eat(&Tok::Ellipsis) {
                entries.push(RecEntry::Spread(self.expr()?));
            } else if self.eat(&Tok::LBracket) {
                let key = self.expr()?;
                self.expect(&Tok::RBracket, "to close the computed key")?;
                self.expect(&Tok::Colon, "after the record key")?;
                self.skip_newlines();
                entries.push(RecEntry::Computed(key, self.expr()?));
            } else {
                let kspan = self.span();
                // `{name, ...}`: a name alone is the field `name` with the variable's value
                if let (Tok::Ident(n), Tok::Comma | Tok::RBrace | Tok::Newline) = (self.peek(), self.peek_at(1)) {
                    let name = n.clone();
                    self.advance();
                    entries.push(RecEntry::Pair(name.clone(), Expr { kind: ExprKind::Ident(name), span: kspan }));
                    self.skip_newlines();
                    if !self.eat(&Tok::Comma) {
                        break;
                    }
                    self.skip_newlines();
                    continue;
                }
                let key = match self.advance().tok {
                    Tok::Ident(n) => Ok(n),
                    Tok::Int(i) => Ok(i.to_string()),
                    Tok::Str(parts) => match parts.as_slice() {
                        [StrPart::Lit(s)] => Ok(s.clone()),
                        _ => Err(parts),
                    },
                    t if t.is_keyword() => Ok(t.text().to_string()),
                    other => {
                        self.pos -= 1;
                        return Err(self.error(format!("expected a record key, found {}", other.describe())));
                    }
                };
                self.expect(&Tok::Colon, "after the record key")?;
                self.skip_newlines();
                let value = self.expr()?;
                match key {
                    Ok(k) => entries.push(RecEntry::Pair(k, value)),
                    Err(parts) => {
                        let segs = self.str_segs(&parts)?;
                        entries.push(RecEntry::Computed(Expr { kind: ExprKind::Str(segs), span: kspan }, value));
                    }
                }
            }
            self.skip_newlines();
            if !self.eat(&Tok::Comma) {
                break;
            }
            self.skip_newlines();
        }
        if !self.at(&Tok::RBrace) {
            return Err(self
                .error(format!("expected `,` or `}}` in the record, found {}", self.peek().describe()))
                .hint("record entries are separated by commas: {name: \"x\", size: 3}"));
        }
        self.advance();
        Ok(self.mk(ExprKind::Record(entries), start))
    }

    fn if_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.advance();
        let cond = self.expr()?;
        let then = self.block()?;
        let save = self.pos;
        self.skip_newlines();
        let els = if self.eat(&Tok::Else) {
            if self.at(&Tok::If) {
                Some(Box::new(self.if_expr()?))
            } else {
                let bstart = self.span();
                let b = self.block()?;
                Some(Box::new(self.mk(ExprKind::Block(b), bstart)))
            }
        } else {
            self.pos = save;
            None
        };
        Ok(self.mk(ExprKind::If { cond: Box::new(cond), then, els }, start))
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.advance();
        let subject = self.expr()?;
        self.expect(&Tok::LBrace, "to start the match arms")?;
        let mut arms = Vec::new();
        loop {
            while matches!(self.peek(), Tok::Newline | Tok::Comma | Tok::Semi) {
                self.advance();
            }
            if self.at(&Tok::RBrace) {
                break;
            }
            if self.at(&Tok::Eof) {
                return Err(self.error("expected `}` to close `match`"));
            }
            let mut pats = vec![self.match_pat()?];
            while self.eat(&Tok::Pipe) {
                pats.push(self.match_pat()?);
            }
            let guard = if self.eat(&Tok::If) { Some(self.expr()?) } else { None };
            if !self.at(&Tok::Arrow) {
                return Err(self
                    .error(format!("expected `=>` after the match pattern, found {}", self.peek().describe()))
                    .hint("match arms look like: pattern => result"));
            }
            self.advance();
            self.skip_newlines();
            // as in a lambda: directly after `=>`, `{}` is an empty block
            let body = if self.at(&Tok::LBrace) && (matches!(self.peek_at(1), Tok::RBrace) || !self.looks_like_record()) {
                let bstart = self.span();
                let b = self.block()?;
                self.mk(ExprKind::Block(b), bstart)
            } else {
                self.expr()?
            };
            arms.push(Arm { pats, guard, body });
            if !matches!(self.peek(), Tok::Newline | Tok::Comma | Tok::Semi | Tok::RBrace) {
                return Err(self.error(format!("expected `,` or a new line after the match arm, found {}", self.peek().describe())));
            }
        }
        self.advance();
        Ok(self.mk(ExprKind::Match { subject: Box::new(subject), arms }, start))
    }

    fn match_pat(&mut self) -> PResult<MatchPat> {
        if let Tok::Ident(name) = self.peek().clone() {
            if matches!(self.peek_at(1), Tok::Arrow | Tok::Pipe | Tok::If) {
                self.advance();
                return Ok(if name == "_" { MatchPat::Wildcard } else { MatchPat::Bind(name) });
            }
        }
        Ok(MatchPat::Value(self.range()?))
    }

    fn try_expr(&mut self) -> PResult<Expr> {
        let start = self.span();
        self.advance();
        let body = self.block()?;
        let mut catch = None;
        let mut finally = None;
        let save = self.pos;
        self.skip_newlines();
        if self.eat(&Tok::Catch) {
            let name = match self.peek().clone() {
                Tok::Ident(n) => {
                    self.advance();
                    Some(n)
                }
                _ => None,
            };
            catch = Some((name, self.block()?));
        } else {
            self.pos = save;
        }
        let save = self.pos;
        self.skip_newlines();
        if self.eat(&Tok::Finally) {
            finally = Some(self.block()?);
        } else {
            self.pos = save;
        }
        // A bare `try { ... }` evaluates to null when the block fails.
        Ok(self.mk(ExprKind::Try { body, catch, finally }, start))
    }

    // ----------------------------------------------------------- commands

    fn cmd(&self, c: &CmdTok) -> PResult<Cmd> {
        let mut stages = Vec::with_capacity(c.stages.len());
        for s in &c.stages {
            let mut env = Vec::new();
            for (name, w) in &s.env {
                env.push((name.clone(), self.word(w)?));
            }
            let mut words = Vec::new();
            for w in &s.words {
                words.push(self.word(w)?);
            }
            let mut redirs = Vec::new();
            for r in &s.redirs {
                let target = match &r.target {
                    Some(w) => Some(self.word(w)?),
                    None => None,
                };
                redirs.push(CmdRedir { kind: r.kind, target, span: r.span });
            }
            stages.push(CmdStage { env, words, redirs });
        }
        Ok(Cmd { capture: c.capture, check: c.check, stages })
    }

    fn word(&self, w: &Word) -> PResult<CmdWord> {
        let mut segs = Vec::with_capacity(w.parts.len());
        for p in &w.parts {
            segs.push(match p {
                WordPart::Bare(s) => WordSeg::Bare(s.clone()),
                WordPart::Lit(s) => WordSeg::Lit(s.clone()),
                WordPart::Expr { start, end } => WordSeg::Expr(self.sub_expr(*start, *end)?),
                WordPart::Str(parts) => WordSeg::Str(self.str_segs(parts)?),
            });
        }
        Ok(CmdWord { segs, span: w.span })
    }
}
