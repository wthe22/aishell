//! A TOML reader: text -> Balm values. Tables become records and arrays lists. It reads
//! TOML 1.0 and what 1.1 adds (`\xHH` and `\e` in strings, inline tables over several lines
//! and with a comma after the last item, times without seconds).
//! Dates and times, for which Balm has no type, stay strings exactly as written.
//! Errors name the line: `line 3: the key `name` is already set`.

use crate::value::Value;
use indexmap::IndexMap;

enum Node {
    Val(Value),
    Table(Table),
    /// `[[name]]`: a list of tables, the last of which later `[name.x]` headers refer to.
    Tables(Vec<Table>),
}

#[derive(Default)]
struct Table {
    items: IndexMap<String, Node>,
    /// Written out with its own `[header]`, and so not to be written a second time.
    defined: bool,
}

impl Table {
    fn into_value(self) -> Value {
        let mut map = IndexMap::new();
        for (key, node) in self.items {
            let value = match node {
                Node::Val(v) => v,
                Node::Table(t) => t.into_value(),
                Node::Tables(ts) => Value::list(ts.into_iter().map(Table::into_value).collect()),
            };
            map.insert(key, value);
        }
        Value::record(map)
    }

    /// The table at `path` below this one, made on the way if it is not there yet.
    fn descend(&mut self, path: &[String]) -> Result<&mut Table, String> {
        let mut table = self;
        for key in path {
            let node = table.items.entry(key.clone()).or_insert_with(|| Node::Table(Table::default()));
            table = match node {
                Node::Table(t) => t,
                Node::Tables(ts) => ts.last_mut().expect("a list of tables is never empty"),
                Node::Val(_) => return Err(format!("`{}` is a value, not a table", key)),
            };
        }
        Ok(table)
    }

    fn set(&mut self, path: &[String], value: Value) -> Result<(), String> {
        let (last, parents) = path.split_last().expect("a key has at least one part");
        let table = self.descend(parents)?;
        if table.items.contains_key(last) {
            return Err(format!("the key `{}` is already set", path.join(".")));
        }
        table.items.insert(last.clone(), Node::Val(value));
        Ok(())
    }
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    line: usize,
}

type R<T> = Result<T, String>;

