//! JSON parsing and serialization. Record key order is preserved both ways.

use crate::value::Value;
use indexmap::IndexMap;

struct P<'a> {
    b: &'a [u8],
    s: &'a str,
    pos: usize,
    depth: usize,
}

pub fn parse(src: &str) -> Result<Value, String> {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let mut p = P { b: src.as_bytes(), s: src, pos: 0, depth: 0 };
    p.ws();
    if p.pos >= p.b.len() {
        return Err("invalid JSON: the input is empty".to_string());
    }
    let v = p.value()?;
    p.ws();
    if p.pos < p.b.len() {
        return Err(p.err("unexpected extra content after the JSON value"));
    }
    Ok(v)
}

impl<'a> P<'a> {
    fn err(&self, msg: &str) -> String {
        let upto = &self.s[..self.pos.min(self.s.len())];
        let line = upto.matches('\n').count() + 1;
        let col = upto.rfind('\n').map(|i| self.pos - i).unwrap_or(self.pos + 1);
        format!("invalid JSON at line {}, column {}: {}", line, col, msg)
    }

    fn ws(&mut self) {
        while self.pos < self.b.len() && matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }

    fn value(&mut self) -> Result<Value, String> {
        self.depth += 1;
        if self.depth > 512 {
            return Err(self.err("nesting is too deep"));
        }
        let c = *self.b.get(self.pos).ok_or_else(|| self.err("unexpected end of input"))?;
        let v = match c {
            b'{' => {
                self.pos += 1;
                let mut m = IndexMap::new();
                self.ws();
                if self.b.get(self.pos) == Some(&b'}') {
                    self.pos += 1;
                } else {
                    loop {
                        self.ws();
                        if self.b.get(self.pos) != Some(&b'"') {
                            return Err(self.err("expected a string key"));
                        }
                        let k = self.string()?;
                        self.ws();
                        if self.b.get(self.pos) != Some(&b':') {
                            return Err(self.err("expected `:` after the key"));
                        }
                        self.pos += 1;
                        self.ws();
                        let v = self.value()?;
                        m.insert(k, v);
                        self.ws();
                        match self.b.get(self.pos) {
                            Some(b',') => self.pos += 1,
                            Some(b'}') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return Err(self.err("expected `,` or `}`")),
                        }
                    }
                }
                Value::record(m)
            }
            b'[' => {
                self.pos += 1;
                let mut v = Vec::new();
                self.ws();
                if self.b.get(self.pos) == Some(&b']') {
                    self.pos += 1;
                } else {
                    loop {
                        self.ws();
                        v.push(self.value()?);
                        self.ws();
                        match self.b.get(self.pos) {
                            Some(b',') => self.pos += 1,
                            Some(b']') => {
                                self.pos += 1;
                                break;
                            }
                            _ => return Err(self.err("expected `,` or `]`")),
                        }
                    }
                }
                Value::list(v)
            }
            b'"' => Value::str(self.string()?),
            b't' => self.lit("true", Value::Bool(true))?,
            b'f' => self.lit("false", Value::Bool(false))?,
            b'n' => self.lit("null", Value::Null)?,
            b'-' | b'0'..=b'9' => self.number()?,
            _ => return Err(self.err("unexpected character")),
        };
        self.depth -= 1;
        Ok(v)
    }

    fn lit(&mut self, word: &str, v: Value) -> Result<Value, String> {
        if self.s[self.pos..].starts_with(word) {
            self.pos += word.len();
            Ok(v)
        } else {
            Err(self.err("unexpected token"))
        }
    }

    fn number(&mut self) -> Result<Value, String> {
        let start = self.pos;
        if self.b[self.pos] == b'-' {
            self.pos += 1;
        }
        let mut float = false;
        while self.pos < self.b.len() {
            match self.b[self.pos] {
                b'0'..=b'9' => {}
                b'.' | b'e' | b'E' | b'+' | b'-' => float = true,
                _ => break,
            }
            self.pos += 1;
        }
        let text = &self.s[start..self.pos];
        if !float {
            if let Ok(i) = text.parse::<i64>() {
                return Ok(Value::Int(i));
            }
        }
        text.parse::<f64>().map(Value::Float).map_err(|_| self.err("invalid number"))
    }

