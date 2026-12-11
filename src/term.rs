//! The terminal that stdout is connected to: its size, and text made comfortable to read in it
//! (syntax-highlighted code, Markdown without the markup, one screen at a time).

use crate::lexer::KEYWORDS;

// The palette: standard colors only, readable on dark and on light backgrounds.
pub const KEYWORD: &str = "95"; // bright magenta (plain magenta is too dark on a black background)
pub const STRING: &str = "32"; // green
pub const INTERP: &str = "33"; // yellow: {expr} inside a string or a command
pub const CONSTANT: &str = "36"; // cyan: numbers, true, false, null
pub const COMMENT: &str = "90"; // gray
pub const SIGIL: &str = "1;33"; // bold yellow: $  $?  $( )
pub const FAILURE: &str = "91"; // bright red
pub const CODE: &str = "36"; // cyan: `code` inside prose
pub const BOLD: &str = "1";
pub const EMPHASIS: &str = "3"; // italic
pub const HEADING: &str = "1;7"; // bold, reversed: a bar across the wall of text
pub const SUBHEADING: &str = "1;4"; // bold, underlined

/// (columns, rows) of the terminal on stdout; None when stdout is a file or a pipe.
#[cfg(windows)]
pub fn size() -> Option<(usize, usize)> {
    #[repr(C)]
    #[derive(Default)]
    struct Coord {
        x: i16,
        y: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct SmallRect {
        left: i16,
        top: i16,
        right: i16,
        bottom: i16,
    }
    #[repr(C)]
    #[derive(Default)]
    struct Info {
        size: Coord,
        cursor: Coord,
        attributes: u16,
        window: SmallRect,
        maximum: Coord,
    }
    extern "system" {
        fn GetStdHandle(n: u32) -> *mut std::ffi::c_void;
        fn GetConsoleScreenBufferInfo(h: *mut std::ffi::c_void, info: *mut Info) -> i32;
    }
    let mut info = Info::default();
    // STD_OUTPUT_HANDLE = -11
    let ok = unsafe { GetConsoleScreenBufferInfo(GetStdHandle(0xFFFF_FFF5), &mut info) } != 0;
    let cols = info.window.right as i64 - info.window.left as i64 + 1;
    let rows = info.window.bottom as i64 - info.window.top as i64 + 1;
    if ok && cols > 0 && rows > 0 {
        Some((cols as usize, rows as usize))
    } else {
        None
    }
}

#[cfg(unix)]
pub fn size() -> Option<(usize, usize)> {
    #[repr(C)]
    #[derive(Default)]
    struct WinSize {
        rows: u16,
        cols: u16,
        x: u16,
        y: u16,
    }
    #[cfg(any(target_os = "linux", target_os = "android"))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x5413;
    #[cfg(not(any(target_os = "linux", target_os = "android")))]
    const TIOCGWINSZ: std::ffi::c_ulong = 0x4008_7468; // macOS and the BSDs
    extern "C" {
        fn ioctl(fd: i32, request: std::ffi::c_ulong, ...) -> i32;
    }
    let mut ws = WinSize::default();
    let ok = unsafe { ioctl(1, TIOCGWINSZ, &mut ws as *mut WinSize) } == 0;
    if ok && ws.cols > 0 && ws.rows > 0 {
        Some((ws.cols as usize, ws.rows as usize))
    } else {
        None
    }
}

#[cfg(not(any(windows, unix)))]
pub fn size() -> Option<(usize, usize)> {
    None
}

/// Number of characters a line shows, not counting ANSI color sequences.
pub fn visible_len(line: &str) -> usize {
    let mut n = 0;
    let mut chars = line.chars();
    while let Some(c) = chars.next() {
        if c == '\x1b' {
            // ESC [ ... letter
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        } else {
            n += 1;
        }
    }
    n
}

/// Where the screen that starts at line `start` ends (the index after its last line), on a
/// screen of `rows` x `cols`. Wrapped lines count as the rows they take. When the text goes on,
/// the screen ends at a blank line if there is one in its lower half, so that a paragraph or
/// an example is not cut in two. Always at least one line, so paging makes progress.
pub fn page_end(lines: &[String], start: usize, rows: usize, cols: usize) -> usize {
    let mut used = 0;
    let mut end = start;
    while end < lines.len() {
        let width = visible_len(&lines[end]);
        let needs = if cols == 0 || width == 0 { 1 } else { width.div_ceil(cols) };
        if used + needs > rows && end > start {
            break;
        }
        used += needs;
        end += 1;
    }
    if end < lines.len() {
        let half = start + (end - start) / 2;
        if let Some(blank) = (half + 1..end).rev().find(|i| lines[*i].trim().is_empty()) {
            return blank;
        }
    }
    end
}

/// Append `text` in the given color. Every line is colored on its own, so that a line can be
/// shown alone (the pager shows text a screen at a time).
pub fn paint_into(out: &mut String, code: &str, text: &str) {
    for (n, piece) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        if !piece.is_empty() {
            out.push_str("\x1b[");
            out.push_str(code);
            out.push('m');
            out.push_str(piece);
            out.push_str("\x1b[0m");
        }
    }
}

