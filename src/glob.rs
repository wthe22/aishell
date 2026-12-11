//! Filename globbing: `*`, `**`, `?`, `[a-z]`. Results are sorted and use `/` separators.

#[derive(Clone, Debug, PartialEq)]
pub enum G {
    Ch(char),
    Any,
    One,
    Class(Vec<(char, char)>, bool),
}

pub type Seg = Vec<G>;

pub struct Pattern {
    /// "" (relative), "/" (absolute) or "C:/" (Windows drive).
    pub root: String,
    pub segs: Vec<Seg>,
}

fn is_sep(c: char) -> bool {
    c == '/' || (cfg!(windows) && c == '\\')
}

/// Parse a pattern string as used by the `glob()` builtin.
pub fn parse(pat: &str) -> Pattern {
    from_parts(&[(pat.to_string(), true)], true)
}

/// Build a pattern from pieces; only pieces flagged `true` have active wildcards.
/// With `full` false (command words), only `*` is special.
pub fn from_parts(parts: &[(String, bool)], full: bool) -> Pattern {
    let mut segs: Vec<Seg> = vec![vec![]];
    let mut absolute = false;
    let mut first = true;
    for (text, active) in parts {
        let chars: Vec<char> = text.chars().collect();
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            if is_sep(c) {
                if first {
                    absolute = true;
                }
                if !segs.last().unwrap().is_empty() {
                    segs.push(vec![]);
                }
            } else if *active && c == '*' {
                segs.last_mut().unwrap().push(G::Any);
            } else if *active && full && c == '?' {
                segs.last_mut().unwrap().push(G::One);
            } else if *active && full && c == '[' {
                // character class; falls back to a literal '[' if unterminated
                let mut j = i + 1;
                let mut neg = false;
                if j < chars.len() && (chars[j] == '!' || chars[j] == '^') {
                    neg = true;
                    j += 1;
                }
                let mut ranges = Vec::new();
                let mut closed = false;
                let class_start = j;
                while j < chars.len() {
                    if chars[j] == ']' && j > class_start {
                        closed = true;
                        break;
                    }
                    if j + 2 < chars.len() && chars[j + 1] == '-' && chars[j + 2] != ']' {
                        ranges.push((chars[j], chars[j + 2]));
                        j += 3;
                    } else {
                        ranges.push((chars[j], chars[j]));
                        j += 1;
                    }
                }
                if closed {
                    segs.last_mut().unwrap().push(G::Class(ranges, neg));
                    i = j;
                } else {
                    segs.last_mut().unwrap().push(G::Ch('['));
                }
            } else {
                segs.last_mut().unwrap().push(G::Ch(c));
            }
            first = false;
            i += 1;
        }
    }
    if segs.last().map(|s| s.is_empty()).unwrap_or(false) {
        segs.pop();
    }
    let mut root = String::new();
    if absolute {
        root.push('/');
    } else if cfg!(windows) {
        // drive prefix like C:
        if let Some(first) = segs.first() {
            if let [G::Ch(d), G::Ch(':')] = first.as_slice() {
                if d.is_ascii_alphabetic() {
                    root = format!("{}:/", d);
                    segs.remove(0);
                }
            }
        }
    }
    Pattern { root, segs }
}

fn chars_eq(a: char, b: char) -> bool {
    if cfg!(windows) {
        a == b || a.to_lowercase().eq(b.to_lowercase())
    } else {
        a == b
    }
}

fn single(g: &G, c: char) -> bool {
    match g {
        G::Ch(x) => chars_eq(*x, c),
        G::One => true,
        G::Class(ranges, neg) => ranges.iter().any(|(a, b)| *a <= c && c <= *b) != *neg,
        G::Any => false,
    }
}

