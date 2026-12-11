//! Data formats and encodings: JSON, CSV, base64, SHA-256, URL encoding, UUIDs.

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
    reg!(v, "data", "to_json", "to_json(value, indent?) -> str",
        "Convert a value to JSON text. With `indent` (a number of spaces) the output is pretty-printed.\n  to_json({name: \"x\", tags: [1, 2]})     # {\"name\":\"x\",\"tags\":[1,2]}\n  to_json(config, 2)",
        |_it, a| {
            a.arity(1, 2)?;
            let indent = indent_arg(a, 1)?;
            crate::json::to_string(a.get(0), indent).map(Value::str).map_err(|m| json_err(a, m))
        });
    reg!(v, "data", "from_json", "from_json(text) -> value",
        "Parse JSON text into Balm values: objects become records, arrays become lists.\n  let pkg = from_json(read(\"package.json\"))\n  $(gh api repos/owner/name).from_json().stargazers_count",
        |_it, a| {
            a.arity(1, 1)?;
            crate::json::parse(&a.str(0)?).map_err(|m| json_err(a, m))
        });
    reg!(v, "data", "read_json", "read_json(path) -> value",
        "Read and parse a JSON file.\n  let cfg = read_json(\"config.json\")",
        |_it, a| {
            a.arity(1, 1)?;
            let path = a.str(0)?;
            let text = super::fs::read_text(&path, false)?;
            crate::json::parse(&text).map_err(|m| json_err(a, format!("{}: {}", path, m)))
        });
    reg!(v, "data", "write_json", "write_json(path, value, indent?) -> path",
        "Write a value to a file as JSON (pretty-printed with 2 spaces by default; pass 0 for compact), with a trailing newline.\n  write_json(\"out/result.json\", {ok: true, count: n})",
        |_it, a| {
            a.arity(2, 3)?;
            let path = a.str(0)?;
            let indent = if a.has(2) { indent_arg(a, 2)? } else { Some(2) };
            let mut text = crate::json::to_string(a.get(1), indent).map_err(|m| json_err(a, m))?;
            text.push('\n');
            super::fs::write_text(&path, &text, false)?;
            Ok(Value::Str(path))
        });
    reg!(v, "data", "from_csv", "from_csv(text, options?) -> list",
        "Parse CSV text. By default the first row is the header and each following row becomes a record of strings.\nOptions: {header: false} returns a list of lists instead; {sep: \"\\t\"} sets the separator.\n  for row in from_csv(read(\"users.csv\")) { print(row.email) }",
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
            let names: Vec<String> = header
                .iter()
                .enumerate()
                .map(|(i, h)| if h.trim().is_empty() { format!("col{}", i + 1) } else { h.trim().to_string() })
                .collect();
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
        "Convert a list of records (a header row is added) or a list of lists to CSV text.\nOptions: {sep: \"\\t\"}, {header: false}.\n  write(\"report.csv\", to_csv(results))",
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
    reg!(v, "data", "hash_file", "hash_file(path) -> str",
        "SHA-256 digest of a file's bytes, as lowercase hex (to verify downloads or detect changes).\n  assert_eq(hash_file(\"tool.zip\"), expected_sha)",
        |_it, a| {
            a.arity(1, 1)?;
            let path = a.str(0)?;
            let bytes = std::fs::read(&*path).map_err(|e| io_err("read", &path, e))?;
            Ok(Value::str(sha256(&bytes)))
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
