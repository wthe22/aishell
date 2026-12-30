//! Reading the cells of an .xlsx workbook (a zip archive of XML parts).
//!
//! What a script gets is what the sheet shows, cell by cell: text as str, numbers as int or
//! float, dates as ISO text, an empty cell as null. Formulas give the value Excel last
//! calculated. Nothing here writes.

use crate::value::Value;
use crate::zip::{self, Entry};
use chrono::{Duration, NaiveDate};
use indexmap::IndexMap;
use std::collections::HashMap;

// ------------------------------------------------------------------ a small XML reader

enum Ev<'a> {
    Open { name: &'a str, attrs: &'a str, empty: bool },
    Close(&'a str),
    /// Text between tags; `raw` when it came from a CDATA section (nothing to decode).
    Text { text: &'a str, raw: bool },
}

struct Xml<'a> {
    s: &'a str,
    pos: usize,
}

/// `x:row` -> `row`
fn local(name: &str) -> &str {
    name.rsplit(':').next().unwrap_or(name)
}

impl<'a> Iterator for Xml<'a> {
    type Item = Ev<'a>;

    fn next(&mut self) -> Option<Ev<'a>> {
        loop {
            let rest = &self.s[self.pos..];
            if rest.is_empty() {
                return None;
            }
            if !rest.starts_with('<') {
                let end = rest.find('<').unwrap_or(rest.len());
                self.pos += end;
                return Some(Ev::Text { text: &rest[..end], raw: false });
            }
            let skip_to = |close: &str| rest.find(close).map(|i| i + close.len()).unwrap_or(rest.len());
            if rest.starts_with("<![CDATA[") {
                let end = rest.find("]]>").unwrap_or(rest.len());
                self.pos += (end + 3).min(rest.len());
                return Some(Ev::Text { text: &rest[9..end], raw: true });
            }
            if rest.starts_with("<?") {
                self.pos += skip_to("?>");
                continue;
            }
            if rest.starts_with("<!--") {
                self.pos += skip_to("-->");
                continue;
            }
            if rest.starts_with("<!") {
                self.pos += skip_to(">");
                continue;
            }
            // a tag ends at the first `>` outside a quoted attribute value
            let mut quote = None;
            let mut end = rest.len();
            for (i, c) in rest.char_indices().skip(1) {
                match (quote, c) {
                    (None, '"' | '\'') => quote = Some(c),
                    (Some(q), c) if c == q => quote = None,
                    (None, '>') => {
                        end = i;
                        break;
                    }
                    _ => {}
                }
            }
            self.pos += (end + 1).min(rest.len());
            let inner = &rest[1..end];
            if let Some(name) = inner.strip_prefix('/') {
                return Some(Ev::Close(local(name.trim())));
            }
            let (inner, empty) = match inner.strip_suffix('/') {
                Some(i) => (i, true),
                None => (inner, false),
            };
            let cut = inner.find(|c: char| c.is_whitespace()).unwrap_or(inner.len());
            return Some(Ev::Open { name: local(&inner[..cut]), attrs: &inner[cut..], empty });
        }
    }
}

fn xml(s: &str) -> Xml<'_> {
    Xml { s, pos: 0 }
}

/// The value of one attribute, by its full name as written (`r:id`), decoded.
fn attr(attrs: &str, want: &str) -> Option<String> {
    let mut rest = attrs;
    loop {
        rest = rest.trim_start();
        let eq = rest.find('=')?;
        let name = rest[..eq].trim();
        let after = rest[eq + 1..].trim_start();
        let q = after.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let end = after[1..].find(q)?;
        if name == want {
            return Some(decode(&after[1..1 + end]));
        }
        rest = &after[end + 2..];
    }
}

/// The characters a piece of text stands for: a line end written as CR LF is one `\n`, as XML
/// reads it (a real CR comes as `_x000D_`), and `&amp;` and its kind are decoded unless `raw`.
fn chars_of(text: &str, raw: bool) -> String {
    let text = if text.contains('\r') { std::borrow::Cow::Owned(text.replace("\r\n", "\n").replace('\r', "\n")) } else { std::borrow::Cow::Borrowed(text) };
    if raw {
        text.into_owned()
    } else {
        decode(&text)
    }
}

