//! Integration tests: every script in tests/scripts must exit 0, and every script in
//! tests/errors must fail with the message given in its `# expect:` header lines.

use std::path::{Path, PathBuf};
use std::process::Command;

fn balm() -> &'static str {
    env!("CARGO_BIN_EXE_balm")
}

fn scripts(dir: &str) -> Vec<PathBuf> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests").join(dir);
    let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap_or_else(|e| panic!("cannot read {}: {}", root.display(), e))
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "balm").unwrap_or(false))
        .collect();
    files.sort();
    files
}

#[test]
fn passing_scripts() {
    let mut failures = Vec::new();
    let files = scripts("scripts");
    assert!(!files.is_empty(), "no test scripts found");
    for f in &files {
        let out = Command::new(balm()).arg(f).env("NO_COLOR", "1").output().expect("failed to start balm");
        if !out.status.success() {
            failures.push(format!(
                "--- {} (exit {:?})\n{}{}",
                f.display(),
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    assert!(failures.is_empty(), "{} of {} scripts failed:\n{}", failures.len(), files.len(), failures.join("\n"));
}

/// The examples of the browser playground (web/examples) are ordinary Balm programs: each must
/// run, next to the sample files the page provides (web/samples), with the normal interpreter.
#[test]
fn playground_examples() {
    let web = Path::new(env!("CARGO_MANIFEST_DIR")).join("web");
    let work = std::env::temp_dir().join(format!("balm-playground-{}", std::process::id()));
    let mut examples: Vec<PathBuf> = std::fs::read_dir(web.join("examples"))
        .expect("cannot read web/examples")
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "balm").unwrap_or(false))
        .collect();
    examples.sort();
    assert!(!examples.is_empty(), "no playground examples found");
    let mut failures = Vec::new();
    for example in &examples {
        let _ = std::fs::remove_dir_all(&work);
        std::fs::create_dir_all(&work).unwrap();
        for sample in std::fs::read_dir(web.join("samples")).expect("cannot read web/samples").filter_map(|e| e.ok()) {
            std::fs::copy(sample.path(), work.join(sample.file_name())).unwrap();
        }
        let out = Command::new(balm())
            .arg(example)
            .current_dir(&work)
            .env("NO_COLOR", "1")
            .output()
            .expect("failed to start balm");
        if !out.status.success() || out.stdout.is_empty() || !out.stderr.is_empty() {
            failures.push(format!(
                "--- {} (exit {:?})\n{}{}",
                example.display(),
                out.status.code(),
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            ));
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(failures.is_empty(), "{} of {} examples failed:\n{}", failures.len(), examples.len(), failures.join("\n"));
}

#[test]
fn error_messages() {
    let mut failures = Vec::new();
    let files = scripts("errors");
    assert!(!files.is_empty(), "no error scripts found");
    for f in &files {
        let text = std::fs::read_to_string(f).unwrap();
        let expects: Vec<&str> = text.lines().filter_map(|l| l.strip_prefix("# expect: ")).collect();
        let exit: Option<i32> = text.lines().find_map(|l| l.strip_prefix("# exit: ")).map(|s| s.trim().parse().unwrap());
        assert!(!expects.is_empty(), "{} has no `# expect:` line", f.display());
        let out = Command::new(balm()).arg(f).env("NO_COLOR", "1").output().expect("failed to start balm");
        let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
        if out.status.success() {
            failures.push(format!("--- {}: expected a failure, but it exited 0", f.display()));
            continue;
        }
        for want in &expects {
            if !stderr.contains(want.trim()) {
                failures.push(format!("--- {}: stderr does not contain {:?}\n{}", f.display(), want.trim(), stderr));
            }
        }
        if let Some(code) = exit {
            if out.status.code() != Some(code) {
                failures.push(format!("--- {}: expected exit code {}, got {:?}", f.display(), code, out.status.code()));
            }
        }
    }
    assert!(failures.is_empty(), "{} error checks failed:\n{}", failures.len(), failures.join("\n"));
}

#[test]
fn command_line() {
    let run = |args: &[&str]| {
        let out = Command::new(balm()).args(args).env("NO_COLOR", "1").output().expect("failed to start balm");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), String::from_utf8_lossy(&out.stderr).to_string())
    };
    let (code, out, _) = run(&["-c", "print(1 + 1, args)", "a", "b c"]);
    assert_eq!((code, out.as_str()), (Some(0), "2 [\"a\", \"b c\"]\n"));
    let (code, _, _) = run(&["-c", "exit(7)"]);
    assert_eq!(code, Some(7));
    let (code, out, _) = run(&["--version"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("balm "));
    let (code, out, _) = run(&["help", "split"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("split(text, sep?, limit?)"), "{}", out);
    let (code, out, _) = run(&["help"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("FUNCTIONS"));
    let (code, out, _) = run(&["cheatsheet"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("## Rules") && out.contains("## Gotchas"), "{}", out);
    // language constructs are explained from the cheat sheet, not by an unrelated function search
    let (code, out, _) = run(&["help", "for"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("part of the language") && out.contains("## Syntax"), "{}", out);
    let (_, out, _) = run(&["help", "$?"]);
    assert!(out.contains("## Commands"), "{}", out);
    // one section, found by the start of its title
    let (code, out, _) = run(&["cheatsheet", "gotch"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("## Gotchas") && !out.contains("## Rules"), "{}", out);
    let (code, out, _) = run(&["cheatsheet", "files-and-data"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("## Files and data"), "{}", out);
    let (code, _, err) = run(&["cheatsheet", "no-such-section"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Sections: run, rules"), "{}", err);
    // the tutorial: its chapters, one chapter by number or by a word of its title
    let (code, out, _) = run(&["tutorial"]);
    assert_eq!(code, Some(0));
    assert!(out.contains("  1   Running Balm") && out.contains("`balm tutorial 1`"), "{}", out);
    let (code, out, _) = run(&["tutorial", "3"]);
    assert_eq!(code, Some(0));
    assert!(out.starts_with("## 3. Strings\n") && out.contains("```balm") && out.trim_end().ends_with("Next: `balm tutorial 4` (Lists and records)."), "{}", out);
    assert_eq!(run(&["tutorial", "strings"]).1, out);
    assert_eq!(run(&["help", "tutorial"]).1, run(&["tutorial"]).1);
    let (code, _, err) = run(&["tutorial", "99"]);
    assert_eq!(code, Some(1));
    assert!(err.contains("Chapters: 1 Running Balm, 2 Values"), "{}", err);
    // Help is plain text when piped (above) and styled for a person in a terminal. FORCE_COLOR asks
    // for the terminal version: code is highlighted instead of fenced, and the words are unchanged.
    let styled = |args: &[&str]| {
        let out = Command::new(balm()).args(args).env_remove("NO_COLOR").env("FORCE_COLOR", "1").output().expect("failed to start balm");
        String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
    };
    let colored = styled(&["cheatsheet", "values"]);
    assert!(colored.starts_with("\x1b[1;7m Values \x1b[0m\n") && !colored.contains("```"), "{:?}", colored);
    assert!(colored.contains("\x1b[90m# =>\x1b[0m \x1b[36m3.5\x1b[0m"), "{:?}", colored);
    let words = |text: &str| {
        let mut plain = String::new();
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c == '\x1b' {
                chars.by_ref().find(|c| c.is_ascii_alphabetic());
            } else if !c.is_whitespace() && c != '`' && c != '*' && c != '#' {
                plain.push(c);
            }
        }
        plain
    };
    for topic in [vec!["cheatsheet"], vec!["tutorial", "7"], vec!["help", "split"], vec!["help", "strings"], vec!["help"]] {
        let (_, raw, _) = run(&topic);
        let mut raw = raw.replace("```balm", "").replace("```text", "").replace("```output", "prints:").replace("```sh", "").replace("```", "");
        // a link is shown as its text: [commands.md](commands.md) -> commands.md
        while let Some((open, close)) = raw.find(".md](").and_then(|at| Some((raw[..at].rfind('[')?, at + 3))) {
            let end = close + raw[close..].find(')').unwrap();
            raw.replace_range(close..=end, "");
            raw.remove(open);
        }
        assert_eq!(words(&styled(&topic)), words(&raw), "styling changed the words of `balm {}`", topic.join(" "));
    }
    assert!(styled(&["help", "split"]).starts_with("\x1b[1msplit(text, sep?, limit?) -> list\x1b[0m\n"));
    assert!(styled(&["help", "--markdown"]).starts_with("# Built-in function reference"));
    // syntax errors exit with 2 and never run anything
    let (code, out, err) = run(&["-c", "print(\"before\")\nlet = 3"]);
    assert_eq!(code, Some(2), "{}", err);
    assert_eq!(out, "");
    // a wrong command line (parse_args) is reported to the person running the script: no source excerpt
    let (code, _, err) = run(&["-c", "parse_args({top: 5, json: false})", "--tpo", "3"]);
    assert_eq!(code, Some(2), "{}", err);
    assert!(err.starts_with("error: unknown option --tpo (did you mean --top?)"), "{}", err);
    assert!(err.contains("usage:") && err.contains("--json") && !err.contains("-->"), "{}", err);
    // deferred blocks run on exit, last registered first
    let (code, out, _) = run(&["-c", "defer print(\"a\")\ndefer print(\"b\")\nprint(\"main\")\nexit(3)"]);
    assert_eq!((code, out.as_str()), (Some(3), "main\nb\na\n"));
}

/// Type these lines into the interactive shell; returns (exit code, stdout, stderr).
fn shell(lines: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = Command::new(balm())
        .arg("-i")
        .env("NO_COLOR", "1")
        .env("BALM_HISTORY", "")
        .env_remove("BALM_PAGE")
        .envs(env.iter().copied())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("failed to start balm");
    child.stdin.take().unwrap().write_all(lines.join("\n").as_bytes()).unwrap();
    let out = child.wait_with_output().unwrap();
    (out.status.code(), String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"))
}

/// Help has to be reachable from inside the shell, however it is asked for: the first person to
/// try Balm typed each of these and got four different errors.
#[test]
fn help_inside_the_shell() {
    for line in ["cheatsheet rules", "balm cheatsheet rules", "$ balm cheatsheet rules", "$balm cheatsheet rules", "help rules"] {
        let (code, out, err) = shell(&[line, "exit"], &[]);
        assert_eq!(code, Some(0), "{}", err);
        assert!(out.contains("Rules\n-----\n") && out.contains("10. `if`, `match`, `try`"), "`{}` printed:\n{}{}", line, out, err);
        assert_eq!(err, "", "`{}`", line);
    }
    // the shell's own help says what to type in the shell, not on the command line
    let (_, out, _) = shell(&["help", "exit"], &[]);
    assert!(out.contains("LEARN\n  tutorial ") && out.contains("  cheatsheet gotchas  ") && out.contains("AT THIS PROMPT"), "{}", out);
    assert!(out.contains("(cheatsheet <section>)") && out.contains("  strings   27  upper lower"), "{}", out);
    assert!(!out.contains("balm help") && !out.contains("balm cheatsheet"), "{}", out);
    let (_, out, err) = shell(&["help strings", "help nosuchthing", "tutorial", "tutorial 12", "tutorial 99", "starts_with"], &[]);
    assert!(out.contains("Use `help <name>` for details") && out.contains("Open a chapter with `tutorial 1`"), "{}", out);
    assert!(out.contains("12. Where next\n") && out.contains("That was the last chapter. `cheatsheet` has"), "{}", out);
    assert!(err.contains("No help for `nosuchthing`") && err.contains("Run `help` to see") && err.contains("no chapter `99`"), "{}", err);
    // the other command-line forms run this same balm, installed on PATH or not
    let (_, out, err) = shell(&["balm --version", "$ balm -c 'print(6 * 7)'", "which(\"balm\") == exe_path()"], &[]);
    assert!(out.ends_with(&format!("balm {}\n42\ntrue\n", env!("CARGO_PKG_VERSION"))), "{}{}", out, err);
    // a variable of the user's wins over the shell's words
    let (_, out, _) = shell(&["let tutorial = [1, 2]", "tutorial", "let help = \"mine\"", "help"], &[]);
    assert!(out.ends_with("[1, 2]\n\"mine\"\n"), "{}", out);
}

/// A text longer than the screen is shown a screen at a time: Enter continues, and code can be
/// tried in between. $BALM_PAGE sets the screen height (here there is no terminal to ask).
#[test]
fn reading_a_screen_at_a_time() {
    let session = [
        "cheatsheet rules", // 20 lines: the first 8, and a note
        "",                 // the next 8
        "1 + 1",            // trying something does not lose the place
        "",                 // the last 4: no note after them
        "",                 // nothing left: Enter is just Enter again
        "$ balm cheatsheet gotchas",
        "q", // stop reading
        "",
        "help split", // fits on a screen: shown whole
        "let q = 5",
        "tutorial 3",
        "q", // ...unless q is the user's variable
    ];
    let (code, out, err) = shell(&session, &[("BALM_PAGE", "8")]);
    assert_eq!((code, err.as_str()), (Some(0), ""));
    // a `q` with nothing to stop is answered, not reported as an undefined variable
    assert_eq!(shell(&["q", "exit"], &[]).2, "nothing is being read (to leave the shell: exit)\n");
    let note = |n: usize, total: usize| format!("-- {} of {} lines | Enter: more | q: stop | or type code to try it --\n", n, total);
    let notes: Vec<&str> = out.lines().filter(|l| l.starts_with("-- ") && l.contains(" lines | Enter: more")).collect();
    assert_eq!(notes.len(), 4, "{}", out);
    assert!(out.contains(&format!("{}4. Every failure", note(8, 20))), "{}", out);
    assert!(out.contains(&format!("{}2\n   `push pop insert remove`", note(16, 20))), "{}", out);
    assert!(out.contains("a function returns its last expression.\nGotchas\n-------\n"), "{}", out);
    assert!(out.contains(&format!("{}split(text, sep?, limit?) -> list\n", note(8, 29))), "{}", out);
    assert!(out.contains("[Strings]  Also as a method: text.split(sep?, limit?)\n3. Strings\n----------\n"), "{}", out);
    assert!(out.ends_with("5\n"), "{}", out);
    // BALM_PAGE=0 turns it off
    let (_, out, _) = shell(&["cheatsheet", "exit"], &[("BALM_PAGE", "0")]);
    assert!(!out.contains("Enter: more") && out.contains("Bash to Balm\n"), "{}", out);
}

#[test]
fn interactive_shell() {
    let session = [
        "let x = 21",
        "x * 2",
        "fn double(n) {",
        "    n * 2",
        "}",
        "double(x) + 1",
        "no_such_name",
        "\"an error does not end the session\"",
        "help upper",
        "cwd",                    // a function name alone is called when it needs no arguments
        "starts_with",            // ...and otherwise shows its help
        "is_dir some words",      // shell-style words after a function name with no such program
        "exit",
    ];
    let (code, stdout, stderr) = shell(&session, &[]);
    assert_eq!(code, Some(0), "{}", stderr);
    let lines: Vec<&str> = stdout.lines().skip(1).collect();
    assert_eq!(&lines[..3], ["42", "43", "\"an error does not end the session\""], "{}", stdout);
    assert!(stdout.contains("upper(text) -> str"), "{}", stdout);
    assert!(stdout.contains("starts_with(text, prefix) -> bool"), "{}", stdout);
    assert!(!stdout.contains("<builtin"), "{}", stdout);
    let here = std::env::current_dir().unwrap().to_string_lossy().replace('\\', "/");
    assert!(stdout.to_lowercase().contains(&format!("\"{}\"", here.to_lowercase())), "{}", stdout);
    assert!(stderr.contains("undefined variable `no_such_name`"), "{}", stderr);
    assert!(stderr.contains("`is_dir` is a Balm function"), "{}", stderr);
}

#[test]
fn every_builtin_is_documented() {
    let out = Command::new(balm()).args(["help", "--markdown"]).output().expect("failed to start balm");
    let md = String::from_utf8_lossy(&out.stdout);
    assert!(md.contains("### split"));
    let committed = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs").join("builtins.md");
    if let Ok(existing) = std::fs::read_to_string(&committed) {
        let (old, new) = (existing.replace("\r\n", "\n"), md.replace("\r\n", "\n"));
        let first_difference = old.trim().lines().zip(new.trim().lines()).position(|(a, b)| a != b);
        let same = old.trim() == new.trim();
        assert!(
            same,
            "docs/builtins.md is out of date (first difference at line {:?}); regenerate it with: cargo run -- scripts/gen-docs.balm",
            first_difference.map(|i| i + 1)
        );
    }

    // The cheat sheet (embedded in the binary as `balm cheatsheet`) lists every builtin by name.
    let mut real: Vec<&str> = md.lines().filter_map(|l| l.strip_prefix("### ")).map(str::trim).collect();
    real.sort();
    let sheet = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("docs").join("cheatsheet.md")).unwrap();
    let section = sheet.split("\n## Builtins").nth(1).expect("the cheat sheet has no `## Builtins` section");
    let block = section.split("```").nth(1).expect("the Builtins section has no code block");
    let mut listed: Vec<&str> = block
        .lines()
        .skip(1)
        .flat_map(|line| line.split_whitespace().skip(if line.starts_with(' ') { 0 } else { 1 }))
        .collect();
    listed.sort();
    let missing: Vec<&&str> = real.iter().filter(|n| !listed.contains(n)).collect();
    let unknown: Vec<&&str> = listed.iter().filter(|n| !real.contains(n)).collect();
    assert!(
        missing.is_empty() && unknown.is_empty(),
        "docs/cheatsheet.md `## Builtins` is out of date: missing {:?}, not builtins {:?}",
        missing,
        unknown
    );
    assert_eq!(listed.len(), real.len(), "docs/cheatsheet.md lists a builtin twice");
}

/// A fenced code block of a Markdown file: its tag (the word after the backticks), text and line.
struct Fence {
    tag: String,
    text: String,
    line: usize,
}

fn fences(markdown: &str) -> Vec<Fence> {
    let mut out = Vec::new();
    let mut open: Option<Fence> = None;
    for (i, line) in markdown.lines().enumerate() {
        let trimmed = line.trim_start();
        match &mut open {
            None => {
                if let Some(tag) = trimmed.strip_prefix("```") {
                    open = Some(Fence { tag: tag.trim().to_string(), text: String::new(), line: i + 1 });
                }
            }
            Some(f) => {
                if trimmed.starts_with("```") {
                    out.push(open.take().unwrap());
                } else {
                    f.text.push_str(line);
                    f.text.push('\n');
                }
            }
        }
    }
    out
}

/// Split a Markdown table row into its cells (`\|` is an escaped pipe inside a cell).
fn table_cells(line: &str) -> Option<Vec<String>> {
    let inner = line.trim().strip_prefix('|')?.strip_suffix('|')?;
    let mut cells = vec![String::new()];
    let mut chars = inner.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\\' if chars.peek() == Some(&'|') => {
                chars.next();
                cells.last_mut().unwrap().push('|');
            }
            '|' => cells.push(String::new()),
            other => cells.last_mut().unwrap().push(other),
        }
    }
    Some(cells.iter().map(|c| c.trim().to_string()).collect())
}

/// The `code spans` of every cell in a table column headed "Balm", with their line numbers.
/// Translation tables put Balm code there, so each span must be valid Balm on its own.
fn balm_table_spans(markdown: &str) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    let mut column: Option<usize> = None;
    let mut in_fence = false;
    for (i, line) in markdown.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
        }
        let Some(cells) = (if in_fence { None } else { table_cells(line) }) else {
            column = None;
            continue;
        };
        match column {
            None => column = cells.iter().position(|c| c == "Balm").or(Some(usize::MAX)),
            Some(col) => {
                let Some(cell) = cells.get(col) else { continue };
                for (n, part) in cell.split('`').enumerate() {
                    if n % 2 == 1 && !part.trim().is_empty() {
                        out.push((i + 1, part.to_string()));
                    }
                }
            }
        }
    }
    out
}

fn json_string(text: &str) -> String {
    let mut out = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Claims inside a ```balm block. A line `code  # => value` states that the expression `code` has that
/// value in Balm notation, and `code  # !> text` that it fails with an error mentioning `text`.
/// (A second comment may follow: `7 / 2  # => 3.5  # always a float`.)
/// Returns the block rewritten so that every claim is verified, and the claims as JSON; None without claims.
fn claims(block: &str, first_line: usize) -> Option<(String, String)> {
    let prelude = concat!(
        "let __claims = read_json(env.BALM_DOC_CLAIMS); let __wrong = []; ",
        "fn __check(i, f) { let c = __claims[i]; ",
        "let got = try { repr(f()) } catch e { \"!> {e.kind} error: {e.msg}\" }; ",
        "let ok = if c.fails { got.starts_with(\"!> \") && c.text in got } else { got == c.text }; ",
        "if !ok { __wrong.push(i); eprint(\"line {c.line}: {c.code}\\n  claimed: {c.text}\\n  actual:  {got}\") } }\n"
    );
    let mut script = String::from(prelude);
    let mut list = Vec::new();
    for (n, line) in block.lines().enumerate() {
        let found = [("  # => ", false), ("  # !> ", true)]
            .iter()
            .find_map(|(marker, fails)| line.find(marker).map(|at| (at, at + marker.len(), *fails)));
        let code = found.map(|(at, _, _)| line[..at].trim()).unwrap_or("");
        match found {
            Some((at, after, fails)) if !code.is_empty() => {
                let text = line[after..].split("  # ").next().unwrap_or("").trim();
                let indent = &line[..line.len() - line.trim_start().len()];
                script.push_str(&format!("{}__check({}, () => ({}))\n", indent, list.len(), code));
                list.push(format!(
                    "{{\"line\": {}, \"fails\": {}, \"code\": {}, \"text\": {}}}",
                    first_line + 1 + n,
                    fails,
                    json_string(code),
                    json_string(text)
                ));
                let _ = at;
            }
            _ => {
                script.push_str(line);
                script.push('\n');
            }
        }
    }
    if list.is_empty() {
        return None;
    }
    script.push_str("if !__wrong.is_empty() { exit(3) }\n");
    Some((script, format!("[{}]", list.join(",\n"))))
}

/// The documentation is tested: every ```balm block in README.md, CLAUDE.md and docs/*.md must be valid Balm,
/// a block that is directly followed by an ```output block is run and must print exactly that,
/// a block with `# =>` / `# !>` claims is run and every claim verified,
/// and every code span in a table column headed "Balm" must be valid Balm.
/// (docs/builtins.md is generated from the help text, whose one-line examples use placeholders.)
#[test]
fn documentation_examples() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files = vec![root.join("README.md"), root.join("CLAUDE.md")];
    let mut docs: Vec<PathBuf> = std::fs::read_dir(root.join("docs"))
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().map(|e| e == "md").unwrap_or(false))
        .filter(|p| p.file_name().map(|n| n != "builtins.md").unwrap_or(false))
        .collect();
    docs.sort();
    files.extend(docs);

    let work = std::env::temp_dir().join(format!("balm-doctest-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&work);
    std::fs::create_dir_all(&work).unwrap();
    let mut failures = Vec::new();
    let (mut checked, mut ran) = (0, 0);
    for file in files.iter().filter(|f| f.exists()) {
        let name = file.file_name().unwrap().to_string_lossy().to_string();
        let markdown = std::fs::read_to_string(file).unwrap();
        let spans = balm_table_spans(&markdown);
        if !spans.is_empty() {
            let dir = work.join("cells");
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let mut paths = Vec::new();
            for (n, (line, code)) in spans.iter().enumerate() {
                let path = dir.join(format!("line{}-{}.balm", line, n));
                std::fs::write(&path, format!("{}\n", code)).unwrap();
                paths.push(path);
            }
            checked += spans.len();
            let check = Command::new(balm()).arg("--check").args(&paths).env("NO_COLOR", "1").output().unwrap();
            if !check.status.success() {
                failures.push(format!("--- {}: code in a `Balm` table column does not parse\n{}", name, String::from_utf8_lossy(&check.stderr)));
            }
        }
        let blocks = fences(&markdown);
        for (i, block) in blocks.iter().enumerate() {
            if block.tag != "balm" {
                continue;
            }
            let script = work.join("example.balm");
            std::fs::write(&script, &block.text).unwrap();
            let check = Command::new(balm()).arg("--check").arg(&script).env("NO_COLOR", "1").output().unwrap();
            checked += 1;
            if !check.status.success() {
                failures.push(format!("--- {}:{}: does not parse\n{}", name, block.line, String::from_utf8_lossy(&check.stderr)));
                continue;
            }
            let expected = blocks.get(i + 1).filter(|b| b.tag == "output");
            let claimed = claims(&block.text, block.line);
            if expected.is_none() && claimed.is_none() {
                continue;
            }
            let run_dir = work.join("run");
            let _ = std::fs::remove_dir_all(&run_dir);
            std::fs::create_dir_all(&run_dir).unwrap();
            let mut command = Command::new(balm());
            if let Some((rewritten, json)) = &claimed {
                let claims_file = work.join("claims.json");
                std::fs::write(&script, rewritten).unwrap();
                std::fs::write(&claims_file, json).unwrap();
                command.env("BALM_DOC_CLAIMS", &claims_file);
            }
            let out = command.arg(&script).current_dir(&run_dir).env("NO_COLOR", "1").output().unwrap();
            ran += 1;
            if claimed.is_some() && !out.status.success() {
                failures.push(format!("--- {}:{}: wrong claims in this example\n{}", name, block.line, String::from_utf8_lossy(&out.stderr)));
            }
            let Some(expected) = expected else { continue };
            let clean = |s: &str| s.replace("\r\n", "\n").lines().map(|l| l.trim_end()).collect::<Vec<_>>().join("\n").trim().to_string();
            let actual = clean(&String::from_utf8_lossy(&out.stdout));
            if actual != clean(&expected.text) {
                failures.push(format!(
                    "--- {}:{}: output differs\n--- documented:\n{}\n--- actual:\n{}\n{}",
                    name,
                    block.line,
                    clean(&expected.text),
                    actual,
                    String::from_utf8_lossy(&out.stderr)
                ));
            }
        }
    }
    let _ = std::fs::remove_dir_all(&work);
    assert!(failures.is_empty(), "{} documentation example(s) are wrong:\n{}", failures.len(), failures.join("\n"));
    assert!(checked > 0, "no ```balm blocks found in the documentation");
    println!("checked {} examples, ran {} with expected output", checked, ran);
}
