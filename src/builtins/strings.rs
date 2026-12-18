//! String and regular-expression builtins.

use super::{Args, Builtin};
use crate::error::{BalmError, Ctl, Res};
use crate::interp::Interp;
use crate::reg;
use crate::value::Value;
use indexmap::IndexMap;
use regex::Regex;
use std::cmp::Ordering;

pub fn regex(it: &mut Interp, pattern: &str) -> Res<Regex> {
    if let Some(r) = it.regex_cache.get(pattern) {
        return Ok(r.clone());
    }
    match Regex::new(pattern) {
        Ok(r) => {
            if it.regex_cache.len() > 500 {
                it.regex_cache.clear();
            }
            it.regex_cache.insert(pattern.to_string(), r.clone());
            Ok(r)
        }
        Err(e) => {
            let detail = e.to_string();
            let last = detail.lines().last().unwrap_or("").trim().trim_start_matches("error: ").to_string();
            let hint = if last.contains("look-around") {
                "there is no (?=...) or (?!...). For \"up to the next match\", take the positions: re_matches(text, pattern) gives each match with its start and end"
            } else {
                "write patterns as raw strings so backslashes stay literal: '\\d+\\.\\d+'"
            };
            Err(BalmError::new(format!("invalid regular expression {}: {}", crate::value::quote_str(pattern), last)).kind("regex").hint(hint).into())
        }
    }
}

fn captures_to_list(c: &regex::Captures) -> Value {
    Value::list(
        c.iter()
            .map(|m| match m {
                Some(m) => Value::str(m.as_str()),
                None => Value::Null,
            })
            .collect(),
    )
}

/// Split text into lines, accepting both LF and CRLF. A trailing newline adds no empty line.
pub fn split_lines(s: &str) -> Vec<&str> {
    if s.is_empty() {
        return vec![];
    }
    let body = s.strip_suffix('\n').unwrap_or(s);
    body.split('\n').map(|l| l.strip_suffix('\r').unwrap_or(l)).collect()
}

fn version_parts(s: &str) -> Vec<String> {
    s.trim()
        .trim_start_matches(['v', 'V'])
        .split(|c: char| !c.is_alphanumeric())
        .filter(|p| !p.is_empty())
        .map(|p| p.to_string())
        .collect()
}

pub fn version_cmp(a: &str, b: &str) -> Ordering {
    let (pa, pb) = (version_parts(a), version_parts(b));
    for i in 0..pa.len().max(pb.len()) {
        let x = pa.get(i).map(|s| s.as_str()).unwrap_or("0");
        let y = pb.get(i).map(|s| s.as_str()).unwrap_or("0");
        let o = match (x.parse::<u64>(), y.parse::<u64>()) {
            (Ok(m), Ok(n)) => m.cmp(&n),
            (Ok(_), Err(_)) => Ordering::Greater,
            (Err(_), Ok(_)) => Ordering::Less,
            _ => x.cmp(y),
        };
        if o != Ordering::Equal {
            return o;
        }
    }
    Ordering::Equal
}

fn pad(a: &Args, left: bool) -> Res<Value> {
    a.arity(2, 3)?;
    let s = a.get(0).display();
    let width = a.int(1)?.max(0) as usize;
    let fill = a.opt_str(2)?.map(|f| f.to_string()).unwrap_or_else(|| " ".to_string());
    if fill.is_empty() {
        return a.fail("the fill text cannot be empty");
    }
    let len = s.chars().count();
    if len >= width {
        return Ok(Value::str(s));
    }
    let padding: String = fill.chars().cycle().take(width - len).collect();
    Ok(Value::str(if left { format!("{}{}", padding, s) } else { format!("{}{}", s, padding) }))
}