/// `&amp;` and its kind.
fn decode(text: &str) -> String {
    if !text.contains('&') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i..];
        let Some(end) = rest.find(';').filter(|e| *e <= 10) else {
            out.push('&');
            rest = &rest[1..];
            continue;
        };
        let name = &rest[1..end];
        let ch = match name {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ => name
                .strip_prefix("#x")
                .or_else(|| name.strip_prefix("#X"))
                .map(|h| u32::from_str_radix(h, 16))
                .or_else(|| name.strip_prefix('#').map(|d| d.parse::<u32>()))
                .and_then(|n| n.ok())
                .and_then(char::from_u32),
        };
        match ch {
            Some(c) => {
                out.push(c);
                rest = &rest[end + 1..];
            }
            None => {
                out.push('&');
                rest = &rest[1..];
            }
        }
    }
    out.push_str(rest);
    out
}

/// Excel writes a character XML cannot hold as `_x000D_`.
fn unescape_excel(text: String) -> String {
    if !text.contains("_x") {
        return text;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    while let Some(i) = rest.find("_x") {
        out.push_str(&rest[..i]);
        let code = rest.get(i + 2..i + 6).filter(|h| h.bytes().all(|b| b.is_ascii_hexdigit()) && rest[i + 6..].starts_with('_'));
        match code.and_then(|h| u32::from_str_radix(h, 16).ok()).and_then(char::from_u32) {
            Some(c) => {
                out.push(c);
                rest = &rest[i + 7..];
            }
            None => {
                out.push_str("_x");
                rest = &rest[i + 2..];
            }
        }
    }
    out.push_str(rest);
    out
}

// ------------------------------------------------------------------ the parts of a workbook

fn part(data: &[u8], entries: &[Entry], name: &str) -> Result<Option<String>, String> {
    let Some(e) = entries.iter().find(|e| e.name.eq_ignore_ascii_case(name)) else { return Ok(None) };
    let bytes = zip::extract(data, e)?;
    Ok(Some(String::from_utf8_lossy(bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&bytes)).into_owned()))
}

/// The text of a string item: every `<t>` in it, except the phonetic guide (`<rPh>`).
/// Reads up to the closing tag `until`.
fn item_text<'a>(events: &mut Xml<'a>, until: &str) -> String {
    let (mut out, mut in_t, mut guide) = (String::new(), false, false);
    for ev in events.by_ref() {
        match ev {
            Ev::Open { name: "t", empty: false, .. } => in_t = true,
            Ev::Open { name: "rPh", empty: false, .. } => guide = true,
            Ev::Close("t") => in_t = false,
            Ev::Close("rPh") => guide = false,
            Ev::Close(name) if name == until => break,
            Ev::Text { text, raw } if in_t && !guide => out.push_str(&chars_of(text, raw)),
            _ => {}
        }
    }
    unescape_excel(out)
}

fn shared_strings(text: &str) -> Vec<Value> {
    let mut out = Vec::new();
    let mut events = xml(text);
    while let Some(ev) = events.next() {
        match ev {
            Ev::Open { name: "si", empty: false, .. } => out.push(Value::str(item_text(&mut events, "si"))),
            Ev::Open { name: "si", empty: true, .. } => out.push(Value::str("")),
            _ => {}
        }
    }
    out
}

/// How a number cell is shown, as far as a script cares.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Shown {
    Number,
    Date,
    Time,
    DateTime,
}

/// What a number format shows: a date, a time, or the number itself.
fn shown(id: u32, code: Option<&str>) -> Shown {
    let Some(code) = code else {
        return match id {
            14..=17 | 27..=36 | 50..=58 => Shown::Date,
            18..=21 | 45..=47 => Shown::Time,
            22 => Shown::DateTime,
            _ => Shown::Number,
        };
    };
    // letters that are text ("..." and \x) or a condition, colour or currency ([...]) say nothing
    let mut letters = String::new();
    let mut chars = code.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => {
                for q in chars.by_ref() {
                    if q == '"' {
                        break;
                    }
                }
            }
            '[' => {
                for q in chars.by_ref() {
                    if q == ']' {
                        break;
                    }
                }
            }
            '\\' | '_' | '*' => {
                chars.next();
            }
            c => letters.push(c.to_ascii_lowercase()),
        }
    }
    if letters.contains("general") {
        return Shown::Number;
    }
    let date = letters.contains('y') || letters.contains('d');
    let time = letters.contains('h') || letters.contains('s');
    match (date, time) {
        (true, true) => Shown::DateTime,
        (true, false) => Shown::Date,
        (false, true) => Shown::Time,
        (false, false) if letters.contains('m') => Shown::Date,
        _ => Shown::Number,
    }
}

