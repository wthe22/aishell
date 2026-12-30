//! Lexer: source text -> tokens.
//!
//! Commands (`$ ...`, `$(...)`) are lexed here into a single structured token, because their
//! word rules (no escapes, no word splitting, `{expr}` interpolation) differ from expressions.

use crate::error::{BalmError, Span};

#[derive(Clone, Debug, PartialEq)]
pub enum StrPart {
    Lit(String),
    /// Byte range of an interpolated expression in the source, plus optional format spec.
    Expr { start: usize, end: usize, spec: Option<String> },
}

#[derive(Clone, Debug, PartialEq)]
pub enum WordPart {
    /// Unquoted text: `*` globs and a leading `~` expands.
    Bare(String),
    /// Quoted text: always literal.
    Lit(String),
    /// `{expr}` interpolation. A list here splices into several arguments.
    Expr { start: usize, end: usize },
    /// Double-quoted string with interpolation.
    Str(Vec<StrPart>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub parts: Vec<WordPart>,
    pub span: Span,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RedirKind {
    In,
    HereStr,
    Out,
    Append,
    Err,
    ErrAppend,
    ErrToOut,
    All,
    AllAppend,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Redir {
    pub kind: RedirKind,
    pub target: Option<Word>,
    pub span: Span,
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct StageTok {
    pub env: Vec<(String, Word)>,
    pub words: Vec<Word>,
    pub redirs: Vec<Redir>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct CmdTok {
    /// `$(...)` form: capture stdout instead of streaming it.
    pub capture: bool,
    /// `false` for the `$?` forms: return a result record instead of failing.
    pub check: bool,
    pub stages: Vec<StageTok>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Tok {
    Int(i64),
    Float(f64),
    Str(Vec<StrPart>),
    Ident(String),
    Cmd(CmdTok),
    // keywords
    Let,
    Fn,
    If,
    Else,
    While,
    For,
    In,
    Break,
    Continue,
    Return,
    Match,
    Try,
    Catch,
    Finally,
    Throw,
    Defer,
    True,
    False,
    Null,
    // punctuation
    LParen,
    RParen,
    LBracket,
    RBracket,
    LBrace,
    RBrace,
    Comma,
    Dot,
    Colon,
    Semi,
    Newline,
    Plus,
    Minus,
    Star,
    Slash,
    SlashSlash,
    Percent,
    StarStar,
    Eq,
    EqEq,
    NotEq,
    Lt,
    Le,
    Gt,
    Ge,
    AndAnd,
    OrOr,
    Bang,
    QQ,
    QDot,
    Arrow,
    DotDot,
    DotDotEq,
    Ellipsis,
    PlusEq,
    MinusEq,
    StarEq,
    SlashEq,
    Pipe,
    Eof,
}

impl Tok {
    pub fn describe(&self) -> String {
        match self {
            Tok::Int(i) => format!("number `{}`", i),
            Tok::Float(f) => format!("number `{}`", f),
            Tok::Str(_) => "string".into(),
            Tok::Ident(s) => format!("`{}`", s),
            Tok::Cmd(_) => "command".into(),
            Tok::Newline => "end of line".into(),
            Tok::Eof => "end of input".into(),
            other => format!("`{}`", other.text()),
        }
    }
    pub fn is_keyword(&self) -> bool {
        KEYWORDS.contains(&self.text())
    }
    pub fn text(&self) -> &'static str {
        match self {
            Tok::Let => "let",
            Tok::Fn => "fn",
            Tok::If => "if",
            Tok::Else => "else",
            Tok::While => "while",
            Tok::For => "for",
            Tok::In => "in",
            Tok::Break => "break",
            Tok::Continue => "continue",
            Tok::Return => "return",
            Tok::Match => "match",
            Tok::Try => "try",
            Tok::Catch => "catch",
            Tok::Finally => "finally",
            Tok::Throw => "throw",
            Tok::Defer => "defer",
            Tok::True => "true",
            Tok::False => "false",
            Tok::Null => "null",
            Tok::LParen => "(",
            Tok::RParen => ")",
            Tok::LBracket => "[",
            Tok::RBracket => "]",
            Tok::LBrace => "{",
            Tok::RBrace => "}",
            Tok::Comma => ",",
            Tok::Dot => ".",
            Tok::Colon => ":",
            Tok::Semi => ";",
            Tok::Plus => "+",
            Tok::Minus => "-",
            Tok::Star => "*",
            Tok::Slash => "/",
            Tok::SlashSlash => "//",
            Tok::Percent => "%",
            Tok::StarStar => "**",
            Tok::Eq => "=",
            Tok::EqEq => "==",
            Tok::NotEq => "!=",
            Tok::Lt => "<",
            Tok::Le => "<=",
            Tok::Gt => ">",
            Tok::Ge => ">=",
            Tok::AndAnd => "&&",
            Tok::OrOr => "||",
            Tok::Bang => "!",
            Tok::QQ => "??",
            Tok::QDot => "?.",
            Tok::Arrow => "=>",
            Tok::DotDot => "..",
            Tok::DotDotEq => "..=",
            Tok::Ellipsis => "...",
            Tok::PlusEq => "+=",
            Tok::MinusEq => "-=",
            Tok::StarEq => "*=",
            Tok::SlashEq => "/=",
            Tok::Pipe => "|",
            _ => "?",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Token {
    pub tok: Tok,
    pub span: Span,
}

pub const KEYWORDS: &[&str] = &[
    "let", "fn", "if", "else", "while", "for", "in", "break", "continue", "return", "match", "try", "catch",
    "finally", "throw", "defer", "true", "false", "null",
];

fn keyword(s: &str) -> Option<Tok> {
    Some(match s {
        "let" => Tok::Let,
        "fn" => Tok::Fn,
        "if" => Tok::If,
        "else" => Tok::Else,
        "while" => Tok::While,
        "for" => Tok::For,
        "in" => Tok::In,
        "break" => Tok::Break,
        "continue" => Tok::Continue,
        "return" => Tok::Return,
        "match" => Tok::Match,
        "try" => Tok::Try,
        "catch" => Tok::Catch,
        "finally" => Tok::Finally,
        "throw" => Tok::Throw,
        "defer" => Tok::Defer,
        "true" => Tok::True,
        "false" => Tok::False,
        "null" => Tok::Null,
        _ => return None,
    })
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_' || c >= 0x80
}

fn is_ident_char(c: u8) -> bool {
    is_ident_start(c) || c.is_ascii_digit()
}

fn utf8_len(c: u8) -> usize {
    if c < 0x80 {
        1
    } else if c >> 5 == 0b110 {
        2
    } else if c >> 4 == 0b1110 {
        3
    } else {
        4
    }
}

pub struct Lexer<'a> {
    src: &'a str,
    b: &'a [u8],
    pos: usize,
    end: usize,
    src_id: u16,
    stack: Vec<u8>,
    /// Source offset of each open bracket on `stack` (to point at the one left unclosed).
    opens: Vec<usize>,
    toks: Vec<Token>,
}

type LResult<T> = Result<T, BalmError>;

impl<'a> Lexer<'a> {
    /// Lex the byte range `[start, end)` of `src`. Spans are absolute within `src`.
    pub fn new(src: &'a str, start: usize, end: usize, src_id: u16) -> Lexer<'a> {
        Lexer { src, b: src.as_bytes(), pos: start, end, src_id, stack: vec![], opens: vec![], toks: vec![] }
    }

    fn error(&self, msg: impl Into<String>, start: usize, end: usize) -> BalmError {
        BalmError::new(msg).kind("syntax").span(Span::new(start, end.max(start + 1), self.src_id))
    }

    fn peek(&self) -> Option<u8> {
        self.at(self.pos)
    }

    fn at(&self, i: usize) -> Option<u8> {
        if i < self.end {
            Some(self.b[i])
        } else {
            None
        }
    }

    fn starts_with(&self, s: &str) -> bool {
        self.pos + s.len() <= self.end && &self.b[self.pos..self.pos + s.len()] == s.as_bytes()
    }

    fn push(&mut self, tok: Tok, start: usize) {
        self.toks.push(Token { tok, span: Span::new(start, self.pos, self.src_id) });
    }

    pub fn tokenize(mut self) -> LResult<Vec<Token>> {
        loop {
            self.skip_blank();
            let start = self.pos;
            let Some(c) = self.peek() else {
                self.push(Tok::Eof, start);
                break;
            };
            match c {
                b'\n' => {
                    self.pos += 1;
                    self.newline(start);
                }
                b'0'..=b'9' => self.number()?,
                b'"' => {
                    let parts = self.string()?;
                    self.push(Tok::Str(parts), start);
                }
                b'\'' => {
                    let s = self.raw_string()?;
                    self.push(Tok::Str(vec![StrPart::Lit(s)]), start);
                }
                b'$' => self.command()?,
                c if is_ident_start(c) => {
                    while self.peek().map(is_ident_char).unwrap_or(false) {
                        self.pos += 1;
                    }
                    let text = &self.src[start..self.pos];
                    let tok = keyword(text).unwrap_or_else(|| Tok::Ident(text.to_string()));
                    self.push(tok, start);
                }
                _ => self.punct()?,
            }
        }
        if let Some(&open) = self.stack.last() {
            let at = self.opens.last().copied().unwrap_or(self.end.saturating_sub(1));
            let close = match open {
                b'(' => ')',
                b'[' => ']',
                _ => '}',
            };
            return Err(self
                .error(format!("unclosed `{}`: this bracket is never closed with `{}`", open as char, close), at, at + 1)
                .with("incomplete", crate::value::Value::Bool(true)));
        }
        Ok(self.toks)
    }

    /// Skip spaces, tabs, carriage returns and `#` comments (but not newlines).
    fn skip_blank(&mut self) {
        while let Some(c) = self.peek() {
            match c {
                b' ' | b'\t' | b'\r' => self.pos += 1,
                b'#' => {
                    while let Some(c) = self.peek() {
                        if c == b'\n' {
                            break;
                        }
                        self.pos += 1;
                    }
                }
                _ => break,
            }
        }
    }

    fn newline(&mut self, start: usize) {
        if matches!(self.stack.last(), Some(b'(') | Some(b'[')) {
            return;
        }
        if matches!(self.toks.last().map(|t| &t.tok), Some(Tok::Newline) | None) {
            return;
        }
        if self.continues_on_next_line() {
            return;
        }
        self.toks.push(Token { tok: Tok::Newline, span: Span::new(start, start + 1, self.src_id) });
    }

    /// A line starting with `.name`, `?.`, `&&`, `||`, `??` or a binary operator that cannot begin
    /// a statement (`+ * % < > == !=`) continues the previous expression.
    /// Not `-` (unary minus), `!` (not), `[`/`(` (list, parenthesis) or `/` (so a `//` comment out of
    /// habit stays a clear error): those could start a statement of their own.
    fn continues_on_next_line(&self) -> bool {
        let mut i = self.pos;
        loop {
            match self.at(i) {
                Some(b' ') | Some(b'\t') | Some(b'\r') | Some(b'\n') => i += 1,
                Some(b'#') => {
                    while let Some(c) = self.at(i) {
                        if c == b'\n' {
                            break;
                        }
                        i += 1;
                    }
                }
                _ => break,
            }
        }
        let a = self.at(i);
        let b = self.at(i + 1);
        match (a, b) {
            (Some(b'.'), Some(c)) => is_ident_start(c),
            (Some(b'?'), Some(b'.')) | (Some(b'?'), Some(b'?')) => true,
            (Some(b'&'), Some(b'&')) | (Some(b'|'), Some(b'|')) => true,
            (Some(b'='), Some(b'=')) | (Some(b'!'), Some(b'=')) => true,
            (Some(b'+' | b'*' | b'%' | b'<' | b'>'), _) => true,
            _ => false,
        }
    }

    fn number(&mut self) -> LResult<()> {
        let start = self.pos;
        let radix = match (self.peek(), self.at(self.pos + 1)) {
            (Some(b'0'), Some(b'x' | b'X')) => 16,
            (Some(b'0'), Some(b'b' | b'B')) => 2,
            (Some(b'0'), Some(b'o' | b'O')) => 8,
            _ => 10,
        };
        if radix != 10 {
            self.pos += 2;
            let ds = self.pos;
            while self.peek().map(|c| c.is_ascii_alphanumeric() || c == b'_').unwrap_or(false) {
                self.pos += 1;
            }
            let digits: String = self.src[ds..self.pos].chars().filter(|c| *c != '_').collect();
            let v = i64::from_str_radix(&digits, radix)
                .map_err(|_| self.error("invalid number literal", start, self.pos))?;
            self.push(Tok::Int(v), start);
            return Ok(());
        }
        let mut is_float = false;
        while self.peek().map(|c| c.is_ascii_digit() || c == b'_').unwrap_or(false) {
            self.pos += 1;
        }
        if self.peek() == Some(b'.') && self.at(self.pos + 1).map(|c| c.is_ascii_digit()).unwrap_or(false) {
            is_float = true;
            self.pos += 1;
            while self.peek().map(|c| c.is_ascii_digit() || c == b'_').unwrap_or(false) {
                self.pos += 1;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            let n1 = self.at(self.pos + 1);
            let n2 = self.at(self.pos + 2);
            let exp = match n1 {
                Some(c) if c.is_ascii_digit() => true,
                Some(b'+' | b'-') => n2.map(|c| c.is_ascii_digit()).unwrap_or(false),
                _ => false,
            };
            if exp {
                is_float = true;
                self.pos += 2;
                while self.peek().map(|c| c.is_ascii_digit()).unwrap_or(false) {
                    self.pos += 1;
                }
            }
        }
        if self.peek().map(is_ident_start).unwrap_or(false) {
            let mut e = self.pos;
            while self.at(e).map(is_ident_char).unwrap_or(false) {
                e += 1;
            }
            let mut error = self.error("invalid number literal", start, e);
            // `{total:.2f}` written where no string is around it
            let line = &self.src[self.src[..start].rfind('\n').map(|i| i + 1).unwrap_or(0)..start];
            let after_colon_in_braces = line.rfind('{').map(|i| line[i..].contains(':')).unwrap_or(false);
            if after_colon_in_braces && matches!(&self.src[self.pos..e], "f" | "e" | "d" | "x" | "s" | "b" | "o") {
                error = error.hint("a format like `:.2f` works inside a string: \"{value:.2f}\"; outside one, call format(value, \".2f\")");
            }
            return Err(error);
        }
        let text: String = self.src[start..self.pos].chars().filter(|c| *c != '_').collect();
        if is_float {
            let v: f64 = text.parse().map_err(|_| self.error("invalid number literal", start, self.pos))?;
            self.push(Tok::Float(v), start);
        } else {
            let v: i64 = text
                .parse()
                .map_err(|_| self.error("integer literal is too large (max is 9223372036854775807)", start, self.pos))?;
            self.push(Tok::Int(v), start);
        }
        Ok(())
    }

    fn punct(&mut self) -> LResult<()> {
        let start = self.pos;
        let c = self.b[self.pos];
        let n = self.at(self.pos + 1);
        let n2 = self.at(self.pos + 2);
        let (tok, len) = match c {
            b'(' | b'[' | b'{' => {
                self.stack.push(c);
                self.opens.push(start);
                (
                    match c {
                        b'(' => Tok::LParen,
                        b'[' => Tok::LBracket,
                        _ => Tok::LBrace,
                    },
                    1,
                )
            }
            b')' | b']' | b'}' => {
                let want = match c {
                    b')' => b'(',
                    b']' => b'[',
                    _ => b'{',
                };
                self.opens.pop();
                match self.stack.pop() {
                    Some(open) if open == want => {}
                    Some(open) => {
                        return Err(self.error(
                            format!("mismatched `{}`: the innermost open bracket is `{}`", c as char, open as char),
                            start,
                            start + 1,
                        ))
                    }
                    None => return Err(self.error(format!("unmatched `{}`", c as char), start, start + 1)),
                }
                (
                    match c {
                        b')' => Tok::RParen,
                        b']' => Tok::RBracket,
                        _ => Tok::RBrace,
                    },
                    1,
                )
            }
            b'+' if n == Some(b'=') => (Tok::PlusEq, 2),
            b'+' => (Tok::Plus, 1),
            b'-' if n == Some(b'=') => (Tok::MinusEq, 2),
            b'-' => (Tok::Minus, 1),
            b'*' if n == Some(b'*') => (Tok::StarStar, 2),
            b'*' if n == Some(b'=') => (Tok::StarEq, 2),
            b'*' => (Tok::Star, 1),
            b'/' if n == Some(b'/') => (Tok::SlashSlash, 2),
            b'/' if n == Some(b'=') => (Tok::SlashEq, 2),
            b'/' => (Tok::Slash, 1),
            b'%' => (Tok::Percent, 1),
            b'=' if n == Some(b'=') => (Tok::EqEq, 2),
            b'=' if n == Some(b'>') => (Tok::Arrow, 2),
            b'=' => (Tok::Eq, 1),
            b'!' if n == Some(b'=') => (Tok::NotEq, 2),
            b'!' => (Tok::Bang, 1),
            b'<' if n == Some(b'=') => (Tok::Le, 2),
            b'<' => (Tok::Lt, 1),
            b'>' if n == Some(b'=') => (Tok::Ge, 2),
            b'>' => (Tok::Gt, 1),
            b'&' if n == Some(b'&') => (Tok::AndAnd, 2),
            b'|' if n == Some(b'|') => (Tok::OrOr, 2),
            b'|' => (Tok::Pipe, 1),
            b'?' if n == Some(b'?') => (Tok::QQ, 2),
            b'?' if n == Some(b'.') => (Tok::QDot, 2),
            b'.' if n == Some(b'.') && n2 == Some(b'.') => (Tok::Ellipsis, 3),
            b'.' if n == Some(b'.') && n2 == Some(b'=') => (Tok::DotDotEq, 3),
            b'.' if n == Some(b'.') => (Tok::DotDot, 2),
            b'.' => (Tok::Dot, 1),
            b',' => (Tok::Comma, 1),
            b':' => (Tok::Colon, 1),
            b';' => (Tok::Semi, 1),
            b'`' => {
                return Err(self
                    .error("backticks are not Balm syntax", start, start + 1)
                    .hint("to capture a command's output, write `$(command args)`"))
            }
            _ => {
                let ch = self.src[start..].chars().next().unwrap_or('?');
                let e = self.error(format!("unexpected character `{}`", ch), start, start + ch.len_utf8());
                return Err(match ch {
                    '?' => e.hint(
                        "there is no `cond ? a : b`; write: if cond { a } else { b }\n\
                         (`??` is the null fallback, `?.` the safe field access)",
                    ),
                    '&' | '|' | '^' | '~' => e.hint("Balm has no bitwise operators; the logical ones are `&&` and `||`"),
                    '@' => e.hint("Balm has no decorators or `@` variables; `{args}` passes all script arguments to a command"),
                    _ => e,
                });
            }
        };
        self.pos += len;
        self.push(tok, start);
        Ok(())
    }

    // ---------------------------------------------------------------- strings

    /// Lex a double-quoted string (single-line or triple-quoted) starting at `"`.
    fn string(&mut self) -> LResult<Vec<StrPart>> {
        if self.starts_with("\"\"\"") {
            return self.triple_string(false);
        }
        let open = self.pos;
        self.pos += 1;
        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut seg = self.pos;
        loop {
            let Some(c) = self.peek() else {
                return Err(self.error("unterminated string", open, open + 1));
            };
            match c {
                b'"' => {
                    cur.push_str(&self.src[seg..self.pos]);
                    self.pos += 1;
                    break;
                }
                b'\n' => {
                    return Err(self
                        .error("unterminated string", open, self.pos)
                        .hint("strings end on the line they start; use triple quotes \"\"\"...\"\"\" for multi-line text"))
                }
                b'\\' => {
                    cur.push_str(&self.src[seg..self.pos]);
                    self.escape(&mut cur)?;
                    seg = self.pos;
                }
                b'{' => {
                    cur.push_str(&self.src[seg..self.pos]);
                    if !cur.is_empty() {
                        parts.push(StrPart::Lit(std::mem::take(&mut cur)));
                    }
                    let (part, next) = self.interp(self.pos + 1)?;
                    parts.push(part);
                    self.pos = next;
                    seg = self.pos;
                }
                _ => self.pos += 1,
            }
        }
        if !cur.is_empty() || parts.is_empty() {
            parts.push(StrPart::Lit(cur));
        }
        Ok(parts)
    }

    /// Lex a raw single-quoted string (single-line or triple-quoted) starting at `'`.
    fn raw_string(&mut self) -> LResult<String> {
        if self.starts_with("'''") {
            let parts = self.triple_string(true)?;
            return Ok(match parts.into_iter().next() {
                Some(StrPart::Lit(s)) => s,
                _ => String::new(),
            });
        }
        let open = self.pos;
        self.pos += 1;
        let start = self.pos;
        loop {
            match self.peek() {
                Some(b'\'') => break,
                Some(b'\n') | None => {
                    return Err(self
                        .error("unterminated raw string", open, self.pos)
                        .hint("raw strings end on the line they start; use '''...''' for multi-line raw text"))
                }
                _ => self.pos += 1,
            }
        }
        let s = self.src[start..self.pos].to_string();
        self.pos += 1;
        Ok(s)
    }

    /// Process a backslash escape at `self.pos`, appending the result to `out`.
    fn escape(&mut self, out: &mut String) -> LResult<()> {
        let start = self.pos;
        self.pos += 1;
        let Some(c) = self.peek() else {
            return Err(self.error("unterminated string", start, start + 1));
        };
        self.pos += 1;
        match c {
            b'n' => out.push('\n'),
            b't' => out.push('\t'),
            b'r' => out.push('\r'),
            b'0' => out.push('\0'),
            b'e' => out.push('\x1b'),
            b'\\' => out.push('\\'),
            b'"' => out.push('"'),
            b'\'' => out.push('\''),
            b'{' => out.push('{'),
            b'}' => out.push('}'),
            b'$' => out.push('$'),
            b'\n' => {}
            b'\r' if self.peek() == Some(b'\n') => self.pos += 1,
            b'x' => {
                let hex = self.src.get(self.pos..self.pos + 2).unwrap_or("");
                let v = u8::from_str_radix(hex, 16)
                    .ok()
                    .filter(|v| *v < 0x80)
                    .ok_or_else(|| self.error("invalid \\x escape (expected two hex digits, 00-7f)", start, self.pos + 2))?;
                out.push(v as char);
                self.pos += 2;
            }
            b'u' => {
                if self.peek() != Some(b'{') {
                    return Err(self.error("invalid unicode escape (expected \\u{...})", start, self.pos));
                }
                let hs = self.pos + 1;
                let mut he = hs;
                while self.at(he).map(|c| c.is_ascii_hexdigit()).unwrap_or(false) {
                    he += 1;
                }
                if self.at(he) != Some(b'}') {
                    return Err(self.error("invalid unicode escape (expected \\u{...})", start, he));
                }
                let ch = u32::from_str_radix(&self.src[hs..he], 16)
                    .ok()
                    .and_then(char::from_u32)
                    .ok_or_else(|| self.error("invalid unicode code point", start, he + 1))?;
                out.push(ch);
                self.pos = he + 1;
            }
            _ => {
                let ch = self.src[start + 1..].chars().next().unwrap_or('?');
                return Err(self
                    .error(format!("unknown escape `\\{}`", ch), start, start + 1 + ch.len_utf8())
                    .hint("write `\\\\` for a literal backslash, or use a raw string: 'C:\\path' has no escapes"));
            }
        }
        Ok(())
    }

    /// Parse the `{expr[:spec]}` starting just after `{`. Returns the part and the position after `}`.
    fn interp(&self, start: usize) -> LResult<(StrPart, usize)> {
        let (expr_end, spec, next) = self.scan_interp(start)?;
        if self.src[start..expr_end].trim().is_empty() {
            return Err(self
                .error("empty `{}` interpolation", start - 1, next)
                .hint("write `\\{` for a literal brace, or use a raw string '...' which never interpolates"));
        }
        let spec = spec.map(|(a, b)| self.src[a..b].to_string());
        Ok((StrPart::Expr { start, end: expr_end, spec }, next))
    }

    /// Find the end of an interpolation starting just after `{`.
    /// Returns (expression end, format spec range, position after the closing `}`).
    fn scan_interp(&self, start: usize) -> LResult<(usize, Option<(usize, usize)>, usize)> {
        let mut depth = 0usize;
        let mut i = start;
        let mut spec_start: Option<usize> = None;
        let mut expr_end = start;
        loop {
            let Some(c) = self.at(i) else {
                return Err(self
                    .error("unterminated `{` interpolation", start - 1, start)
                    .hint("write `\\{` for a literal brace, or use a raw string '...' which never interpolates"));
            };
            if let Some(ss) = spec_start {
                if c == b'}' {
                    return Ok((expr_end, Some((ss, i)), i + 1));
                }
                if c == b'\n' {
                    return Err(self.error("unterminated `{` interpolation", start - 1, start));
                }
                i += 1;
                continue;
            }
            match c {
                b'"' | b'\'' => {
                    // A quote that never closes is nearly always the end of the enclosing string, reached
                    // because a literal `{` opened an interpolation by accident: blame the brace.
                    i = self.skip_string(i).map_err(|_| {
                        self.error("unterminated `{` interpolation", start - 1, start).hint(
                            "a `{` in a double-quoted string starts an interpolation; write `\\{` for a literal brace, or use a raw string '...'",
                        )
                    })?;
                    continue;
                }
                b'(' | b'[' | b'{' => depth += 1,
                b')' | b']' => depth = depth.saturating_sub(1),
                b'}' => {
                    if depth == 0 {
                        return Ok((i, None, i + 1));
                    }
                    depth -= 1;
                }
                b':' if depth == 0 => {
                    expr_end = i;
                    spec_start = Some(i + 1);
                }
                _ => {}
            }
            i += 1;
        }
    }

    /// Skip over a string literal starting at index `i`; returns the index after it.
    fn skip_string(&self, i: usize) -> LResult<usize> {
        let q = self.b[i];
        let triple = self.at(i + 1) == Some(q) && self.at(i + 2) == Some(q);
        let unterminated = || self.error("unterminated string", i, i + 1);
        if q == b'\'' {
            let mut j = if triple { i + 3 } else { i + 1 };
            loop {
                let c = self.at(j).ok_or_else(unterminated)?;
                if c == q {
                    if !triple {
                        return Ok(j + 1);
                    }
                    if self.at(j + 1) == Some(q) && self.at(j + 2) == Some(q) {
                        return Ok(j + 3);
                    }
                } else if c == b'\n' && !triple {
                    return Err(unterminated());
                }
                j += 1;
            }
        }
        let mut j = if triple { i + 3 } else { i + 1 };
        loop {
            let c = self.at(j).ok_or_else(unterminated)?;
            match c {
                b'\\' => j += 2,
                b'{' => j = self.scan_interp(j + 1)?.2,
                b'"' => {
                    if !triple {
                        return Ok(j + 1);
                    }
                    if self.at(j + 1) == Some(q) && self.at(j + 2) == Some(q) {
                        return Ok(j + 3);
                    }
                    j += 1;
                }
                b'\n' if !triple => return Err(unterminated()),
                _ => j += 1,
            }
        }
    }

    /// Triple-quoted strings: multi-line, with common indentation removed when the
    /// text starts on the line after the opening quotes.
    fn triple_string(&mut self, raw: bool) -> LResult<Vec<StrPart>> {
        let open = self.pos;
        let q = self.b[self.pos];
        self.pos += 3;
        let content_start = self.pos;
        let mut j = content_start;
        let content_end = loop {
            if self.at(j).is_none() {
                return Err(self
                    .error("unterminated multi-line string", open, open + 3)
                    .with("incomplete", crate::value::Value::Bool(true)));
            }
            if self.at(j) == Some(q) && self.at(j + 1) == Some(q) && self.at(j + 2) == Some(q) {
                break j;
            }
            if raw {
                j += 1;
            } else {
                match self.b[j] {
                    b'\\' => j += 2,
                    b'{' => j = self.scan_interp(j + 1)?.2,
                    _ => j += 1,
                }
            }
        };

        let mut body_start = content_start;
        let mut body_end = content_end;
        let mut indent = 0usize;
        let dedent = match (self.at(content_start), self.at(content_start + 1)) {
            (Some(b'\n'), _) => {
                body_start = content_start + 1;
                true
            }
            (Some(b'\r'), Some(b'\n')) => {
                body_start = content_start + 2;
                true
            }
            _ => false,
        };
        if dedent && body_start <= content_end {
            let text = &self.src[body_start..content_end];
            let lines: Vec<&str> = text.split('\n').collect();
            let mut min: Option<usize> = None;
            for (k, line) in lines.iter().enumerate() {
                let is_last = k == lines.len() - 1;
                let line = line.trim_end_matches('\r');
                let ws = line.len() - line.trim_start_matches([' ', '\t']).len();
                let blank = ws == line.len();
                if blank && !is_last {
                    continue;
                }
                min = Some(min.map_or(ws, |m: usize| m.min(ws)));
            }
            indent = min.unwrap_or(0);
            let last = lines.last().copied().unwrap_or("");
            if last.trim_matches([' ', '\t', '\r']).is_empty() {
                body_end = content_end - last.len();
            }
        }

        let mut parts = Vec::new();
        let mut cur = String::new();
        let mut i = body_start;
        let mut line_start = dedent;
        while i < body_end {
            if line_start {
                let mut k = 0;
                while k < indent && i < body_end && (self.b[i] == b' ' || self.b[i] == b'\t') {
                    i += 1;
                    k += 1;
                }
                line_start = false;
                continue;
            }
            let c = self.b[i];
            if c == b'\n' {
                cur.push('\n');
                i += 1;
                line_start = dedent;
            } else if c == b'\r' && self.at(i + 1) == Some(b'\n') {
                i += 1;
            } else if !raw && c == b'\\' {
                self.pos = i;
                self.escape(&mut cur)?;
                i = self.pos;
            } else if !raw && c == b'{' {
                if !cur.is_empty() {
                    parts.push(StrPart::Lit(std::mem::take(&mut cur)));
                }
                let (part, next) = self.interp(i + 1)?;
                parts.push(part);
                i = next;
            } else {
                let n = utf8_len(c);
                cur.push_str(&self.src[i..i + n]);
                i += n;
            }
        }
        if !cur.is_empty() || parts.is_empty() {
            parts.push(StrPart::Lit(cur));
        }
        self.pos = content_end + 3;
        Ok(parts)
    }

    // --------------------------------------------------------------- commands

    fn command(&mut self) -> LResult<()> {
        let start = self.pos;
        self.pos += 1;
        let mut check = true;
        if self.peek() == Some(b'?') {
            check = false;
            self.pos += 1;
        }
        let capture = self.peek() == Some(b'(');
        if capture {
            self.pos += 1;
        } else {
            match self.peek() {
                Some(b' ') | Some(b'\t') => {}
                None | Some(b'\n') | Some(b'\r') => {
                    return Err(self.error("expected a command after `$`", start, self.pos));
                }
                _ => {
                    let mut e = self.pos;
                    while self.at(e).map(is_ident_char).unwrap_or(false) {
                        e += 1;
                    }
                    return Err(self
                        .error(format!("`{}` is not Balm syntax", &self.src[start..e.max(start + 1)]), start, e)
                        .hint(
                            "variables are plain names: `name`, and environment variables are `env.NAME`\n\
                             to run a command, put a space after the dollar: `$ git status`",
                        ));
                }
            }
        }

        let mut stages = vec![StageTok::default()];
        let mut comment_at: Option<usize> = None;
        loop {
            // skip whitespace, comments and line continuations
            loop {
                match self.peek() {
                    Some(b' ') | Some(b'\t') | Some(b'\r') => self.pos += 1,
                    Some(b'\n') if capture => self.pos += 1,
                    Some(b'\\') if matches!(self.at(self.pos + 1), Some(b'\n'))
                        || (self.at(self.pos + 1) == Some(b'\r') && self.at(self.pos + 2) == Some(b'\n')) =>
                    {
                        self.pos += if self.at(self.pos + 1) == Some(b'\n') { 2 } else { 3 };
                    }
                    Some(b'#') => {
                        comment_at.get_or_insert(self.pos);
                        while let Some(c) = self.peek() {
                            if c == b'\n' {
                                break;
                            }
                            self.pos += 1;
                        }
                    }
                    _ => break,
                }
            }
            let ws = self.pos;
            let Some(c) = self.peek() else {
                if capture {
                    let e = self.error("unterminated `$(` command", start, start + 2);
                    return Err(match comment_at {
                        // `$(tool #tag)`: the comment ran to the end of the line and took the `)` with it
                        Some(at) => self.error("unterminated `$(` command", at, at + 1).hint(
                            "this `#` starts a comment that hides the rest of the line, including the closing `)`;\n\
                             to pass it as text, quote it: '#...'",
                        ),
                        None => e,
                    }
                    .with("incomplete", crate::value::Value::Bool(true)));
                }
                break;
            };
            match c {
                b'\n' => break,
                b')' => {
                    if capture {
                        self.pos += 1;
                        break;
                    } else if self.stack.last() == Some(&b'(') {
                        break;
                    }
                    return Err(self
                        .error("unexpected `)` in command", ws, ws + 1)
                        .hint("quote it to pass it literally: ')'"));
                }
                b'}' => {
                    if capture {
                        return Err(self.error("unexpected `}` in command", ws, ws + 1).hint("quote it to pass it literally: '}'"));
                    }
                    break;
                }
                b';' => {
                    if capture {
                        return Err(self
                            .error("`;` is not allowed inside `$(...)`", ws, ws + 1)
                            .hint("run one command (or one pipeline) per `$(...)`; quote ';' to pass it literally"));
                    }
                    break;
                }
                b'|' => {
                    if self.at(ws + 1) == Some(b'|') {
                        return Err(self.error("`||` is not supported in commands", ws, ws + 2).hint(
                            "commands fail fast by default. To handle a failure, use:\n\
                             let r = $?(cmd)   # then check r.ok / r.code\n\
                             try { $ cmd } catch e { ... }",
                        ));
                    }
                    if stages.last().unwrap().words.is_empty() {
                        return Err(self.error("missing command before `|`", ws, ws + 1));
                    }
                    self.pos += 1;
                    stages.push(StageTok::default());
                }
                b'&' if self.starts_with("&>>") || self.starts_with("&>") => {
                    let kind = if self.starts_with("&>>") { RedirKind::AllAppend } else { RedirKind::All };
                    self.pos += if kind == RedirKind::AllAppend { 3 } else { 2 };
                    let r = self.redirect(kind, ws, capture)?;
                    stages.last_mut().unwrap().redirs.push(r);
                }
                b'&' if self.at(ws + 1) == Some(b'&') => {
                    return Err(self.error("`&&` is not needed in commands", ws, ws + 2).hint(
                        "a failing command stops the script, so just put the next command on its own line:\n\
                         $ first\n\
                         $ second",
                    ));
                }
                b'&' if matches!(self.at(ws + 1), None | Some(b' ' | b'\t' | b'\n' | b'\r' | b')' | b'}')) => {
                    return Err(self
                        .error("`&` (background) is not supported in commands", ws, ws + 1)
                        .hint("start a background process with: let p = spawn([\"cmd\", \"arg\"])  # then wait(p) or kill(p)"));
                }
                b'<' => {
                    if self.starts_with("<<<") {
                        self.pos += 3;
                        let r = self.redirect(RedirKind::HereStr, ws, capture)?;
                        stages.last_mut().unwrap().redirs.push(r);
                    } else if self.starts_with("<<") {
                        return Err(self.error("heredocs (`<<`) are not supported", ws, ws + 2).hint(
                            "pass text on stdin with a here-string and a multi-line string:\n\
                             $ cmd <<< {text}\n\
                             $ cmd <<< \"\"\"\n    line one\n    line two\n    \"\"\"",
                        ));
                    } else {
                        self.pos += 1;
                        let r = self.redirect(RedirKind::In, ws, capture)?;
                        stages.last_mut().unwrap().redirs.push(r);
                    }
                }
                b'>' => {
                    let kind = if self.starts_with(">>") { RedirKind::Append } else { RedirKind::Out };
                    self.pos += if kind == RedirKind::Append { 2 } else { 1 };
                    if self.peek() == Some(b'&') {
                        return Err(self
                            .error("unsupported redirect", ws, self.pos + 1)
                            .hint("to print to stderr use eprint(...); supported redirects: < <<< > >> 2> 2>> 2>&1 &>"));
                    }
                    let r = self.redirect(kind, ws, capture)?;
                    stages.last_mut().unwrap().redirs.push(r);
                }
                b'1' | b'2' if self.at(ws + 1) == Some(b'>') => {
                    let fd = c;
                    self.pos += 2;
                    let append = self.peek() == Some(b'>');
                    if append {
                        self.pos += 1;
                    }
                    if self.peek() == Some(b'&') {
                        if fd == b'2' && !append && self.at(self.pos + 1) == Some(b'1') {
                            self.pos += 2;
                            let span = Span::new(ws, self.pos, self.src_id);
                            stages.last_mut().unwrap().redirs.push(Redir { kind: RedirKind::ErrToOut, target: None, span });
                            continue;
                        }
                        return Err(self
                            .error("unsupported redirect", ws, self.pos + 2)
                            .hint("to print to stderr use eprint(...); supported redirects: < <<< > >> 2> 2>> 2>&1 &>"));
                    }
                    let kind = match (fd, append) {
                        (b'1', false) => RedirKind::Out,
                        (b'1', true) => RedirKind::Append,
                        (_, false) => RedirKind::Err,
                        (_, true) => RedirKind::ErrAppend,
                    };
                    let r = self.redirect(kind, ws, capture)?;
                    stages.last_mut().unwrap().redirs.push(r);
                }
                _ => {
                    let w = self.word()?;
                    let stage = stages.last_mut().unwrap();
                    if stage.words.is_empty() {
                        if let Some((name, value)) = split_env_assignment(&w) {
                            stage.env.push((name, value));
                            continue;
                        }
                    }
                    stage.words.push(w);
                }
            }
        }
        for st in &stages {
            if st.words.is_empty() {
                let msg = if stages.len() > 1 { "missing command after `|`" } else { "expected a command after `$`" };
                return Err(self.error(msg, start, self.pos));
            }
        }
        self.push(Tok::Cmd(CmdTok { capture, check, stages }), start);
        Ok(())
    }

    fn redirect(&mut self, kind: RedirKind, start: usize, _capture: bool) -> LResult<Redir> {
        while matches!(self.peek(), Some(b' ') | Some(b'\t')) {
            self.pos += 1;
        }
        let w = self.word()?;
        if w.parts.is_empty() {
            return Err(self.error("expected a target after the redirect", start, self.pos));
        }
        Ok(Redir { kind, target: Some(w), span: Span::new(start, self.pos, self.src_id) })
    }

    /// Lex one command word: adjacent bare text, quoted strings and `{expr}` pieces.
    fn word(&mut self) -> LResult<Word> {
        let start = self.pos;
        let mut parts: Vec<WordPart> = Vec::new();
        let mut bare = String::new();
        loop {
            let Some(c) = self.peek() else { break };
            match c {
                b' ' | b'\t' | b'\r' | b'\n' | b'|' | b';' | b'<' | b'>' | b')' | b'}' => break,
                b'"' => {
                    if !bare.is_empty() {
                        parts.push(WordPart::Bare(std::mem::take(&mut bare)));
                    }
                    let p = self.string()?;
                    parts.push(WordPart::Str(p));
                }
                b'\'' => {
                    if !bare.is_empty() {
                        parts.push(WordPart::Bare(std::mem::take(&mut bare)));
                    }
                    let s = self.raw_string()?;
                    parts.push(WordPart::Lit(s));
                }
                b'{' => {
                    if !bare.is_empty() {
                        parts.push(WordPart::Bare(std::mem::take(&mut bare)));
                    }
                    let (part, next) = self.interp(self.pos + 1)?;
                    match part {
                        StrPart::Expr { start, end, spec: None } => parts.push(WordPart::Expr { start, end }),
                        other => parts.push(WordPart::Str(vec![other])),
                    }
                    self.pos = next;
                }
                b'(' => {
                    return Err(self
                        .error("unexpected `(` in command", self.pos, self.pos + 1)
                        .hint("quote it to pass it literally: '('"));
                }
                b'`' => {
                    return Err(self
                        .error("backticks are not Balm syntax", self.pos, self.pos + 1)
                        .hint("to use another command's output as an argument, write {$(other command)}"));
                }
                b'$' => {
                    let n = self.at(self.pos + 1);
                    if n.map(|c| is_ident_start(c) || c == b'{' || c == b'(').unwrap_or(false) {
                        let mut e = self.pos + 1;
                        while self.at(e).map(is_ident_char).unwrap_or(false) {
                            e += 1;
                        }
                        let name = &self.src[self.pos + 1..e];
                        let hint = if n == Some(b'(') {
                            "to use another command's output as an argument, write {$(other command)}".to_string()
                        } else if name.is_empty() {
                            "interpolate with braces: {name} for a variable, {env.NAME} for an environment variable".to_string()
                        } else {
                            format!(
                                "interpolate with braces: {{{name}}} for a variable, {{env.{name}}} for an environment variable\n\
                                 quote the word to pass a literal dollar sign: '${name}'"
                            )
                        };
                        return Err(self.error("`$` does not expand variables in Balm", self.pos, e.max(self.pos + 2)).hint(hint));
                    }
                    bare.push('$');
                    self.pos += 1;
                }
                _ => {
                    let n = utf8_len(c);
                    bare.push_str(&self.src[self.pos..self.pos + n]);
                    self.pos += n;
                }
            }
        }
        if !bare.is_empty() {
            parts.push(WordPart::Bare(bare));
        }
        Ok(Word { parts, span: Span::new(start, self.pos, self.src_id) })
    }
}

/// `NAME=value` before the command name sets an environment variable for that command.
fn split_env_assignment(w: &Word) -> Option<(String, Word)> {
    let WordPart::Bare(first) = w.parts.first()? else { return None };
    let eq = first.find('=')?;
    let name = &first[..eq];
    if !crate::value::is_ident(name) {
        return None;
    }
    let mut parts = Vec::new();
    let rest = &first[eq + 1..];
    if !rest.is_empty() {
        parts.push(WordPart::Bare(rest.to_string()));
    }
    parts.extend(w.parts[1..].iter().cloned());
    Some((name.to_string(), Word { parts, span: w.span }))
}

#[cfg(test)]
mod tests {
    use super::KEYWORDS;

    /// The grammar for editors (editors/tree-sitter-balm/grammar.js) keeps its own list of reserved words.
    #[test]
    fn editor_grammar_knows_every_keyword() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/editors/tree-sitter-balm/grammar.js");
        let Ok(text) = std::fs::read_to_string(path) else {
            return; // the editors folder is optional
        };
        let list = text
            .split("const KEYWORDS = [")
            .nth(1)
            .and_then(|rest| rest.split("];").next())
            .expect("grammar.js: `const KEYWORDS = [...]` not found");
        let mut theirs: Vec<&str> = list.split(',').map(|w| w.trim().trim_matches('\'')).filter(|w| !w.is_empty()).collect();
        let mut ours = KEYWORDS.to_vec();
        theirs.sort_unstable();
        ours.sort_unstable();
        assert_eq!(theirs, ours, "update KEYWORDS in editors/tree-sitter-balm/grammar.js, then run `tree-sitter generate --abi 14`");
    }
}