pub fn paint(code: &str, text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 10);
    paint_into(&mut out, code, text);
    out
}

/// Break a line at spaces so that it fits `width` columns. Continuation lines are indented by
/// `hang`, and a color that is open at a break is closed there and reopened on the next line,
/// so every line still stands on its own. A word wider than the screen is left whole, and so
/// is `code` inside prose: `$ git status` is not cut after `git`.
pub fn wrap(text: &str, width: usize, hang: usize) -> String {
    if visible_len(text) <= width || width <= hang + 8 {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len() + 32);
    let mut col = 0;
    let mut active: Option<&str> = None; // the color sequence in effect, if any
    let code = format!("\x1b[{}m", CODE);
    let words: Vec<&str> = text.split(' ').collect();
    for (n, word) in words.iter().enumerate() {
        let len = visible_len(word);
        if n > 0 {
            // what has to stay on one line with this word: the rest of a code span it opens
            let mut needed = len;
            if word.contains(code.as_str()) && !word.contains("\x1b[0m") {
                for next in &words[n + 1..] {
                    needed += 1 + visible_len(next);
                    if next.contains("\x1b[0m") {
                        break;
                    }
                }
            }
            let inside_code = active == Some(code.as_str());
            if len > 0 && !inside_code && col + 1 + needed.min(width - hang) > width && col > hang {
                if active.is_some() {
                    out.push_str("\x1b[0m");
                }
                out.push('\n');
                out.push_str(&" ".repeat(hang));
                out.push_str(active.unwrap_or(""));
                col = hang;
            } else {
                out.push(' ');
                col += 1;
            }
        }
        out.push_str(word);
        col += len;
        let mut rest: &str = word;
        while let Some(at) = rest.find('\x1b') {
            let end = rest[at..].find(|c: char| c.is_ascii_alphabetic()).map(|e| at + e + 1).unwrap_or(rest.len());
            let sequence = &rest[at..end];
            active = if sequence == "\x1b[0m" { None } else { Some(sequence) };
            rest = &rest[end..];
        }
    }
    out
}

// ------------------------------------------------------------ highlighting

fn is_ident(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// End of the `{...}` that starts at `i` (the index after its closing brace), or the end of the line.
fn interp_end(s: &[char], i: usize) -> usize {
    let mut depth = 0;
    let mut j = i;
    while j < s.len() {
        match s[j] {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return j + 1;
                }
            }
            '"' => {
                j = string_end(s, j, None);
                continue;
            }
            '\'' => {
                j += 1;
                while j < s.len() && s[j] != '\'' && s[j] != '\n' {
                    j += 1;
                }
            }
            '\n' => return j,
            _ => {}
        }
        j += 1;
    }
    j
}

/// End of the double-quoted string that starts at `i`. With `out`, also writes it, colored.
fn string_end(s: &[char], i: usize, mut out: Option<&mut String>) -> usize {
    let triple = s[i..].starts_with(&['"', '"', '"']);
    let open = if triple { 3 } else { 1 };
    let mut piece: String = s[i..i + open].iter().collect();
    let mut j = i + open;
    let flush = |piece: &mut String, out: &mut Option<&mut String>| {
        if let Some(o) = out {
            paint_into(o, STRING, piece);
        }
        piece.clear();
    };
    while j < s.len() {
        match s[j] {
            '\\' if j + 1 < s.len() => {
                piece.push(s[j]);
                piece.push(s[j + 1]);
                j += 2;
                continue;
            }
            '{' => {
                let end = interp_end(s, j);
                flush(&mut piece, &mut out);
                if let Some(o) = &mut out {
                    paint_into(o, INTERP, &s[j..end].iter().collect::<String>());
                }
                j = end;
                continue;
            }
            '"' if !triple => {
                piece.push('"');
                j += 1;
                break;
            }
            '"' if s[j..].starts_with(&['"', '"', '"']) => {
                piece.push_str("\"\"\"");
                j += 3;
                break;
            }
            '\n' if !triple => break, // unterminated: stop at the end of the line
            c => piece.push(c),
        }
        j += 1;
    }
    flush(&mut piece, &mut out);
    j
}