pub fn parse(text: &str) -> Result<Value, String> {
    let mut p = Parser { chars: text.replace("\r\n", "\n").chars().collect(), pos: 0, line: 1 };
    p.document().map_err(|msg| format!("line {}: {}", p.line, msg))
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn starts_with(&self, text: &str) -> bool {
        text.chars().enumerate().all(|(i, c)| self.chars.get(self.pos + i) == Some(&c))
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        if c == '\n' {
            self.line += 1;
        }
        Some(c)
    }

    fn eat(&mut self, text: &str) -> bool {
        if self.starts_with(text) {
            for _ in text.chars() {
                self.bump();
            }
            true
        } else {
            false
        }
    }

    fn expect(&mut self, text: &str, what: &str) -> R<()> {
        if self.eat(text) {
            Ok(())
        } else {
            Err(match self.peek() {
                Some('\n') | None => format!("expected {} before the end of the line", what),
                Some(c) => format!("expected {}, found `{}`", what, c),
            })
        }
    }

    /// Spaces and tabs.
    fn blanks(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t')) {
            self.pos += 1;
        }
    }

    fn comment(&mut self) {
        if self.peek() == Some('#') {
            while !matches!(self.peek(), Some('\n') | None) {
                self.pos += 1;
            }
        }
    }

    /// Everything that may stand between two items of a document or of an array.
    fn blank_lines(&mut self) {
        loop {
            self.blanks();
            self.comment();
            if self.peek() == Some('\n') {
                self.bump();
            } else {
                return;
            }
        }
    }

    fn end_of_line(&mut self) -> R<()> {
        self.blanks();
        self.comment();
        match self.peek() {
            None => Ok(()),
            Some('\n') => {
                self.bump();
                Ok(())
            }
            Some(c) => Err(format!("unexpected `{}` after the value (one `key = value` per line)", c)),
        }
    }

    fn document(&mut self) -> R<Value> {
        let mut root = Table::default();
        let mut current: Vec<String> = Vec::new();
        loop {
            self.blank_lines();
            if self.peek().is_none() {
                return Ok(root.into_value());
            }
            if self.eat("[[") {
                let path = self.key()?;
                self.expect("]]", "`]]`")?;
                let (last, parents) = path.split_last().expect("a key has at least one part");
                let parent = root.descend(parents)?;
                match parent.items.entry(last.clone()).or_insert_with(|| Node::Tables(Vec::new())) {
                    Node::Tables(tables) => tables.push(Table { defined: true, ..Table::default() }),
                    _ => return Err(format!("`{}` is already set, and not as a list of tables", path.join("."))),
                }
                current = path;
            } else if self.eat("[") {
                let path = self.key()?;
                self.expect("]", "`]`")?;
                let (last, parents) = path.split_last().expect("a key has at least one part");
                let parent = root.descend(parents)?;
                match parent.items.entry(last.clone()).or_insert_with(|| Node::Table(Table::default())) {
                    Node::Table(t) if !t.defined => t.defined = true,
                    Node::Table(_) => return Err(format!("the table [{}] is written twice", path.join("."))),
                    _ => return Err(format!("`{}` is already set, and not as a table", path.join("."))),
                }
                current = path;
            } else {
                let key = self.key()?;
                self.expect("=", "`=` after the key")?;
                self.blanks();
                let value = self.value()?;
                root.descend(&current)?.set(&key, value)?;
            }
            self.end_of_line()?;
        }
    }

    /// A key, possibly dotted: `name`, `a.b`, `"quoted key".x`.
    fn key(&mut self) -> R<Vec<String>> {
        let mut parts = Vec::new();
        loop {
            self.blanks();
            let part = match self.peek() {
                Some('"') => {
                    self.bump();
                    self.basic_string(false)?
                }
                Some('\'') => {
                    self.bump();
                    self.literal_string(false)?
                }
                _ => {
                    let start = self.pos;
                    while matches!(self.peek(), Some(c) if c.is_ascii_alphanumeric() || c == '_' || c == '-') {
                        self.pos += 1;
                    }
                    if start == self.pos {
                        return Err(match self.peek() {
                            Some('\n') | None => "expected a key".to_string(),
                            Some(c) => format!("expected a key, found `{}`", c),
                        });
                    }
                    self.chars[start..self.pos].iter().collect()
                }
            };
            parts.push(part);
            self.blanks();
            if !self.eat(".") {
                return Ok(parts);
            }
        }
    }

    fn value(&mut self) -> R<Value> {
        match self.peek() {
            Some('"') => {
                let multi = self.eat("\"\"\"");
                if !multi {
                    self.bump();
                }
                self.basic_string(multi).map(Value::str)
            }
            Some('\'') => {
                let multi = self.eat("'''");
                if !multi {
                    self.bump();
                }
                self.literal_string(multi).map(Value::str)
            }
            Some('[') => {
                self.bump();
                let mut items = Vec::new();
                loop {
                    self.blank_lines();
                    if self.eat("]") {
                        return Ok(Value::list(items));
                    }
                    items.push(self.value()?);
                    self.blank_lines();
                    if !self.eat(",") {
                        self.expect("]", "`,` or `]` in the array")?;
                        return Ok(Value::list(items));
                    }
                }
            }
            Some('{') => {
                self.bump();
                let mut table = Table::default();
                loop {
                    self.blank_lines();
                    if self.eat("}") {
                        return Ok(table.into_value());
                    }
                    let key = self.key()?;
                    self.expect("=", "`=` after the key")?;
                    self.blanks();
                    let value = self.value()?;
                    table.set(&key, value)?;
                    self.blank_lines();
                    if !self.eat(",") {
                        self.expect("}", "`,` or `}` in the inline table")?;
                        return Ok(table.into_value());
                    }
                }
            }
            Some('\n') | None => Err("expected a value".to_string()),
            _ => {
                let start = self.pos;
                while !matches!(self.peek(), Some(',' | ']' | '}' | '#' | '\n') | None) {
                    self.pos += 1;
                }
                let word: String = self.chars[start..self.pos].iter().collect();
                scalar(word.trim_end())
            }
        }
    }

    /// Up to two quotes may stand directly before the three that close a multi-line string:
    /// `""""a""""` is `"a"`. They are found after the first three, and belong to the text.
    fn quotes_before_the_end(&mut self, quote: char, mut text: String) -> R<String> {
        let mut more = 0;
        while self.peek() == Some(quote) {
            self.pos += 1;
            more += 1;
            text.push(quote);
        }
        if more > 2 {
            return Err(format!("too many {} at the end of the string (three close it, and at most two more belong to the text)", quote));
        }
        Ok(text)
    }

    /// After the opening quote(s) of a "basic" string, in which `\` escapes.
    fn basic_string(&mut self, multi: bool) -> R<String> {
        let mut out = String::new();
        if multi {
            self.eat("\n");
        }
        loop {
            if !multi && self.peek() == Some('\n') {
                return Err("the string is not closed on its line (use \"\"\"...\"\"\" for several lines)".to_string());
            }
            match self.bump() {
                None => return Err("the string is not closed".to_string()),
                Some('"') if !multi => return Ok(out),
                Some('"') if self.starts_with("\"\"") => {
                    self.pos += 2;
                    return self.quotes_before_the_end('"', out);
                }
                Some('\\') => match self.bump() {
                    Some('b') => out.push('\u{8}'),
                    Some('t') => out.push('\t'),
                    Some('n') => out.push('\n'),
                    Some('f') => out.push('\u{c}'),
                    Some('r') => out.push('\r'),
                    Some('e') => out.push('\u{1b}'),
                    Some('"') => out.push('"'),
                    Some('\\') => out.push('\\'),
                    Some(c @ ('x' | 'u' | 'U')) => {
                        let digits = match c {
                            'x' => 2,
                            'u' => 4,
                            _ => 8,
                        };
                        let hex: String = (0..digits).filter_map(|_| self.bump()).collect();
                        let code = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32);
                        out.push(code.ok_or_else(|| format!("`\\{}{}` is not a character", c, hex))?);
                    }
                    // a backslash at the end of a line joins the next line, without its indentation
                    Some(c @ (' ' | '\t' | '\n')) if multi => {
                        let mut seen_newline = c == '\n';
                        while let Some(next @ (' ' | '\t' | '\n')) = self.peek() {
                            seen_newline |= next == '\n';
                            self.bump();
                        }
                        if !seen_newline {
                            return Err("a `\\` followed by a space is not an escape".to_string());
                        }
                    }
                    Some(c) => return Err(format!("unknown escape `\\{}` (in '...' strings a backslash is just a backslash)", c)),
                    None => return Err("the string is not closed".to_string()),
                },
                Some(c) => out.push(c),
            }
        }
    }

    /// After the opening quote(s) of a 'literal' string, which has no escapes.
    fn literal_string(&mut self, multi: bool) -> R<String> {
        let mut out = String::new();
        if multi {
            self.eat("\n");
        }
        loop {
            if !multi && self.peek() == Some('\n') {
                return Err("the string is not closed on its line (use '''...''' for several lines)".to_string());
            }
            match self.bump() {
                None => return Err("the string is not closed".to_string()),
                Some('\'') if !multi => return Ok(out),
                Some('\'') if self.starts_with("''") => {
                    self.pos += 2;
                    return self.quotes_before_the_end('\'', out);
                }
                Some(c) => out.push(c),
            }
        }
    }
}