fn trim_with(a: &Args, start: bool, end: bool) -> Res<Value> {
    a.arity(1, 2)?;
    let s = a.str(0)?;
    let out = match a.opt_str(1)? {
        Some(chars) => {
            let set: Vec<char> = chars.chars().collect();
            let mut t: &str = &s;
            if start {
                t = t.trim_start_matches(|c| set.contains(&c));
            }
            if end {
                t = t.trim_end_matches(|c| set.contains(&c));
            }
            t.to_string()
        }
        None => match (start, end) {
            (true, true) => s.trim().to_string(),
            (true, false) => s.trim_start().to_string(),
            _ => s.trim_end().to_string(),
        },
    };
    Ok(Value::str(out))
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "strings", "upper", "upper(text) -> str", "Uppercase.\n  \"abc\".upper()  # \"ABC\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(a.str(0)?.to_uppercase()))
    });
    reg!(v, "strings", "lower", "lower(text) -> str", "Lowercase.\n  \"ABC\".lower()  # \"abc\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(a.str(0)?.to_lowercase()))
    });
    reg!(v, "strings", "capitalize", "capitalize(text) -> str",
        "Uppercase the first character.\n  \"hello world\".capitalize()  # \"Hello world\"",
        |_it, a| {
            a.arity(1, 1)?;
            let s = a.str(0)?;
            let mut c = s.chars();
            Ok(Value::str(match c.next() {
                Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
                None => String::new(),
            }))
        });
    reg!(v, "strings", "trim", "trim(text, chars?) -> str",
        "Remove whitespace (or any of the given characters) from both ends.\n  \"  hi \".trim()        # \"hi\"\n  \"--x--\".trim(\"-\")    # \"x\"",
        |_it, a| trim_with(a, true, true));
    reg!(v, "strings", "trim_start", "trim_start(text, chars?) -> str",
        "Remove whitespace (or the given characters) from the start.", |_it, a| trim_with(a, true, false));
    reg!(v, "strings", "trim_end", "trim_end(text, chars?) -> str",
        "Remove whitespace (or the given characters) from the end.", |_it, a| trim_with(a, false, true));
    reg!(v, "strings", "split", "split(text, sep?, limit?) -> list",
        "Split text into a list. Without `sep`, splits on runs of whitespace. `limit` caps the number of parts.\n  \"a,b,c\".split(\",\")        # [\"a\", \"b\", \"c\"]\n  \"  two  words \".split()    # [\"two\", \"words\"]\n  \"k=v=w\".split(\"=\", 2)     # [\"k\", \"v=w\"]",
        |_it, a| {
            a.arity(1, 3)?;
            let s = a.str(0)?;
            let limit = a.opt_int(2)?.map(|n| n.max(1) as usize);
            let parts: Vec<&str> = match a.opt_str(1)? {
                None => match limit {
                    Some(n) => s.trim().splitn(n, char::is_whitespace).map(|p| p.trim_start()).collect(),
                    None => s.split_whitespace().collect(),
                },
                Some(sep) if sep.is_empty() => {
                    return Ok(Value::list(s.chars().map(|c| Value::str(c.to_string())).collect()));
                }
                Some(sep) => match limit {
                    Some(n) => s.splitn(n, &*sep).collect(),
                    None => s.split(&*sep).collect(),
                },
            };
            Ok(Value::strs(parts))
        });
    reg!(v, "strings", "lines", "lines(text) -> list",
        "Split text into lines. Handles both \\n and \\r\\n; a trailing newline does not add an empty line.\n  $(git status --short).lines()",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::strs(split_lines(&a.str(0)?)))
        });
    reg!(v, "strings", "chars", "chars(text) -> list", "List of the characters of a string.\n  \"abc\".chars()  # [\"a\", \"b\", \"c\"]", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::list(a.str(0)?.chars().map(|c| Value::str(c.to_string())).collect()))
    });
    reg!(v, "strings", "join", "join(list, sep?) -> str",
        "Join the items of a list into one string (items are converted with str()).\n  [\"a\", \"b\"].join(\", \")  # \"a, b\"",
        |_it, a| {
            a.arity(1, 2)?;
            let items = a.items(0)?;
            let sep = a.opt_str(1)?.map(|s| s.to_string()).unwrap_or_default();
            Ok(Value::str(items.iter().map(|x| x.display()).collect::<Vec<_>>().join(&sep)))
        });
    reg!(v, "strings", "replace", "replace(text, from, to, count?) -> str",
        "Replace literal occurrences of `from` with `to` (all of them, or the first `count`). For patterns use re_replace().\n  \"a-b-c\".replace(\"-\", \"+\")  # \"a+b+c\"",
        |_it, a| {
            a.arity(3, 4)?;
            let (s, from, to) = (a.str(0)?, a.str(1)?, a.get(2).display());
            if from.is_empty() {
                return a.fail("the text to replace cannot be empty");
            }
            Ok(Value::str(match a.opt_int(3)? {
                Some(n) => s.replacen(&*from, &to, n.max(0) as usize),
                None => s.replace(&*from, &to),
            }))
        });
    reg!(v, "strings", "starts_with", "starts_with(text, prefix) -> bool", "True if text begins with prefix.\n  name.starts_with(\"test_\")", |_it, a| {
        a.arity(2, 2)?;
        Ok(Value::Bool(a.str(0)?.starts_with(&*a.str(1)?)))
    });
    reg!(v, "strings", "ends_with", "ends_with(text, suffix) -> bool", "True if text ends with suffix.\n  path.ends_with(\".rs\")", |_it, a| {
        a.arity(2, 2)?;
        Ok(Value::Bool(a.str(0)?.ends_with(&*a.str(1)?)))
    });
    reg!(v, "strings", "strip_prefix", "strip_prefix(text, prefix) -> str",
        "Remove the prefix if present; otherwise return the text unchanged.\n  \"v1.2\".strip_prefix(\"v\")  # \"1.2\"",
        |_it, a| {
            a.arity(2, 2)?;
            let s = a.str(0)?;
            Ok(Value::str(s.strip_prefix(&*a.str(1)?).unwrap_or(&s)))
        });
    reg!(v, "strings", "strip_suffix", "strip_suffix(text, suffix) -> str",
        "Remove the suffix if present; otherwise return the text unchanged.\n  \"main.rs\".strip_suffix(\".rs\")  # \"main\"",
        |_it, a| {
            a.arity(2, 2)?;
            let s = a.str(0)?;
            Ok(Value::str(s.strip_suffix(&*a.str(1)?).unwrap_or(&s)))
        });
    reg!(v, "strings", "repeat", "repeat(text, n) -> str", "Repeat text n times (same as `text * n`).\n  \"-\".repeat(20)", |_it, a| {
        a.arity(2, 2)?;
        Ok(Value::str(a.str(0)?.repeat(a.int(1)?.max(0) as usize)))
    });
    reg!(v, "strings", "pad_left", "pad_left(value, width, fill?) -> str",
        "Pad on the left to the given width (right-aligns the text).\n  str(7).pad_left(3, \"0\")  # \"007\"", |_it, a| pad(a, true));
    reg!(v, "strings", "pad_right", "pad_right(value, width, fill?) -> str",
        "Pad on the right to the given width (left-aligns the text).\n  \"name\".pad_right(10) + \"|\"", |_it, a| pad(a, false));
    reg!(v, "strings", "truncate", "truncate(text, max, ellipsis?) -> str",
        "Shorten text to at most `max` characters, ending with an ellipsis (default \"...\") when cut.\n  \"a long sentence\".truncate(9)  # \"a long...\"",
        |_it, a| {
            a.arity(2, 3)?;
            let s = a.str(0)?;
            let max = a.int(1)?.max(0) as usize;
            let ell = a.opt_str(2)?.map(|e| e.to_string()).unwrap_or_else(|| "...".to_string());
            if s.chars().count() <= max {
                return Ok(Value::Str(s));
            }
            let keep = max.saturating_sub(ell.chars().count());
            Ok(Value::str(s.chars().take(keep).collect::<String>() + &ell))
        });
    reg!(v, "strings", "indent", "indent(text, prefix) -> str",
        "Prefix every non-empty line. `prefix` is a string, or a number of spaces.\n  indent(code, 4)",
        |_it, a| {
            a.arity(2, 2)?;
            let s = a.str(0)?;
            let prefix = match a.get(1) {
                Value::Int(n) => " ".repeat((*n).max(0) as usize),
                Value::Str(p) => p.to_string(),
                _ => return a.bad(1, "a str or int"),
            };
            let out: Vec<String> =
                s.split('\n').map(|l| if l.trim().is_empty() { l.to_string() } else { format!("{}{}", prefix, l) }).collect();
            Ok(Value::str(out.join("\n")))
        });
    reg!(v, "strings", "dedent", "dedent(text) -> str",
        "Remove the indentation common to all non-blank lines.",
        |_it, a| {
            a.arity(1, 1)?;
            let s = a.str(0)?;
            let min = s
                .split('\n')
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.len() - l.trim_start_matches([' ', '\t']).len())
                .min()
                .unwrap_or(0);
            let out: Vec<&str> = s.split('\n').map(|l| if l.len() >= min { &l[min..] } else { l.trim_start() }).collect();
            Ok(Value::str(out.join("\n")))
        });
    reg!(v, "strings", "ord", "ord(char) -> int", "Unicode code point of the first character.\n  ord(\"A\")  # 65", |_it, a| {
        a.arity(1, 1)?;
        match a.str(0)?.chars().next() {
            Some(c) => Ok(Value::Int(c as i64)),
            None => a.fail("the string is empty"),
        }
    });
    reg!(v, "strings", "chr", "chr(code) -> str", "The character with the given Unicode code point.\n  chr(65)  # \"A\"", |_it, a| {
        a.arity(1, 1)?;
        match u32::try_from(a.int(0)?).ok().and_then(char::from_u32) {
            Some(c) => Ok(Value::str(c.to_string())),
            None => a.fail("not a valid Unicode code point"),
        }
    });
    reg!(v, "strings", "format", "format(value, spec) -> str",
        "Format a value with a format spec, the same one used after `:` in interpolation.\nSpec: [[fill]align][+][0][width][,][.precision][type]; align < > ^; type d f e x X o b s % ?\n  format(3.14159, \".2f\")   # \"3.14\"\n  format(1234567, \",\")     # \"1,234,567\"\n  format(\"hi\", \">6\")       # \"    hi\"\n  \"{ratio:.1%}\"            # same spec inside a string",
        |_it, a| {
            a.arity(2, 2)?;
            crate::fmt::format_value(a.get(0), &a.str(1)?)
                .map(Value::str)
                .map_err(|m| BalmError::new(format!("format(): {}", m)).kind("format").into())
        });
    reg!(v, "strings", "version_cmp", "version_cmp(a, b) -> int",
        "Compare version strings numerically part by part: returns -1, 0 or 1. A leading \"v\" is ignored.\n  version_cmp(\"1.10.0\", \"1.9\")  # 1\n  versions.sort_by(version_cmp)  # oldest to newest",
        |_it, a| {
            a.arity(2, 2)?;
            Ok(Value::Int(match version_cmp(&a.str(0)?, &a.str(1)?) {
                Ordering::Less => -1,
                Ordering::Equal => 0,
                Ordering::Greater => 1,
            }))
        });

    // ------------------------------------------------------------ regex
    reg!(v, "regex", "re_test", "re_test(text, pattern) -> bool",
        "True if the regular expression matches anywhere in the text.\nPatterns use Rust regex syntax (like PCRE without look-around); write them as raw strings.\n  re_test(line, '^\\s*#')   # is it a comment line?\n  re_test(name, '(?i)readme')  # (?i) = ignore case",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            Ok(Value::Bool(re.is_match(&a.str(0)?)))
        });
    reg!(v, "regex", "re_find", "re_find(text, pattern) -> list | null",
        "First match as a list [whole, group1, group2, ...], or null if nothing matches. A group that took no part in the match is null.\n  let [_, major, minor] = re_find(\"v12.4\", 'v(\\d+)\\.(\\d+)')\n  re_find(text, '\\d+')?.[0]   # first number, or null",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            let s = a.str(0)?;
            Ok(match re.captures(&s) {
                Some(c) => captures_to_list(&c),
                None => Value::Null,
            })
        });
    reg!(v, "regex", "re_groups", "re_groups(text, pattern) -> record | null",
        "First match as a record of its named groups, or null if nothing matches.\n  re_groups(\"2026-03-01\", '(?P<y>\\d+)-(?P<m>\\d+)')  # {y: \"2026\", m: \"03\"}",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            let s = a.str(0)?;
            Ok(match re.captures(&s) {
                Some(c) => {
                    let mut m = IndexMap::new();
                    for name in re.capture_names().flatten() {
                        m.insert(name.to_string(), c.name(name).map(|x| Value::str(x.as_str())).unwrap_or(Value::Null));
                    }
                    Value::record(m)
                }
                None => Value::Null,
            })
        });
    reg!(v, "regex", "re_find_all", "re_find_all(text, pattern) -> list",
        "All matches. Without capture groups: a list of matched strings. With groups: a list of [whole, group1, ...] lists.\n  re_find_all(\"a1 b22\", '\\d+')          # [\"1\", \"22\"]\n  re_find_all(\"a=1 b=2\", '(\\w)=(\\d)')    # [[\"a=1\", \"a\", \"1\"], [\"b=2\", \"b\", \"2\"]]",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            let s = a.str(0)?;
            if re.captures_len() == 1 {
                Ok(Value::strs(re.find_iter(&s).map(|m| m.as_str())))
            } else {
                Ok(Value::list(re.captures_iter(&s).map(|c| captures_to_list(&c)).collect()))
            }
        });
    reg!(v, "regex", "re_replace", "re_replace(text, pattern, replacement, count?) -> str",
        "Replace matches of a pattern (all, or the first `count`). The replacement is a string where $1, $2, ${name}\nrefer to groups ($$ is a literal dollar), or a function that receives [whole, group1, ...] and returns the new text.\n  re_replace(\"2026-03-01\", '(\\d+)-(\\d+)-(\\d+)', '$3/$2/$1')\n  re_replace(text, '\\d+', m => str(int(m[0]) * 2))",
        |it, a| {
            a.arity(3, 4)?;
            let re = regex(it, &a.str(1)?)?;
            let s = a.str(0)?;
            let limit = a.opt_int(3)?.map(|n| n.max(0) as usize).unwrap_or(0);
            match a.get(2) {
                Value::Str(rep) => Ok(Value::str(re.replacen(&s, limit, &**rep))),
                f if f.is_callable() => {
                    let f = f.clone();
                    let mut out = String::new();
                    let mut last = 0;
                    for (n, c) in re.captures_iter(&s).enumerate() {
                        if limit != 0 && n >= limit {
                            break;
                        }
                        let m = c.get(0).unwrap();
                        out.push_str(&s[last..m.start()]);
                        let r = it.call_value(&f, vec![captures_to_list(&c)], a.span)?;
                        out.push_str(&r.display());
                        last = m.end();
                    }
                    out.push_str(&s[last..]);
                    Ok(Value::str(out))
                }
                _ => a.bad(2, "a str or a function"),
            }
        });
    reg!(v, "regex", "re_matches", "re_matches(text, pattern) -> list",
        "All matches with their positions: a list of {text, start, end, groups} records. `start` and `end` count\ncharacters like slice() does, so text[m.start..m.end] == m.text; `groups` lists the capture groups (null\nfor one that did not take part). Use it where another regex dialect needs look-ahead: the text between\nthis match and the next is text[m.end..next.start].\n  re_matches(\"a1 b22\", '\\d+')  # [{text: \"1\", start: 1, end: 2, groups: []}, {text: \"22\", start: 4, end: 6, groups: []}]",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            let s = a.str(0)?;
            // matches come in order, so the characters before each are counted once, going along
            let (mut at_byte, mut at_char) = (0usize, 0i64);
            let mut position = |byte: usize| {
                at_char += s[at_byte..byte].chars().count() as i64;
                at_byte = byte;
                at_char
            };
            let mut out = Vec::new();
            for c in re.captures_iter(&s) {
                let whole = c.get(0).expect("group 0 is the match");
                let mut m = IndexMap::new();
                m.insert("text".to_string(), Value::str(whole.as_str()));
                m.insert("start".to_string(), Value::Int(position(whole.start())));
                m.insert("end".to_string(), Value::Int(position(whole.end())));
                let groups = c.iter().skip(1).map(|g| g.map(|g| Value::str(g.as_str())).unwrap_or(Value::Null)).collect();
                m.insert("groups".to_string(), Value::list(groups));
                out.push(Value::record(m));
            }
            Ok(Value::list(out))
        });
    reg!(v, "regex", "re_split", "re_split(text, pattern) -> list",
        "Split text wherever the pattern matches.\n  re_split(\"a, b;c\", '[,;]\\s*')  # [\"a\", \"b\", \"c\"]",
        |it, a| {
            a.arity(2, 2)?;
            let re = regex(it, &a.str(1)?)?;
            Ok(Value::strs(re.split(&a.str(0)?)))
        });
    reg!(v, "regex", "re_escape", "re_escape(text) -> str",
        "Escape regex metacharacters so the text matches literally inside a pattern.\n  re_test(line, '^' + re_escape(prefix))",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(Value::str(regex::escape(&a.str(0)?)))
        });
}

#[allow(dead_code)]
fn _ctl(_: Ctl) {}