/// A comment: gray. In `expr  # => value` the value is the point, so it is highlighted as code,
/// and the message of `expr  # !> message` is shown as the failure it is.
fn comment_into(out: &mut String, text: &str) {
    for (marker, failure) in [("# => ", false), ("# !> ", true)] {
        if let Some(rest) = text.strip_prefix(marker) {
            paint_into(out, COMMENT, marker.trim_end());
            out.push(' ');
            if failure {
                let (message, remark) = match rest.find("  # ") {
                    Some(at) => rest.split_at(at),
                    None => (rest, ""),
                };
                paint_into(out, FAILURE, message);
                paint_into(out, COMMENT, remark);
            } else {
                out.push_str(&highlight(rest));
            }
            return;
        }
    }
    paint_into(out, COMMENT, text);
}

/// Balm code with ANSI colors. Forgiving: it is used on fragments and on values echoed by the
/// interactive shell, so anything it does not recognise passes through unchanged.
pub fn highlight(code: &str) -> String {
    #[derive(PartialEq)]
    enum Command {
        Line,
        Paren(usize),
    }
    let s: Vec<char> = code.chars().collect();
    let mut out = String::with_capacity(code.len() * 2);
    let mut commands: Vec<Command> = Vec::new();
    let mut i = 0;
    while i < s.len() {
        let c = s[i];
        let word_start = i == 0 || s[i - 1].is_whitespace() || s[i - 1] == '(';
        let in_command = !commands.is_empty();
        match c {
            '\n' => {
                let continued = s[..i].iter().rev().find(|c| **c != ' ' && **c != '\t') == Some(&'\\');
                if commands.last() == Some(&Command::Line) && !continued {
                    commands.pop();
                }
                out.push('\n');
                i += 1;
            }
            '#' if word_start || !in_command => {
                let end = s[i..].iter().position(|c| *c == '\n').map(|n| i + n).unwrap_or(s.len());
                comment_into(&mut out, &s[i..end].iter().collect::<String>());
                i = end;
            }
            '"' => i = string_end(&s, i, Some(&mut out)),
            '\'' => {
                let triple = s[i..].starts_with(&['\'', '\'', '\'']);
                let open = if triple { 3 } else { 1 };
                let mut j = i + open;
                while j < s.len() {
                    if triple && s[j..].starts_with(&['\'', '\'', '\'']) {
                        j += 3;
                        break;
                    }
                    if !triple && (s[j] == '\'' || s[j] == '\n') {
                        j += (s[j] == '\'') as usize;
                        break;
                    }
                    j += 1;
                }
                paint_into(&mut out, STRING, &s[i..j].iter().collect::<String>());
                i = j;
            }
            '$' => {
                let rest: String = s[i..(i + 3).min(s.len())].iter().collect();
                let sigil = ["$?(", "$(", "$? ", "$ "].into_iter().find(|p| rest.starts_with(p));
                match sigil {
                    Some(p) if p.ends_with('(') => {
                        paint_into(&mut out, SIGIL, p);
                        commands.push(Command::Paren(1));
                        i += p.len();
                    }
                    Some(p) => {
                        paint_into(&mut out, SIGIL, p.trim_end());
                        commands.push(Command::Line);
                        i += p.len() - 1;
                    }
                    None => {
                        out.push(c);
                        i += 1;
                    }
                }
            }
            '{' if in_command => {
                let end = interp_end(&s, i);
                paint_into(&mut out, INTERP, &s[i..end].iter().collect::<String>());
                i = end;
            }
            '(' | ')' if matches!(commands.last(), Some(Command::Paren(_))) => {
                let Some(Command::Paren(depth)) = commands.last_mut() else { unreachable!() };
                if c == '(' {
                    *depth += 1;
                    out.push(c);
                } else {
                    *depth -= 1;
                    if *depth == 0 {
                        commands.pop();
                        paint_into(&mut out, SIGIL, ")");
                    } else {
                        out.push(c);
                    }
                }
                i += 1;
            }
            c if c.is_ascii_digit() && !in_command && (i == 0 || !is_ident(s[i - 1])) => {
                let mut j = i;
                while j < s.len() && (is_ident(s[j]) || (s[j] == '.' && j + 1 < s.len() && s[j + 1].is_ascii_digit() && s[j - 1] != '.')) {
                    j += 1;
                }
                paint_into(&mut out, CONSTANT, &s[i..j].iter().collect::<String>());
                i = j;
            }
            c if c.is_alphabetic() || c == '_' => {
                let mut j = i;
                while j < s.len() && is_ident(s[j]) {
                    j += 1;
                }
                let word: String = s[i..j].iter().collect();
                let after_dot = i > 0 && s[i - 1] == '.';
                if in_command || after_dot || !KEYWORDS.contains(&word.as_str()) {
                    out.push_str(&word);
                } else if matches!(word.as_str(), "true" | "false" | "null") {
                    paint_into(&mut out, CONSTANT, &word);
                } else {
                    paint_into(&mut out, KEYWORD, &word);
                }
                i = j;
            }
            _ => {
                out.push(c);
                i += 1;
            }
        }
    }
    out
}