    fn hex4(&mut self) -> Result<u32, String> {
        let h = self.s.get(self.pos..self.pos + 4).ok_or_else(|| self.err("invalid \\u escape"))?;
        let v = u32::from_str_radix(h, 16).map_err(|_| self.err("invalid \\u escape"))?;
        self.pos += 4;
        Ok(v)
    }

    fn string(&mut self) -> Result<String, String> {
        self.pos += 1;
        let mut out = String::new();
        let mut seg = self.pos;
        loop {
            let c = *self.b.get(self.pos).ok_or_else(|| self.err("unterminated string"))?;
            match c {
                b'"' => {
                    out.push_str(&self.s[seg..self.pos]);
                    self.pos += 1;
                    return Ok(out);
                }
                b'\\' => {
                    out.push_str(&self.s[seg..self.pos]);
                    self.pos += 1;
                    let e = *self.b.get(self.pos).ok_or_else(|| self.err("unterminated string"))?;
                    self.pos += 1;
                    match e {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{8}'),
                        b'f' => out.push('\u{c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let mut cp = self.hex4()?;
                            if (0xD800..0xDC00).contains(&cp) && self.s[self.pos..].starts_with("\\u") {
                                self.pos += 2;
                                let lo = self.hex4()?;
                                if (0xDC00..0xE000).contains(&lo) {
                                    cp = 0x10000 + ((cp - 0xD800) << 10) + (lo - 0xDC00);
                                }
                            }
                            out.push(char::from_u32(cp).unwrap_or('\u{fffd}'));
                        }
                        _ => return Err(self.err("invalid escape")),
                    }
                    seg = self.pos;
                }
                0..=0x1f => return Err(self.err("control character in string (use \\n, \\t, ...)")),
                _ => self.pos += 1,
            }
        }
    }
}

/// How JSON text is written: pretty-printed with this many spaces, and with everything
/// outside ASCII as `\uXXXX` (what Python's json.dump does unless told otherwise).
#[derive(Clone, Copy, Default)]
pub struct Style {
    pub indent: Option<usize>,
    pub ascii: bool,
}

fn write_str(s: &str, ascii: bool, out: &mut String) {
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c if ascii && (c as u32) >= 0x7f => {
                // beyond the first 65,536 characters: as two halves, the way JSON has it
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    out.push_str(&format!("\\u{:04x}", unit));
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

fn write(v: &Value, style: Style, level: usize, out: &mut String) -> Result<(), String> {
    let indent = style.indent;
    if level > 512 {
        return Err("cannot convert to JSON: nesting is too deep (is the value cyclic?)".to_string());
    }
    let nl = |out: &mut String, lvl: usize| {
        if let Some(n) = indent {
            out.push('\n');
            out.push_str(&" ".repeat(n * lvl));
        }
    };
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Int(i) => out.push_str(&i.to_string()),
        Value::Float(f) => {
            if !f.is_finite() {
                return Err(format!("cannot convert {} to JSON", crate::value::fmt_float(*f)));
            }
            out.push_str(&crate::value::fmt_float(*f));
        }
        Value::Str(s) => write_str(s, style.ascii, out),
        Value::List(l) => {
            let l = l.try_borrow().map_err(|_| "cannot convert a list to JSON while it is being modified".to_string())?;
            if l.is_empty() {
                out.push_str("[]");
                return Ok(());
            }
            out.push('[');
            for (i, x) in l.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                nl(out, level + 1);
                write(x, style, level + 1, out)?;
            }
            nl(out, level);
            out.push(']');
        }
        Value::Record(r) => {
            let r = r.try_borrow().map_err(|_| "cannot convert a record to JSON while it is being modified".to_string())?;
            if r.is_empty() {
                out.push_str("{}");
                return Ok(());
            }
            out.push('{');
            for (i, (k, x)) in r.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                nl(out, level + 1);
                write_str(k, style.ascii, out);
                out.push(':');
                if indent.is_some() {
                    out.push(' ');
                }
                write(x, style, level + 1, out)?;
            }
            nl(out, level);
            out.push('}');
        }
        other => return Err(format!("cannot convert a {} to JSON", other.type_name())),
    }
    Ok(())
}

pub fn to_string(v: &Value, indent: Option<usize>) -> Result<String, String> {
    to_string_as(v, Style { indent, ascii: false })
}

pub fn to_string_as(v: &Value, style: Style) -> Result<String, String> {
    let mut out = String::new();
    write(v, style, 0, &mut out)?;
    Ok(out)
}