/// Match one path segment against one pattern segment.
pub fn matches(seg: &[G], name: &str) -> bool {
    let s: Vec<char> = name.chars().collect();
    let (mut p, mut i) = (0usize, 0usize);
    let mut star: Option<(usize, usize)> = None;
    while i < s.len() {
        if p < seg.len() && single(&seg[p], s[i]) {
            p += 1;
            i += 1;
        } else if p < seg.len() && seg[p] == G::Any {
            star = Some((p, i));
            p += 1;
        } else if let Some((sp, si)) = star {
            p = sp + 1;
            i = si + 1;
            star = Some((sp, si + 1));
        } else {
            return false;
        }
    }
    while p < seg.len() && seg[p] == G::Any {
        p += 1;
    }
    p == seg.len()
}

fn literal(seg: &[G]) -> Option<String> {
    let mut s = String::new();
    for g in seg {
        match g {
            G::Ch(c) => s.push(*c),
            _ => return None,
        }
    }
    Some(s)
}

fn is_double_star(seg: &[G]) -> bool {
    seg.len() == 2 && seg[0] == G::Any && seg[1] == G::Any
}

fn list_dir(dir: &str) -> Vec<String> {
    let mut names: Vec<String> = match std::fs::read_dir(dir) {
        Ok(rd) => rd.filter_map(|e| e.ok()).map(|e| e.file_name().to_string_lossy().to_string()).collect(),
        Err(_) => vec![],
    };
    names.sort();
    names
}

fn is_dir(path: &str) -> bool {
    std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false)
}

fn collect_all(prefix: &str, out: &mut Vec<String>) {
    let dir = if prefix.is_empty() { "." } else { prefix };
    for name in list_dir(dir) {
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{}{}", prefix, name);
        let d = is_dir(&path);
        out.push(path.clone());
        if d {
            collect_all(&format!("{}/", path), out);
        }
    }
}

fn walk(prefix: &str, segs: &[Seg], out: &mut Vec<String>) {
    let Some((seg, rest)) = segs.split_first() else { return };
    let dir = if prefix.is_empty() { "." } else { prefix };
    if is_double_star(seg) {
        if rest.is_empty() {
            collect_all(prefix, out);
            return;
        }
        walk(prefix, rest, out);
        for name in list_dir(dir) {
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{}{}", prefix, name);
            if is_dir(&path) {
                walk(&format!("{}/", path), segs, out);
            }
        }
        return;
    }
    if let Some(lit) = literal(seg) {
        let path = format!("{}{}", prefix, lit);
        if rest.is_empty() {
            if std::fs::symlink_metadata(&path).is_ok() {
                out.push(path);
            }
        } else if is_dir(&path) {
            walk(&format!("{}/", path), rest, out);
        }
        return;
    }
    let dot_ok = matches!(seg.first(), Some(G::Ch('.')));
    for name in list_dir(dir) {
        if name.starts_with('.') && !dot_ok {
            continue;
        }
        if !matches(seg, &name) {
            continue;
        }
        let path = format!("{}{}", prefix, name);
        if rest.is_empty() {
            out.push(path);
        } else if is_dir(&path) {
            walk(&format!("{}/", path), rest, out);
        }
    }
}

/// Expand a pattern against the filesystem. Hidden entries (dotfiles) are only matched
/// by patterns that spell out the leading dot.
pub fn expand(p: &Pattern) -> Vec<String> {
    let mut out = Vec::new();
    if p.segs.is_empty() {
        if !p.root.is_empty() {
            out.push(p.root.clone());
        }
        return out;
    }
    walk(&p.root, &p.segs, &mut out);
    out.sort();
    out.dedup();
    out
}

/// Match a whole path against a pattern string (no filesystem access).
pub fn match_path(pattern: &str, path: &str) -> bool {
    let pat = parse(pattern);
    let parts: Vec<&str> = path.split(is_sep).filter(|s| !s.is_empty()).collect();
    fn go(segs: &[Seg], parts: &[&str]) -> bool {
        match segs.split_first() {
            None => parts.is_empty(),
            Some((seg, rest)) if is_double_star(seg) => (0..=parts.len()).any(|k| go(rest, &parts[k..])),
            Some((seg, rest)) => match parts.split_first() {
                Some((p, more)) => matches(seg, p) && go(rest, more),
                None => false,
            },
        }
    }
    go(&pat.segs, &parts)
}