// ---------------------------------------------------------------- Markdown

/// `[text](target.md)` and `[text](#anchor)` become `text`; anything else in the line is left alone.
fn drop_link_targets(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while let Some(open) = rest.find('[') {
        let after = &rest[open + 1..];
        let link = after.find("](").and_then(|close| {
            let text = &after[..close];
            let tail = &after[close + 2..];
            let end = tail.find(')')?;
            let target = &tail[..end];
            let is_link = target.starts_with('#') || target.starts_with("http") || target.ends_with(".md") || target.starts_with("../");
            (is_link && !text.contains('[') && !target.contains(' ')).then_some((text, close + 2 + end + 1))
        });
        match link {
            Some((text, consumed)) => {
                out.push_str(&rest[..open]);
                out.push_str(text);
                rest = &after[consumed..];
            }
            None => {
                out.push_str(&rest[..open + 1]);
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// A line of prose: `code` in color, **bold** as bold and *emphasis* in italics, without their
/// markers. In a table the markers become spaces instead (`keep_width`), so the columns stay aligned.
pub fn prose(line: &str, color: bool, keep_width: bool) -> String {
    if !color {
        return line.to_string();
    }
    let mut out = String::with_capacity(line.len() + 16);
    let pad = |out: &mut String, n: usize| {
        if keep_width {
            out.push_str(&" ".repeat(n));
        }
    };
    let mut rest = line;
    // the next marker that opens something: a backtick, `**`, or a `*` that starts a word
    let next_marker = |rest: &str| -> Option<(usize, &'static str)> {
        let bytes = rest.as_bytes();
        (0..bytes.len()).find_map(|i| match bytes[i] {
            b'`' => Some((i, "`")),
            b'*' if bytes.get(i + 1) == Some(&b'*') => Some((i, "**")),
            b'*' if (i == 0 || !bytes[i - 1].is_ascii_alphanumeric()) && bytes.get(i + 1).is_some_and(|b| b.is_ascii_alphanumeric()) => Some((i, "*")),
            _ => None,
        })
    };
    while let Some((at, marker)) = next_marker(rest) {
        let inner_start = at + marker.len();
        let close = rest[inner_start..].find(marker).filter(|len| *len > 0).filter(|len| {
            // emphasis is a few words closed right after a letter: `2 * 3 * 4` is arithmetic
            let inner = &rest[inner_start..inner_start + len];
            marker != "*" || (inner.ends_with(|c: char| c.is_alphanumeric()) && !inner.contains('`') && *len <= 60)
        });
        let Some(len) = close else {
            out.push_str(&rest[..inner_start]);
            rest = &rest[inner_start..];
            continue;
        };
        let inner = &rest[inner_start..inner_start + len];
        out.push_str(&rest[..at]);
        pad(&mut out, marker.len());
        match marker {
            "`" => paint_into(&mut out, CODE, inner),
            "*" => paint_into(&mut out, EMPHASIS, inner),
            _ => paint_into(&mut out, BOLD, &inner.replace('`', if keep_width { " " } else { "" })),
        }
        pad(&mut out, marker.len());
        rest = &rest[inner_start + len + marker.len()..];
    }
    out.push_str(rest);
    out
}

/// Does this line begin a new block (list item, table row, heading, code, quote), as opposed
/// to continuing the paragraph above it?
fn starts_block(line: &str) -> bool {
    let t = line.trim_start();
    let numbered = t.find(". ").is_some_and(|dot| dot > 0 && dot <= 3 && t[..dot].bytes().all(|b| b.is_ascii_digit()));
    t.is_empty() || numbered || ["- ", "* ", "|", "#", "```", "> "].iter().any(|p| t.starts_with(p))
}

/// Where the text of a list item starts: its continuation lines are indented that far.
fn hanging_indent(line: &str) -> usize {
    let indent = line.len() - line.trim_start().len();
    let t = &line[indent..];
    let marker = if t.starts_with("- ") || t.starts_with("* ") {
        2
    } else {
        t.find(". ").filter(|dot| *dot <= 3 && t[..*dot].bytes().all(|b| b.is_ascii_digit()) && *dot > 0).map(|dot| dot + 2).unwrap_or(0)
    };
    indent + marker
}

/// Markdown as a person wants to read it in a terminal: code blocks are indented and
/// highlighted instead of fenced, an `output` block is labelled, headings stand out, link
/// targets are dropped. Without `color` only the structure changes. With a `width`, paragraphs
/// (which the source wraps by hand at about 100 columns) are wrapped again to fit it.
pub fn for_terminal(markdown: &str, color: bool, width: Option<usize>) -> String {
    let tint = |code: &str, text: &str| if color { paint(code, text) } else { text.to_string() };
    let mut out = String::with_capacity(markdown.len() * 2);
    let mut lines = markdown.lines().peekable();
    while let Some(line) = lines.next() {
        if let Some(lang) = line.strip_prefix("```") {
            let lang = lang.trim();
            let mut block = String::new();
            for inner in lines.by_ref() {
                if inner.trim_end() == "```" {
                    break;
                }
                block.push_str("    ");
                block.push_str(inner);
                block.push('\n');
            }
            if lang == "output" {
                // the blank line between the code and what it prints is already there
                out.push_str(&tint(COMMENT, "  prints:"));
                out.push('\n');
            }
            out.push_str(&if color && lang == "balm" { highlight(&block) } else { block });
            continue;
        }
        let heading = [("# ", HEADING), ("## ", HEADING), ("### ", SUBHEADING)].into_iter().find_map(|(p, style)| line.strip_prefix(p).map(|t| (t, style)));
        if let Some((title, style)) = heading {
            if color {
                let title = title.replace('`', "");
                out.push_str(&paint(style, &if style == HEADING { format!(" {} ", title) } else { title }));
                out.push('\n');
            } else {
                out.push_str(title);
                out.push('\n');
                out.push_str(&"-".repeat(title.chars().count()));
                out.push('\n');
            }
            continue;
        }
        let is_table = line.trim_start().starts_with('|');
        let is_rule = is_table && line.chars().all(|c| "|-: ".contains(c));
        if is_rule {
            out.push_str(&tint(COMMENT, line));
        } else if is_table || line.trim().is_empty() {
            out.push_str(&prose(&drop_link_targets(line), color, is_table));
        } else {
            // a paragraph or a list item: one logical line, wrapped for this screen
            let mut paragraph = line.to_string();
            while width.is_some() && lines.peek().is_some_and(|next| !starts_block(next)) {
                paragraph.push(' ');
                paragraph.push_str(lines.next().unwrap_or("").trim_start());
            }
            let styled = prose(&drop_link_targets(&paragraph), color, false);
            out.push_str(&match width {
                Some(width) => wrap(&styled, width, hanging_indent(line)),
                None => styled,
            });
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_for_terminal() {
        let md = "## 3. Strings\n\nSee [commands.md](commands.md) and `xs[0](1)`.\n\n```balm\nprint(\"hi\")\n```\n\n```output\nhi\n```\n";
        let plain = for_terminal(md, false, None);
        assert_eq!(plain, "3. Strings\n----------\n\nSee commands.md and `xs[0](1)`.\n\n    print(\"hi\")\n\n  prints:\n    hi\n");
        let colored = for_terminal(md, true, None);
        assert!(colored.starts_with("\x1b[1;7m 3. Strings \x1b[0m\n\n"), "{:?}", colored);
        assert!(colored.contains("See commands.md and \x1b[36mxs[0](1)\x1b[0m."), "{:?}", colored);
        assert!(colored.contains("    print(\x1b[32m\"hi\"\x1b[0m)\n"), "{:?}", colored);
        assert!(colored.ends_with("\x1b[90m  prints:\x1b[0m\n    hi\n"), "{:?}", colored);
        // the markers go, the words stay
        let md = "A **bold `claim`** and `code`, unpaired ` tick.\n| `a` | **b** |\n|-----|-------|\n";
        let colored = for_terminal(md, true, None);
        let shown: Vec<&str> = colored.lines().collect();
        assert_eq!(visible_text(shown[0]), "A bold claim and code, unpaired ` tick.");
        // emphasis is recognised, arithmetic and globs are not
        assert_eq!(prose("this is *not* a drill", true, false), "this is \x1b[3mnot\x1b[0m a drill");
        for plain in ["2 * 3 * 4 is 24", "a*b and c*d", "the * and ** wildcards", "*.rs files and *.md files"] {
            assert_eq!(visible_text(&prose(plain, true, false)), plain, "{:?}", prose(plain, true, false));
        }
        // a table keeps its width
        assert_eq!(visible_text(shown[1]), "|  a  |   b   |");
        assert_eq!(visible_len(shown[2]), "|-----|-------|".len());
    }

    fn visible_text(line: &str) -> String {
        let mut out = String::new();
        let mut chars = line.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                for c in chars.by_ref() {
                    if c.is_ascii_alphabetic() {
                        break;
                    }
                }
            } else {
                out.push(c);
            }
        }
        out
    }

    #[test]
    fn wrapping_for_the_screen() {
        // a paragraph wrapped by hand in the source is wrapped again for a narrower screen
        let md = "A paragraph that the source wraps at\none hundred columns, with `some code` in it.\n\n\
                  - a list item that is long enough to need\n  a second line of its own\n10. numbered `x y`\n\n```balm\nlet untouched = \"code is never wrapped, however long it is\"\n```\n";
        let plain = for_terminal(md, false, Some(30));
        assert_eq!(
            plain,
            "A paragraph that the source\nwraps at one hundred columns,\nwith `some code` in it.\n\n\
             - a list item that is long\n  enough to need a second line\n  of its own\n10. numbered `x y`\n\n    let untouched = \"code is never wrapped, however long it is\"\n"
        );
        // with colors: the same words on the same lines, and no line is left with a color open
        let colored = for_terminal(md, true, Some(30));
        assert_eq!(visible_text(&colored), plain.replace('`', ""));
        for line in colored.lines() {
            assert_eq!(line.matches("\x1b[").count() % 2, 0, "{:?}", line);
            assert!(!line.contains("\x1b[") || line.ends_with("\x1b[0m") || line.rfind("\x1b[0m") > line.rfind("\x1b[36m"), "{:?}", line);
        }
        // a color that is open where the line breaks is closed and reopened
        assert_eq!(wrap("aaaa \x1b[1mbbbb cccc\x1b[0m dddd", 12, 2), "aaaa \x1b[1mbbbb\x1b[0m\n  \x1b[1mcccc\x1b[0m dddd");
        // ...except inside `code`, which moves to the next line whole
        assert_eq!(wrap("aaaa \x1b[36mbbbb cccc\x1b[0m dddd", 12, 2), "aaaa\n  \x1b[36mbbbb cccc\x1b[0m\n  dddd");
        assert_eq!(wrap("in a script: \x1b[36m$ git status\x1b[0m)", 20, 0), "in a script:\n\x1b[36m$ git status\x1b[0m)");
        // aligned columns survive, a word wider than the screen is left alone, short lines are untouched
        assert_eq!(wrap("  name    a description that goes on", 24, 10), "  name    a description\n          that goes on");
        assert_eq!(wrap("see https://example.com/a/very/long/address now", 20, 0), "see\nhttps://example.com/a/very/long/address\nnow");
        assert_eq!(wrap("short", 20, 0), "short");
    }

    #[test]
    fn highlighting_changes_colors_only() {
        let samples = [
            "let name = \"Ada {1 + 1} \\{x}\"   # a comment with \"quotes\"",
            "$ git commit -m \"it's {msg}\" {files} 2> err.txt  # why",
            "let r = $?(cargo test --jobs 4)\nif !r.ok { print(r.err) }",
            "let text = \"\"\"\n    several {lines}\n    of text\n    \"\"\"\nprint('raw {not} \\n')",
            "7 / 2  # => 3.5  # `/` is always a float",
            "int(\"x\")  # !> format error: cannot  # says why",
            "for i in 1..=10 { xs[0].in_range(1.5e3, 0x1F) }",
            "\"unterminated {",
            "$ echo \\\n    more words for",
            "{a: null, \"b c\": [true, -2.5]}",
        ];
        for code in samples {
            assert_eq!(visible_text(&highlight(code)), code, "{:?}", highlight(code));
        }
        let h = highlight("let n = 42  # the answer");
        assert_eq!(h, "\x1b[95mlet\x1b[0m n = \x1b[36m42\x1b[0m  \x1b[90m# the answer\x1b[0m");
        // a string is green, its interpolation stands out, and a `#` inside it is not a comment
        let h = highlight("\"a #{x.join(\", \")} b\"");
        assert_eq!(h, "\x1b[32m\"a #\x1b[0m\x1b[33m{x.join(\", \")}\x1b[0m\x1b[32m b\"\x1b[0m");
        // inside a command, words are words: `for` and `2` are not Balm code there
        let h = highlight("$ wait for 2 {n}\nfor x in y {}");
        assert_eq!(h, "\x1b[1;33m$\x1b[0m wait for 2 \x1b[33m{n}\x1b[0m\n\x1b[95mfor\x1b[0m x \x1b[95min\x1b[0m y {}");
        let h = highlight("$(git log (x)) + 1");
        assert_eq!(h, "\x1b[1;33m$(\x1b[0mgit log (x)\x1b[1;33m)\x1b[0m + \x1b[36m1\x1b[0m");
        // every line of a multi-line string is colored on its own
        let h = highlight("\"\"\"\nab\n\"\"\"");
        assert_eq!(h, "\x1b[32m\"\"\"\x1b[0m\n\x1b[32mab\x1b[0m\n\x1b[32m\"\"\"\x1b[0m");
        // the value of a claim is code, the message of a failure is red
        assert!(highlight("x  # => [1, \"a\"]").ends_with("\x1b[90m# =>\x1b[0m [\x1b[36m1\x1b[0m, \x1b[32m\"a\"\x1b[0m]"));
        assert!(highlight("x  # !> type error").ends_with("\x1b[90m# !>\x1b[0m \x1b[91mtype error\x1b[0m"));
    }

    #[test]
    fn paging() {
        let lines: Vec<String> = (0..10).map(|i| format!("line {}", i)).collect();
        assert_eq!(page_end(&lines, 0, 4, 80), 4);
        assert_eq!(page_end(&lines, 4, 4, 80), 8);
        assert_eq!(page_end(&lines, 8, 4, 80), 10);
        // a line wider than the screen takes several rows; colors do not count
        let wide = vec!["x".repeat(200), "\x1b[36mshort\x1b[0m".to_string(), "y".to_string()];
        assert_eq!(page_end(&wide, 0, 4, 80), 2);
        assert_eq!(page_end(&wide, 0, 2, 80), 1); // too tall for the screen: still shown, alone
        assert_eq!(visible_len("\x1b[1mabc\x1b[0m"), 3);
        // a screen ends at a blank line in its lower half rather than in the middle of a paragraph
        let text: Vec<String> = "a b c d e  f g h i j k".split(' ').map(str::to_string).collect();
        assert_eq!(text[5], "");
        assert_eq!(page_end(&text, 0, 8, 80), 5);
        assert_eq!(page_end(&text, 0, 5, 80), 5); // the blank line is the first line that does not fit
        assert_eq!(page_end(&text, 0, 20, 80), 12); // everything fits: nothing to cut
        let early: Vec<String> = "a  c d e f g h i j".split(' ').map(str::to_string).collect();
        assert_eq!(page_end(&early, 0, 8, 80), 8); // a blank line near the top is not worth a short screen
    }
}
