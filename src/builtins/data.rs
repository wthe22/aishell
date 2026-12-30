//! Data formats and encodings: JSON, TOML, CSV, base64, hashes, URL encoding, UUIDs.

use super::{Args, Builtin};
use crate::error::{io_err, BalmError, Ctl, Res};
use crate::reg;
use crate::value::Value;
use indexmap::IndexMap;

fn json_err(a: &Args, m: String) -> Ctl {
    BalmError::new(format!("{}(): {}", a.name, m)).kind("json").into()
}

fn indent_arg(a: &Args, i: usize) -> Res<Option<usize>> {
    Ok(a.opt_int(i)?.filter(|n| *n > 0).map(|n| n.min(16) as usize))
}

/// The arguments of to_json and write_json after the value: an indent, options, or both.
/// `indent`: what applies when none is given.
fn json_style(a: &Args, first: usize, indent: Option<usize>) -> Res<crate::json::Style> {
    let options_first = matches!(a.get(first), Value::Record(_));
    let indent = if a.has(first) && !options_first { indent_arg(a, first)? } else { indent };
    let o = a.opts(if options_first { first } else { first + 1 }, &["ascii"])?;
    Ok(crate::json::Style { indent, ascii: o.bool("ascii", false)? })
}

// ---------------------------------------------------------------- base64

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(B64[(n >> 18) as usize & 63] as char);
        out.push(B64[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { B64[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { B64[n as usize & 63] as char } else { '=' });
    }
    out
}

pub fn base64_decode(text: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut acc = 0u32;
    let mut bits = 0;
    for c in text.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' | b'\n' | b'\r' | b' ' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

// ---------------------------------------------------------------- hashes

/// The digest of `data` as lowercase hex, by the name of the algorithm.
pub fn digest(a: &Args, algo: &str, data: &[u8]) -> Res<String> {
    match algo.to_lowercase().replace('-', "").as_str() {
        "sha256" => Ok(sha256(data)),
        "sha1" => Ok(sha1(data)),
        "md5" => Ok(md5(data)),
        _ => Err(BalmError::new(format!("{}(): unknown hash `{}`", a.name, algo)).hint("the hashes are: sha256 (the default), sha1, md5").into()),
    }
}

fn padded(data: &[u8], big_endian: bool) -> Vec<u8> {
    let bits = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&if big_endian { bits.to_be_bytes() } else { bits.to_le_bytes() });
    msg
}

pub fn sha1(data: &[u8]) -> String {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    for chunk in padded(data, true).chunks_exact(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, word) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999u32),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a.rotate_left(5).wrapping_add(f).wrapping_add(e).wrapping_add(k).wrapping_add(*word);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().map(|x| format!("{:08x}", x)).collect()
}

pub fn md5(data: &[u8]) -> String {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 4, 11,
        16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501, 0x698098d8,
        0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821, 0xf61e2562, 0xc040b340,
        0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8, 0x21e1cde6, 0xc33707d6, 0xf4d50d87,
        0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a, 0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
        0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70, 0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039,
        0xe6db99e5, 0x1fa27cf8, 0xc4ac5665, 0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92,
        0xffeff47d, 0x85845dd1, 0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb,
        0xeb86d391,
    ];
    let mut h: [u32; 4] = [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476];
    for chunk in padded(data, false).chunks_exact(64) {
        let mut m = [0u32; 16];
        for i in 0..16 {
            m[i] = u32::from_le_bytes([chunk[4 * i], chunk[4 * i + 1], chunk[4 * i + 2], chunk[4 * i + 3]]);
        }
        let [mut a, mut b, mut c, mut d] = h;
        for i in 0..64 {
            let (f, g) = match i / 16 {
                0 => ((b & c) | (!b & d), i),
                1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
                2 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | !d), (7 * i) % 16),
            };
            let turned = a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]);
            a = d;
            d = c;
            c = b;
            b = b.wrapping_add(turned);
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d]) {
            *x = x.wrapping_add(y);
        }
    }
    h.iter().flat_map(|x| x.to_le_bytes()).map(|b| format!("{:02x}", b)).collect()
}