/// For each cell style (the `s` of a cell), what its number format shows.
fn styles(text: &str) -> Vec<Shown> {
    let mut codes: HashMap<u32, String> = HashMap::new();
    let mut ids = Vec::new();
    let mut in_cells = false;
    for ev in xml(text) {
        match ev {
            Ev::Open { name: "numFmt", attrs, .. } => {
                if let (Some(id), Some(code)) = (attr(attrs, "numFmtId").and_then(|i| i.parse().ok()), attr(attrs, "formatCode")) {
                    codes.insert(id, code);
                }
            }
            Ev::Open { name: "cellXfs", empty: false, .. } => in_cells = true,
            Ev::Close("cellXfs") => in_cells = false,
            Ev::Open { name: "xf", attrs, .. } if in_cells => ids.push(attr(attrs, "numFmtId").and_then(|i| i.parse::<u32>().ok()).unwrap_or(0)),
            _ => {}
        }
    }
    ids.into_iter().map(|id| shown(id, codes.get(&id).map(|c| c.as_str()))).collect()
}

/// A serial day number as ISO text.
fn date_text(serial: f64, how: Shown, from_1904: bool) -> Option<String> {
    if !serial.is_finite() || serial.abs() > 3_000_000.0 {
        return None;
    }
    let mut days = serial.floor() as i64;
    let mut secs = ((serial - serial.floor()) * 86400.0).round() as i64;
    if secs >= 86400 {
        days += 1;
        secs = 0;
    }
    let clock = format!("{:02}:{:02}:{:02}", secs / 3600, secs % 3600 / 60, secs % 60);
    if how == Shown::Time {
        return Some(clock);
    }
    let day = if from_1904 {
        NaiveDate::from_ymd_opt(1904, 1, 1)? + Duration::days(days)
    } else {
        // Day 60 is 1900-02-29, which never was: the days before it count from one day later.
        NaiveDate::from_ymd_opt(1899, 12, 30)? + Duration::days(if days < 60 { days + 1 } else { days })
    };
    Some(match how {
        Shown::Date => day.format("%Y-%m-%d").to_string(),
        _ => format!("{} {}", day.format("%Y-%m-%d"), clock),
    })
}

fn number(text: &str) -> Value {
    let text = text.trim();
    if let Ok(n) = text.parse::<i64>() {
        return Value::Int(n);
    }
    match text.parse::<f64>() {
        Ok(f) => Value::Float(f),
        Err(_) => Value::str(text),
    }
}

/// `BC12` -> (column 54, row 11), both counted from 0.
fn cell_at(reference: &str) -> Option<(usize, usize)> {
    let letters = reference.bytes().take_while(|b| b.is_ascii_alphabetic()).count();
    let col = reference[..letters].bytes().fold(0usize, |n, b| n * 26 + (b.to_ascii_uppercase() - b'A') as usize + 1);
    let row: usize = reference[letters..].parse().ok()?;
    if col == 0 || row == 0 || col > 16_384 || row > 1_048_576 {
        return None;
    }
    Some((col - 1, row - 1))
}

struct Book<'a> {
    strings: &'a [Value],
    styles: &'a [Shown],
    from_1904: bool,
}

/// The rows of one sheet: row i of the result is row i + 1 of the sheet.
fn sheet(text: &str, book: &Book) -> Result<Vec<Value>, String> {
    let mut rows: Vec<Vec<Value>> = Vec::new();
    let (mut row, mut col) = (0usize, 0usize);
    let (mut next_row, mut next_col) = (0usize, 0usize);
    let (mut kind, mut style) = (String::new(), 0usize);
    let mut value: Option<Value> = None;
    let mut in_v = false;
    let mut v = String::new();
    let mut events = xml(text);
    while let Some(ev) = events.next() {
        match ev {
            Ev::Open { name: "row", attrs, .. } => {
                row = match attr(attrs, "r") {
                    Some(r) => r.parse::<usize>().ok().filter(|n| (1..=1_048_576).contains(n)).ok_or("a row has a number no sheet can have")? - 1,
                    None => next_row,
                };
                next_row = row + 1;
                next_col = 0;
            }
            Ev::Open { name: "c", attrs, empty } => {
                col = match attr(attrs, "r") {
                    Some(r) => {
                        let (c, r) = cell_at(&r).ok_or_else(|| format!("a cell has the name '{}', which no sheet can have", r))?;
                        row = r;
                        c
                    }
                    None => next_col,
                };
                next_col = col + 1;
                kind = attr(attrs, "t").unwrap_or_default();
                style = attr(attrs, "s").and_then(|s| s.parse().ok()).unwrap_or(0);
                value = None;
                if empty {
                    continue;
                }
            }
            Ev::Open { name: "v", empty: false, .. } => {
                in_v = true;
                v.clear();
            }
            Ev::Text { text, raw } if in_v => v.push_str(&chars_of(text, raw)),
            Ev::Close("v") => {
                in_v = false;
                value = Some(match kind.as_str() {
                    "s" => v.trim().parse::<usize>().ok().and_then(|i| book.strings.get(i)).cloned().ok_or("a cell names a text the workbook does not have")?,
                    "b" => Value::Bool(v.trim() == "1"),
                    "str" | "e" | "d" | "inlineStr" => Value::str(unescape_excel(std::mem::take(&mut v))),
                    _ => match (number(&v), book.styles.get(style).copied().unwrap_or(Shown::Number)) {
                        (n, Shown::Number) => n,
                        (Value::Str(s), _) => Value::Str(s),
                        (n, how) => {
                            let serial = match &n {
                                Value::Int(i) => *i as f64,
                                Value::Float(f) => *f,
                                _ => 0.0,
                            };
                            date_text(serial, how, book.from_1904).map(Value::str).unwrap_or(n)
                        }
                    },
                });
            }
            Ev::Open { name: "is", empty: false, .. } => value = Some(Value::str(item_text(&mut events, "is"))),
            Ev::Close("c") => {
                if let Some(value) = value.take() {
                    if rows.len() <= row {
                        rows.resize_with(row + 1, Vec::new);
                    }
                    let cells = &mut rows[row];
                    if cells.len() <= col {
                        cells.resize(col + 1, Value::Null);
                    }
                    cells[col] = value;
                }
            }
            _ => {}
        }
    }
    // a rectangle: every row as wide as the widest
    let width = rows.iter().map(|r| r.len()).max().unwrap_or(0);
    Ok(rows
        .into_iter()
        .map(|mut r| {
            r.resize(width, Value::Null);
            Value::list(r)
        })
        .collect())
}