/// A value written without quotes or brackets: a bool, a number, or a date or time.
fn scalar(word: &str) -> R<Value> {
    match word {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        "inf" | "+inf" => return Ok(Value::Float(f64::INFINITY)),
        "-inf" => return Ok(Value::Float(f64::NEG_INFINITY)),
        "nan" | "+nan" | "-nan" => return Ok(Value::Float(f64::NAN)),
        "" => return Err("expected a value".to_string()),
        _ => {}
    }
    let digits = |from: usize, to: usize| word.len() >= to && word.as_bytes()[from..to].iter().all(u8::is_ascii_digit);
    let at = |i: usize| word.as_bytes().get(i).copied();
    // 1979-05-27, 1979-05-27T07:32:00Z, 07:32:00: kept as text
    if (digits(0, 4) && at(4) == Some(b'-') && digits(5, 7) && at(7) == Some(b'-') && digits(8, 10))
        || (digits(0, 2) && at(2) == Some(b':') && digits(3, 5))
    {
        return Ok(Value::str(word));
    }
    let bad = || format!("`{}` is not a value (text needs quotes: \"{}\")", word, word);
    let (sign, body) = match word.strip_prefix('-') {
        Some(rest) => (-1i64, rest),
        None => (1, word.strip_prefix('+').unwrap_or(word)),
    };
    let plain = body.replace('_', "");
    if body.is_empty() || body.starts_with('_') || body.ends_with('_') || body.contains("__") {
        return Err(bad());
    }
    for (prefix, radix) in [("0x", 16), ("0o", 8), ("0b", 2)] {
        if let Some(rest) = plain.strip_prefix(prefix) {
            if body.len() != word.len() {
                return Err(format!("`{}`: a number written with {} takes no sign", word, prefix));
            }
            return i64::from_str_radix(rest, radix).map(Value::Int).map_err(|_| bad());
        }
    }
    // 007 is an error in TOML, because it is more often a mistake than a number
    let whole = plain.split(['.', 'e', 'E']).next().unwrap_or("");
    let numeric = plain.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'.' | b'e' | b'E' | b'+' | b'-'));
    if numeric && whole.len() > 1 && whole.starts_with('0') {
        return Err(format!("`{}`: a number does not start with 0 (a version or a code is text: \"{}\")", word, word));
    }
    if plain.bytes().all(|b| b.is_ascii_digit()) {
        // with its sign, so that the smallest integer fits
        let signed = if sign < 0 { format!("-{}", plain) } else { plain };
        return signed.parse::<i64>().map(Value::Int).map_err(|_| format!("`{}` does not fit in a 64-bit integer", word));
    }
    // a digit on both sides of the point: `1.` and `.5` are not numbers
    let bytes = plain.as_bytes();
    let point_between_digits = (0..bytes.len())
        .filter(|&i| bytes[i] == b'.')
        .all(|i| i > 0 && bytes[i - 1].is_ascii_digit() && bytes.get(i + 1).is_some_and(u8::is_ascii_digit));
    if numeric && bytes[0].is_ascii_digit() && point_between_digits {
        if let Ok(f) = plain.parse::<f64>() {
            return Ok(Value::Float(sign as f64 * f));
        }
    }
    Err(bad())
}