/// Bytes of a file: all of it, or `length` bytes from `offset` (a negative offset counts from
/// the end). A range that reaches past the end gives what is there.
fn read_range(a: &Args, path: &str, offset: Option<i64>, length: Option<i64>) -> Res<Vec<u8>> {
    use std::io::{Read, Seek, SeekFrom};
    if offset.is_none() && length.is_none() {
        return crate::vfs::read(path).map_err(|e| io_err("read", path, e));
    }
    if matches!(length, Some(n) if n < 0) {
        return a.fail("the length option cannot be negative");
    }
    let begin = |size: u64| match offset.unwrap_or(0) {
        n if n < 0 => size.saturating_sub(n.unsigned_abs()),
        n => (n as u64).min(size),
    };
    let real = match crate::vfs::source(path).map_err(|e| io_err("read", path, e))? {
        crate::vfs::Source::Disk(real) => real,
        // in a dry run: a file an earlier step of the script would have written
        crate::vfs::Source::Bytes(all) => {
            let start = begin(all.len() as u64) as usize;
            let end = length.map(|n| start.saturating_add(n as usize)).unwrap_or(usize::MAX).min(all.len());
            return Ok(all[start..end].to_vec());
        }
    };
    let mut file = std::fs::File::open(&real).map_err(|e| io_err("read", path, e))?;
    let size = file.metadata().map_err(|e| io_err("read", path, e))?.len();
    let start = begin(size);
    file.seek(SeekFrom::Start(start)).map_err(|e| io_err("read", path, e))?;
    let mut bytes = Vec::new();
    file.take(length.map(|n| n as u64).unwrap_or(u64::MAX)).read_to_end(&mut bytes).map_err(|e| io_err("read", path, e))?;
    Ok(bytes)
}

// ---------------------------------------------------------------- sha256

pub fn sha256(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5, 0xd807aa98,
        0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786,
        0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8,
        0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13,
        0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819,
        0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a,
        0x5b9cca4f, 0x682e6ff3, 0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] =
        [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for block in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([block[i * 4], block[i * 4 + 1], block[i * 4 + 2], block[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut s = h;
        for i in 0..64 {
            let s1 = s[4].rotate_right(6) ^ s[4].rotate_right(11) ^ s[4].rotate_right(25);
            let ch = (s[4] & s[5]) ^ (!s[4] & s[6]);
            let t1 = s[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = s[0].rotate_right(2) ^ s[0].rotate_right(13) ^ s[0].rotate_right(22);
            let maj = (s[0] & s[1]) ^ (s[0] & s[2]) ^ (s[1] & s[2]);
            let t2 = s0.wrapping_add(maj);
            s = [t1.wrapping_add(t2), s[0], s[1], s[2], s[3].wrapping_add(t1), s[4], s[5], s[6]];
        }
        for i in 0..8 {
            h[i] = h[i].wrapping_add(s[i]);
        }
    }
    h.iter().map(|x| format!("{:08x}", x)).collect()
}

// ------------------------------------------------------------------- url

pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn url_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'%' if i + 2 < b.len() => {
                let hex = std::str::from_utf8(&b[i + 1..i + 3]).ok().and_then(|h| u8::from_str_radix(h, 16).ok());
                match hex {
                    Some(v) => {
                        out.push(v);
                        i += 3;
                    }
                    None => {
                        out.push(b'%');
                        i += 1;
                    }
                }
            }
            b'+' => {
                out.push(b' ');
                i += 1;
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).to_string()
}

// ------------------------------------------------------------------- csv

fn parse_csv(text: &str, sep: char) -> Result<Vec<Vec<String>>, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut in_quotes = false;
    let mut was_quoted = false;
    let mut chars = text.chars().peekable();
    let mut line = 1;
    while let Some(c) = chars.next() {
        if in_quotes {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    chars.next();
                    field.push('"');
                } else {
                    in_quotes = false;
                }
            } else {
                if c == '\n' {
                    line += 1;
                }
                field.push(c);
            }
            continue;
        }
        if c == '"' && field.is_empty() && !was_quoted {
            in_quotes = true;
            was_quoted = true;
        } else if c == sep {
            row.push(std::mem::take(&mut field));
            was_quoted = false;
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            line += 1;
            if !(row.is_empty() && field.is_empty() && !was_quoted) {
                row.push(std::mem::take(&mut field));
                rows.push(std::mem::take(&mut row));
            }
            was_quoted = false;
        } else {
            field.push(c);
        }
    }
    if in_quotes {
        return Err(format!("unterminated quoted field (started before line {})", line));
    }
    if !(row.is_empty() && field.is_empty() && !was_quoted) {
        row.push(field);
        rows.push(row);
    }
    Ok(rows)
}