/// Every sheet of a workbook, in the order of its tabs: name -> rows.
pub fn read(data: &[u8]) -> Result<IndexMap<String, Value>, String> {
    let entries = zip::entries(data)?;
    let not_a_workbook = || "it is not an .xlsx workbook (an .xls file of old Excel must be saved as .xlsx first)".to_string();
    let workbook = part(data, &entries, "xl/workbook.xml")?.ok_or_else(not_a_workbook)?;
    let rels = part(data, &entries, "xl/_rels/workbook.xml.rels")?.ok_or_else(not_a_workbook)?;
    let strings = part(data, &entries, "xl/sharedStrings.xml")?.map(|t| shared_strings(&t)).unwrap_or_default();
    let styles = part(data, &entries, "xl/styles.xml")?.map(|t| styles(&t)).unwrap_or_default();

    let mut targets: HashMap<String, String> = HashMap::new();
    for ev in xml(&rels) {
        if let Ev::Open { name: "Relationship", attrs, .. } = ev {
            if let (Some(id), Some(target)) = (attr(attrs, "Id"), attr(attrs, "Target")) {
                let path = match target.strip_prefix('/') {
                    Some(absolute) => absolute.to_string(),
                    None => format!("xl/{}", target),
                };
                targets.insert(id, path);
            }
        }
    }
    let mut from_1904 = false;
    let mut sheets: Vec<(String, String)> = Vec::new();
    for ev in xml(&workbook) {
        match ev {
            Ev::Open { name: "workbookPr", attrs, .. } => from_1904 = matches!(attr(attrs, "date1904").as_deref(), Some("1" | "true")),
            Ev::Open { name: "sheet", attrs, .. } => {
                let name = attr(attrs, "name").unwrap_or_default();
                // the link to the sheet's file is `r:id`, whatever prefix the writer chose for `r`
                let link = attr(attrs, "r:id").or_else(|| {
                    let at = attrs.find(":id=")?;
                    let start = attrs[..at].rfind(char::is_whitespace).map(|i| i + 1).unwrap_or(0);
                    attr(attrs, &attrs[start..at + 3])
                });
                if let Some(path) = link.and_then(|id| targets.get(&id).cloned()) {
                    sheets.push((name, path));
                }
            }
            _ => {}
        }
    }
    let book = Book { strings: &strings, styles: &styles, from_1904 };
    let mut out = IndexMap::new();
    for (name, path) in sheets {
        // a chart on a tab of its own has no cells
        let Some(text) = part(data, &entries, &path)? else { continue };
        if path.contains("chartsheets/") {
            continue;
        }
        let rows = sheet(&text, &book).map_err(|m| format!("sheet '{}': {}", name, m))?;
        out.insert(name, Value::list(rows));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn book(sheet_xml: &str) -> Vec<u8> {
        let workbook = r#"<?xml version="1.0"?><workbook xmlns:rel="x"><sheets><sheet name="Orders &amp; more" sheetId="1" rel:id="rId1"/></sheets></workbook>"#;
        let rels = r#"<Relationships><Relationship Id="rId1" Type="t" Target="worksheets/sheet1.xml"/></Relationships>"#;
        let strings = r#"<sst><si><t>name</t></si><si><r><t>two </t></r><r><t xml:space="preserve">parts</t></r><rPh><t>guide</t></rPh></si><si><t>a &lt; b_x000A_c[CR LF]d_x000D_</t></si></sst>"#.replace("[CR LF]", "\r\n");
        let styles = r##"<styleSheet><numFmts><numFmt numFmtId="164" formatCode="yyyy\-mm\-dd\ hh:mm"/><numFmt numFmtId="165" formatCode="#,##0.00 &quot;days&quot;"/></numFmts><cellStyleXfs><xf numFmtId="14"/></cellStyleXfs><cellXfs><xf numFmtId="0"/><xf numFmtId="14"/><xf numFmtId="164"/><xf numFmtId="165"/><xf numFmtId="20"/></cellXfs></styleSheet>"##;
        crate::zip::tests::archive(&[
            ("xl/workbook.xml", workbook.as_bytes()),
            ("xl/_rels/workbook.xml.rels", rels.as_bytes()),
            ("xl/sharedStrings.xml", strings.as_bytes()),
            ("xl/styles.xml", styles.as_bytes()),
            ("xl/worksheets/sheet1.xml", sheet_xml.as_bytes()),
        ])
    }

    fn rows(sheet_xml: &str) -> String {
        let sheets = read(&book(sheet_xml)).unwrap();
        assert_eq!(sheets.keys().collect::<Vec<_>>(), ["Orders & more"]);
        sheets[0].repr()
    }

    #[test]
    fn cells_come_as_what_they_show() {
        let xml = r#"<worksheet><sheetData>
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="D1" t="s"><v>2</v></c></row>
            <row r="3"><c r="A3"><v>42</v></c><c r="B3"><v>1.5</v></c><c r="C3" t="b"><v>1</v></c><c r="D3" t="inlineStr"><is><t>in line</t></is></c></row>
            <row r="4"><c r="A4" s="1"><v>46023</v></c><c r="B4" s="2"><v>46023.75</v></c><c r="C4" s="3"><v>3</v></c><c r="D4" s="4"><v>0.5</v></c></row>
            <row r="5"><c r="A5" t="str"><f>A3&amp;"x"</f><v>42x</v></c><c r="B5" t="e"><v>#N/A</v></c><c r="C5" s="1"/></row>
        </sheetData></worksheet>"#;
        assert_eq!(
            rows(xml),
            r##"[["name", "two parts", null, "a < b\nc\nd\r"], [null, null, null, null], [42, 1.5, true, "in line"], ["2026-01-01", "2026-01-01 18:00:00", 3, "12:00:00"], ["42x", "#N/A", null, null]]"##
        );
    }

    #[test]
    fn cells_without_a_name_follow_each_other() {
        assert_eq!(rows("<worksheet><sheetData><row><c><v>1</v></c><c><v>2</v></c></row><row><c><v>3</v></c></row></sheetData></worksheet>"), "[[1, 2], [3, null]]");
        assert_eq!(rows("<worksheet><sheetData/></worksheet>"), "[]");
    }

    #[test]
    fn what_is_not_a_workbook_says_so() {
        let zip = crate::zip::tests::archive(&[("a.txt", b"x")]);
        assert!(read(&zip).err().unwrap().contains("not an .xlsx workbook"));
        assert!(read(b"hello").err().unwrap().contains("not a zip archive"));
    }

    #[test]
    fn formats_that_show_a_date() {
        assert_eq!(shown(164, Some("dd/mm/yyyy")), Shown::Date);
        assert_eq!(shown(164, Some("[$-409]h:mm AM/PM")), Shown::Time);
        assert_eq!(shown(164, Some("m/d/yy h:mm")), Shown::DateTime);
        assert_eq!(shown(164, Some("#,##0.00")), Shown::Number);
        assert_eq!(shown(164, Some("0.00E+00")), Shown::Number);
        assert_eq!(shown(164, Some("[Red]0.0 \"md\"")), Shown::Number);
        assert_eq!(shown(164, Some("General")), Shown::Number);
        assert_eq!(shown(9, None), Shown::Number);
        assert_eq!(date_text(1.0, Shown::Date, false).as_deref(), Some("1900-01-01"));
        assert_eq!(date_text(61.0, Shown::Date, false).as_deref(), Some("1900-03-01"));
        assert_eq!(date_text(0.0, Shown::Date, true).as_deref(), Some("1904-01-01"));
    }
}