#[cfg(test)]
mod tests {
    use super::parse;
    use crate::json::to_string;

    fn json(toml: &str) -> String {
        match parse(toml) {
            Ok(v) => to_string(&v, None).unwrap(),
            Err(e) => format!("error: {}", e),
        }
    }

    #[test]
    fn values() {
        assert_eq!(json("a = 1\nb = -2_000\nc = 0xff\nd = 0o17\ne = 0b101\nf = +7"), r#"{"a":1,"b":-2000,"c":255,"d":15,"e":5,"f":7}"#);
        assert_eq!(json("a = 1.5\nb = -2e3\nc = 6.02E+23\nd = 1_000.25"), r#"{"a":1.5,"b":-2000.0,"c":6.02e23,"d":1000.25}"#);
        assert_eq!(json("t = true\nf = false"), r#"{"t":true,"f":false}"#);
        assert_eq!(
            json("d = 1979-05-27\nt = 07:32:00\ndt = 1979-05-27T07:32:00Z\nsp = 1979-05-27 07:32:00.5-07:00 # note"),
            r#"{"d":"1979-05-27","t":"07:32:00","dt":"1979-05-27T07:32:00Z","sp":"1979-05-27 07:32:00.5-07:00"}"#
        );
        assert!(parse("x = inf\ny = -inf\nz = nan").is_ok());
        assert_eq!(json("a = -9223372036854775808\nb = 9223372036854775807\nc = 0\nd = -0\ne = 0.5\nf = 0e0"), r#"{"a":-9223372036854775808,"b":9223372036854775807,"c":0,"d":0,"e":0.5,"f":0.0}"#);
        assert_eq!(json("a = 9223372036854775808"), "error: line 1: `9223372036854775808` does not fit in a 64-bit integer");
        assert_eq!(json("v = 01"), "error: line 1: `01`: a number does not start with 0 (a version or a code is text: \"01\")");
        assert_eq!(json("v = 00.5"), "error: line 1: `00.5`: a number does not start with 0 (a version or a code is text: \"00.5\")");
        assert_eq!(json("v = -0x10"), "error: line 1: `-0x10`: a number written with 0x takes no sign");
        for bad in ["1.", ".5", "1.e5", "1e", "0x", "1_", "0b12"] {
            assert!(json(&format!("v = {}", bad)).contains("is not a value"), "{}", bad);
        }
    }

    #[test]
    fn strings() {
        assert_eq!(json(r#"a = "tab\there \"q\" \\ \u00e9 \U0001F600""#), r#"{"a":"tab\there \"q\" \\ é 😀"}"#);
        assert_eq!(json(r#"a = 'C:\dir\file "x"'"#), r#"{"a":"C:\\dir\\file \"x\""}"#);
        assert_eq!(json("a = \"\"\"\nfirst\nsecond \\\n    joined\"\"\""), r#"{"a":"first\nsecond joined"}"#);
        assert_eq!(json("a = '''\nraw \\n\n  kept'''\nb = ''''quoted''''"), r#"{"a":"raw \\n\n  kept","b":"'quoted'"}"#);
        assert_eq!(json("a = \"\"\"two \"\" inside\"\"\"\"\""), r#"{"a":"two \"\" inside\"\""}"#);
        assert_eq!(json("a = \"line\r\nb\""), "error: line 1: the string is not closed on its line (use \"\"\"...\"\"\" for several lines)");
        assert_eq!(json(r#"a = "\x41\e[0m""#), r#"{"a":"A\u001b[0m"}"#);
        assert_eq!(json("a = \"\"\"x\"\"\"\"\"\""), "error: line 1: too many \" at the end of the string (three close it, and at most two more belong to the text)");
        assert_eq!(json("a = '''x''''''"), "error: line 1: too many ' at the end of the string (three close it, and at most two more belong to the text)");
    }

    #[test]
    fn keys_and_tables() {
        assert_eq!(json("a.b.c = 1\na.d = 2\n\"odd key\".x = 3\n'q' = 4\n1234 = 5"), r#"{"a":{"b":{"c":1},"d":2},"odd key":{"x":3},"q":4,"1234":5}"#);
        assert_eq!(
            json("top = 1\n[package]\nname = \"balm\" # comment\n\n[dependencies.regex]\nversion = \"1\"\n[dependencies]\nindexmap = \"2\""),
            r#"{"top":1,"package":{"name":"balm"},"dependencies":{"regex":{"version":"1"},"indexmap":"2"}}"#
        );
        assert_eq!(
            json("[[bin]]\nname = \"a\"\n[bin.opts]\nfast = true\n[[bin]]\nname = \"b\"\n[[bin.files]]\npath = \"x\""),
            r#"{"bin":[{"name":"a","opts":{"fast":true}},{"name":"b","files":[{"path":"x"}]}]}"#
        );
        assert_eq!(
            json("list = [1, [2, 3], \"x\", # why\n  { a = 1, b.c = [true] },\n]\nempty = []\nt = {}"),
            r#"{"list":[1,[2,3],"x",{"a":1,"b":{"c":[true]}}],"empty":[],"t":{}}"#
        );
        assert_eq!(json("t = {\n  a = 1, # one\n  b = [2],\n}\nu = { c = 3, }\nv = 4"), r#"{"t":{"a":1,"b":[2]},"u":{"c":3},"v":4}"#);
        assert_eq!(json("t = { a = 1\nb = 2 }"), "error: line 2: expected `,` or `}` in the inline table, found `b`");
        assert_eq!(json(""), "{}");
        assert_eq!(json("# only a comment\n\n"), "{}");
    }

    #[test]
    fn errors_name_the_line() {
        assert_eq!(json("a = 1\na = 2"), "error: line 2: the key `a` is already set");
        assert_eq!(json("[t]\nx = 1\n[t]"), "error: line 3: the table [t] is written twice");
        assert_eq!(json("a = 1\n[a]"), "error: line 2: `a` is already set, and not as a table");
        assert_eq!(json("a = 1\na.b = 2"), "error: line 2: `a` is a value, not a table");
        assert_eq!(json("name = balm"), "error: line 1: `balm` is not a value (text needs quotes: \"balm\")");
        assert_eq!(json("a = 1 b = 2"), "error: line 1: `1 b = 2` is not a value (text needs quotes: \"1 b = 2\")");
        assert_eq!(json("a = \"x\" y"), "error: line 1: unexpected `y` after the value (one `key = value` per line)");
        assert_eq!(json("a ="), "error: line 1: expected a value");
        assert_eq!(json("= 1"), "error: line 1: expected a key, found `=`");
        assert_eq!(json("a = [1, 2"), "error: line 1: expected `,` or `]` in the array before the end of the line");
        assert_eq!(json("a = \"open"), "error: line 1: the string is not closed");
        assert_eq!(json("a = \"\\q\""), "error: line 1: unknown escape `\\q` (in '...' strings a backslash is just a backslash)");
        assert_eq!(json("x = 1\ny = 1__0"), "error: line 2: `1__0` is not a value (text needs quotes: \"1__0\")");
        assert_eq!(json("[a\nb = 1"), "error: line 1: expected `]` before the end of the line");
    }
}