fn csv_field(s: &str, sep: char) -> String {
    if s.contains(sep) || s.contains('"') || s.contains('\n') || s.contains('\r') || s.starts_with(' ') || s.ends_with(' ') {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn sep_opt(a: &Args, o: &super::Opts) -> Res<char> {
    match o.str("sep")? {
        None => Ok(','),
        Some(s) if s.chars().count() == 1 => Ok(s.chars().next().unwrap()),
        Some(_) => a.fail("option `sep` must be a single character"),
    }
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "data", "to_json", "to_json(value, indent?, {ascii}?) -> str",
        "Convert a value to JSON text. With `indent` (a number of spaces) the output is pretty-printed.\nCharacters outside ASCII are written as they are; with {ascii: true} they become \\uXXXX escapes,\nwhich is what Python's json.dump writes by default.\n  to_json({name: \"x\", tags: [1, 2]})     # {\"name\":\"x\",\"tags\":[1,2]}\n  to_json(config, 2)\n  to_json(\"caf\u{e9}\", {ascii: true})          # \"caf\\u00e9\"",
        |_it, a| {
            a.arity(1, 3)?;
            let style = json_style(a, 1, None)?;
            crate::json::to_string_as(a.get(0), style).map(Value::str).map_err(|m| json_err(a, m))
        });
    reg!(v, "data", "from_json", "from_json(text, fallback?) -> value",
        "Parse JSON text into Balm values: objects become records, arrays become lists.\nWith a second argument, text that is not JSON gives that value instead of an error (as int(\"x\", 0) does):\nthe way to pick the JSON lines out of a program's mixed output.\n  let pkg = from_json(read(\"package.json\"))\n  $(gh api repos/owner/name).from_json().stargazers_count\n  out.lines().map(l => from_json(l, null)).filter(x => x != null)",
        |_it, a| {
            a.arity(1, 2)?;
            match crate::json::parse(&a.str(0)?) {
                Ok(value) => Ok(value),
                Err(_) if a.len() == 2 => Ok(a.get(1).clone()),
                Err(m) => Err(json_err(a, m)),
            }
        });
    reg!(v, "data", "read_json", "read_json(path) -> value",
        "Read and parse a JSON file.\n  let cfg = read_json(\"config.json\")",
        |_it, a| {
            a.arity(1, 1)?;
            let path = a.str(0)?;
            let text = super::fs::read_text(&path, false)?;
            crate::json::parse(&text).map_err(|m| json_err(a, format!("{}: {}", path, m)))
        });
    reg!(v, "data", "write_json", "write_json(path, value, indent?, {ascii}?) -> path",
        "Write a value to a file as JSON (pretty-printed with 2 spaces by default; pass 0 for compact), with a trailing newline.\n{ascii: true} writes characters outside ASCII as \\uXXXX escapes (see to_json).\n  write_json(\"out/result.json\", {ok: true, count: n})",
        |_it, a| {
            a.arity(2, 4)?;
            let path = a.str(0)?;
            let style = json_style(a, 2, Some(2))?;
            let mut text = crate::json::to_string_as(a.get(1), style).map_err(|m| json_err(a, m))?;
            text.push('\n');
            super::fs::write_text(&path, &text, false)?;
            Ok(Value::Str(path))
        });
    reg!(v, "data", "from_toml", "from_toml(text) -> record",
        "Parse TOML text: tables become records, arrays lists. Dates and times stay strings, as written.\nAn error names the line. (There is no to_toml: write settings as JSON, or edit() the file.)\n  from_toml(read(\"Cargo.toml\")).package.version",
        |_it, a| {
            a.arity(1, 1)?;
            crate::toml::parse(&a.str(0)?).map_err(|m| BalmError::new(format!("{}(): {}", a.name, m)).kind("toml").into())
        });
    reg!(v, "data", "read_toml", "read_toml(path) -> record",
        "Read and parse a TOML file (see from_toml).\n  let name = read_toml(\"pyproject.toml\").project.name",
        |_it, a| {
            a.arity(1, 1)?;
            let path = a.str(0)?;
            let text = super::fs::read_text(&path, false)?;
            crate::toml::parse(&text).map_err(|m| BalmError::new(format!("{}(): {}: {}", a.name, path, m)).kind("toml").into())
        });
    reg!(v, "data", "read_xlsx", "read_xlsx(path) -> record",
        "Read the cells of an Excel workbook (.xlsx): a record of sheet name -> rows, in the order of the tabs.\nEach row is a list, and row i is row i + 1 of the sheet; every row of a sheet has the same length.\nA cell is what the sheet shows: text is a str, a number an int or float, a date \"2026-03-01\"\n(with a time: \"2026-03-01 14:05:00\"), an empty cell null. A formula gives its last calculated value.\nThere is no writing of .xlsx: write a CSV (to_csv), which Excel opens.\n  let book = read_xlsx(\"orders.xlsx\")\n  keys(book)                                      # the sheet names\n  let [head, ...rows] = values(book)[0]           # the first sheet\n  rows.map(r => from_items(zip(head, r)))         # as records, when row 1 holds the column names",
        |_it, a| {
            a.arity(1, 1)?;
            let path = a.str(0)?;
            let data = crate::vfs::read(&path).map_err(|e| io_err("read", &path, e))?;
            crate::xlsx::read(&data).map(Value::record).map_err(|m| super::fs::zip_err(&path, m))
        });
    reg!(v, "data", "from_csv", "from_csv(text, options?) -> list",
        "Parse CSV text. By default the first row is the header and each following row becomes a record of strings.\nOptions: {header: false} returns a list of lists instead; {sep: \"\\t\"} sets the separator.\nBlank lines are skipped. A column name that comes again gets a number (id, id_2, id_3), and a column\nwithout a name is called col<N>, so no column is lost.\n  for row in from_csv(read(\"users.csv\")) { print(row.email) }",
        |_it, a| {
            a.arity(1, 2)?;
            let o = a.opts(1, &["header", "sep"])?;
            let sep = sep_opt(a, &o)?;
            let rows = parse_csv(&a.str(0)?, sep).map_err(|m| Ctl::from(BalmError::new(format!("from_csv(): {}", m)).kind("csv")))?;
            if !o.bool("header", true)? {
                return Ok(Value::list(rows.into_iter().map(Value::strs).collect()));
            }
            let mut it = rows.into_iter();
            let Some(header) = it.next() else { return Ok(Value::list(vec![])) };
            // a name that comes again gets a number, so that no column is lost: id, id_2, id_3
            let mut names: Vec<String> = Vec::new();
            for (i, h) in header.iter().enumerate() {
                let base = if h.trim().is_empty() { format!("col{}", i + 1) } else { h.trim().to_string() };
                let mut name = base.clone();
                let mut n = 1;
                while names.contains(&name) {
                    n += 1;
                    name = format!("{}_{}", base, n);
                }
                names.push(name);
            }
            let mut out = Vec::new();
            for row in it {
                let mut m = IndexMap::new();
                for (i, name) in names.iter().enumerate() {
                    m.insert(name.clone(), Value::str(row.get(i).map(|s| s.as_str()).unwrap_or("")));
                }
                for (i, extra) in row.iter().enumerate().skip(names.len()) {
                    m.insert(format!("col{}", i + 1), Value::str(extra));
                }
                out.push(Value::record(m));
            }
            Ok(Value::list(out))
        });
    reg!(v, "data", "to_csv", "to_csv(rows, options?) -> str",
        "Convert a list of records (a header row is added) or a list of lists to CSV text.\nOptions: {sep: \"\\t\"}, {header: false}. A field is put in quotes when it holds the separator, a quote\nor a line break, or begins or ends with a space. Lines end with \\n.\n  write(\"report.csv\", to_csv(results))",
        |_it, a| {
            a.arity(1, 2)?;
            let o = a.opts(1, &["header", "sep"])?;
            let sep = sep_opt(a, &o)?;
            let rows = a.items(0)?;
            let mut lines: Vec<String> = Vec::new();
            let join = |cells: Vec<String>| cells.iter().map(|c| csv_field(c, sep)).collect::<Vec<_>>().join(&sep.to_string());
            let cell = |x: &Value| if x.is_null() { String::new() } else { x.display() };
            if rows.iter().all(|r| matches!(r, Value::Record(_))) && !rows.is_empty() {
                let mut cols: Vec<String> = Vec::new();
                for r in &rows {
                    if let Value::Record(r) = r {
                        for k in r.borrow().keys() {
                            if !cols.contains(k) {
                                cols.push(k.clone());
                            }
                        }
                    }
                }
                if o.bool("header", true)? {
                    lines.push(join(cols.clone()));
                }
                for r in &rows {
                    if let Value::Record(r) = r {
                        let r = r.borrow();
                        lines.push(join(cols.iter().map(|c| r.get(c).map(&cell).unwrap_or_default()).collect()));
                    }
                }
            } else {
                for r in &rows {
                    match r {
                        Value::List(l) => lines.push(join(l.borrow().iter().map(&cell).collect())),
                        _ => return a.fail("rows must all be records, or all be lists"),
                    }
                }
            }
            let mut out = lines.join("\n");
            if !out.is_empty() {
                out.push('\n');
            }
            Ok(Value::str(out))
        });
    reg!(v, "data", "base64_encode", "base64_encode(text) -> str", "Encode text as base64.\n  base64_encode(\"user:pass\")", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(base64_encode(a.str(0)?.as_bytes())))
    });
    reg!(v, "data", "base64_decode", "base64_decode(text) -> str",
        "Decode base64 (standard or URL-safe alphabet) to text. Fails if the input is not base64 or not UTF-8 text.",
        |_it, a| {
            a.arity(1, 1)?;
            let Some(bytes) = base64_decode(&a.str(0)?) else { return a.fail("the input is not valid base64") };
            match String::from_utf8(bytes) {
                Ok(s) => Ok(Value::str(s)),
                Err(_) => a.fail("the decoded data is not UTF-8 text"),
            }
        });
    reg!(v, "data", "sha256", "sha256(text) -> str", "SHA-256 digest of a string, as lowercase hex.\n  sha256(\"hello\")", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(sha256(a.str(0)?.as_bytes())))
    });
    reg!(v, "data", "hash", "hash(text, algo?) -> str",
        "Digest of a string as lowercase hex: \"sha256\" (the default), \"sha1\" or \"md5\".\nsha1 and md5 are for checksums that others publish, not for anything secret.\n  hash(\"hello\", \"md5\")  # \"5d41402abc4b2a76b9719d911017c592\"",
        |_it, a| {
            a.arity(1, 2)?;
            let algo = a.opt_str(1)?.map(|s| s.to_string()).unwrap_or_else(|| "sha256".to_string());
            Ok(Value::str(digest(a, &algo, a.str(0)?.as_bytes())?))
        });
    reg!(v, "data", "hash_file", "hash_file(path, options?) -> str",
        "Digest of a file's bytes, as lowercase hex (to verify downloads, detect changes, find duplicates).\nOptions: {algo: \"sha256\" | \"sha1\" | \"md5\"} (default sha256), and {offset, length} to hash only a part\nwithout reading the rest: a negative offset counts from the end, and a part that reaches past the end is what is there.\n  assert_eq(hash_file(\"tool.zip\"), expected_sha)\n  hash_file(f, {length: 4096})                   # the first 4 KB: a quick first test for equal files\n  hash_file(f, {algo: \"md5\", offset: -1024})     # the last KB",
        |_it, a| {
            a.arity(1, 2)?;
            let path = a.str(0)?;
            let o = a.opts(1, &["algo", "offset", "length"])?;
            let algo = o.str("algo")?.unwrap_or_else(|| "sha256".to_string());
            let bytes = read_range(a, &path, o.int("offset")?, o.int("length")?)?;
            Ok(Value::str(digest(a, &algo, &bytes)?))
        });
    reg!(v, "data", "url_encode", "url_encode(text) -> str", "Percent-encode text for use in a URL.\n  \"https://example.com/search?q={url_encode(query)}\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(url_encode(&a.str(0)?)))
    });
    reg!(v, "data", "url_decode", "url_decode(text) -> str", "Decode percent-encoded text (and `+` as space).", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(url_decode(&a.str(0)?)))
    });
    reg!(v, "data", "uuid", "uuid() -> str", "A random version-4 UUID. Not for cryptographic use.", |it, a| {
        a.arity(0, 0)?;
        let mut bytes = [0u8; 16];
        for chunk in bytes.chunks_mut(8) {
            // xorshift64*, same generator as random()
            let mut x = it.rng;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            it.rng = x;
            chunk.copy_from_slice(&x.wrapping_mul(0x2545F4914F6CDD1D).to_le_bytes());
        }
        bytes[6] = (bytes[6] & 0x0f) | 0x40;
        bytes[8] = (bytes[8] & 0x3f) | 0x80;
        let h: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
        Ok(Value::str(format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])))
    });
}
