//! Integration tests: every script in tests/scripts must exit 0, and every script in
//! tests/errors must fail with the message given in its `# expect:` header lines.

use std::path::{Path, PathBuf};
use std::process::Command;

fn balm() -> &'static str {
    env!("CARGO_BIN_EXE_balm")
}

/// The program under test. Whatever this machine has set up for recording Balm's use ($BALM_LOG
/// and $BALM_HOME, see src/journal.rs) must not apply to the tests: they would fill a real log.
fn balm_command() -> Command {
    let mut command = Command::new(balm());
    command.env_remove("BALM_LOG").env("BALM_HOME", std::env::temp_dir().join("balm-test-home"));
    command.env_remove("BALM_DRY_RUN").env_remove("BALM_DRY_ALLOW");
    command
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
        let out = balm_command().arg(f).env("NO_COLOR", "1").output().expect("failed to start balm");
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

/// `balm feedback` keeps a note; with $BALM_LOG every run leaves a line. Both go to $BALM_HOME,
/// which is a temporary directory here: the real one is never touched.
#[test]
fn notes_and_the_run_log() {
    let root = std::env::temp_dir().join(format!("balm-journal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("work")).unwrap();
    let home = root.join("home");
    let run = |home: &Path, log: Option<&str>, args: &[&str], stdin: &str| {
        use std::io::Write;
        let mut command = balm_command();
        command.args(args).current_dir(root.join("work")).env("BALM_HOME", home).env("NO_COLOR", "1");
        if let Some(log) = log {
            command.env("BALM_LOG", log);
        }
        let mut child = command
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("failed to start balm");
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let lines = |path: PathBuf| -> Vec<String> { std::fs::read_to_string(path).unwrap_or_default().lines().map(str::to_string).collect() };
    std::fs::write(root.join("work").join("bad.balm"), "let xs = [1, 2]\nprint(xs[5])\n").unwrap();

    // nothing is written down unless somebody asks
    assert_eq!(run(&home, None, &["-c", "print(1)"], ""), (Some(0), "1\n".to_string(), String::new()));
    assert_eq!(run(&home, Some("0"), &["bad.balm"], "").0, Some(1));
    assert!(!home.exists(), "a run without BALM_LOG must not create {}", home.display());

    // notes: from the arguments, or from stdin
    let (code, out, err) = run(&home, None, &["feedback", "friction:", "no sum()", "for strings"], "");
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(out.starts_with("noted (1 note in ") && out.trim_end().ends_with("feedback.jsonl)"), "{}", out);
    assert!(run(&home, None, &["feedback"], "two\nlines\n").1.starts_with("noted (2 notes in "));
    let (code, out, _) = run(&home, None, &["feedback"], "");
    assert!(code == Some(0) && out.contains("balm feedback <text>") && out.contains("2 notes so far"), "{}", out);
    let notes = lines(home.join("feedback.jsonl"));
    assert_eq!(notes.len(), 2);
    assert!(notes[0].contains(r#""text":"friction: no sum() for strings""#) && notes[0].contains(r#""version":""#), "{}", notes[0]);
    assert!(notes[1].contains(r#""text":"two\nlines""#) && notes[1].contains(r#""cwd":""#), "{}", notes[1]);

    // the log: one line per run, with what failed and the program that failed
    assert_eq!(run(&home, Some("1"), &["-c", "print(args)", "a", "b"], "").0, Some(0));
    let (code, _, err) = run(&home, Some("1"), &["bad.balm", "x"], "");
    assert!(code == Some(1) && err.contains("index error"), "{}", err);
    assert_eq!(run(&home, Some("1"), &["help", "nosuchthing"], "").0, Some(1));
    assert_eq!(run(&home, Some("1"), &["feedback", "a note is not a run"], "").0, Some(0));
    let log = lines(home.join("runs.jsonl"));
    assert_eq!(log.len(), 3, "{:?}", log);
    for (line, parts) in [
        (&log[0], vec![r#""mode":"code""#, r#""args":2"#, r#""exit":0"#, r#""errors":[]"#, r#""source":"print(args)""#]),
        (&log[1], vec![r#""mode":"script","target":"bad.balm","args":1"#, r#""exit":1"#, r#""kind":"index""#, r#""at":"bad.balm:2:7","line":"print(xs[5])""#, r#""source":"let xs = [1, 2]\nprint(xs[5])\n""#]),
        (&log[2], vec![r#""mode":"help","target":"nosuchthing""#, r#""exit":1"#, r#""kind":"help""#]),
    ] {
        for part in parts {
            assert!(line.contains(part), "missing {} in {}", part, line);
        }
    }
    // every line is JSON, and Balm reads its own log
    let check = "print(read_lines(args[0]).map(from_json).map(r => r.mode).join(\" \"))";
    let log_file = home.join("runs.jsonl");
    assert_eq!(run(&home, None, &["-c", check, log_file.to_str().unwrap()], "").1, "code script help\n");

    // $BALM_LOG can name the file
    let elsewhere = root.join("my-log.jsonl");
    assert_eq!(run(&home, Some(elsewhere.to_str().unwrap()), &["-c", "exit(3)"], "").0, Some(3));
    assert!(lines(elsewhere)[0].contains(r#""exit":3"#));

    // a log that cannot be written never changes a run; a note that cannot be kept says so
    let blocked = root.join("a-file");
    std::fs::write(&blocked, "not a directory").unwrap();
    assert_eq!(run(&blocked, Some("1"), &["-c", "print(1)"], ""), (Some(0), "1\n".to_string(), String::new()));
    let (code, out, err) = run(&blocked, None, &["feedback", "x"], "");
    assert!(code == Some(1) && out.is_empty() && err.starts_with("balm: cannot write the note to "), "{}", err);

    let _ = std::fs::remove_dir_all(&root);
}

/// `balm issues`: sessions tell each other about problems of Balm until a balm with the fix is
/// installed. The file is in $BALM_HOME, a temporary directory here.
#[test]
fn known_issues() {
    let home = std::env::temp_dir().join(format!("balm-issues-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    let run = |args: &[&str]| {
        let out = balm_command().args(args).env("BALM_HOME", &home).env("NO_COLOR", "1").output().expect("failed to start balm");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    };
    let issues = || run(&["issues"]).1;

    // none yet: says so, creates nothing, and the cheat sheet has nothing to add
    let (code, out, _) = run(&["issues"]);
    assert!(code == Some(0) && out.starts_with("No known issues in this balm (") && out.contains("balm issues add"), "{}", out);
    assert!(!home.exists());
    assert_eq!(run(&["cheatsheet", "gotchas"]).2, "");

    // a report needs its kind and what to do instead; the kind is kept in lower case
    let (code, _, err) = run(&["issues", "add", "split is odd", "filter"]);
    assert!(code == Some(2) && err.contains("must begin with its kind, `bug:`, `gotcha:` or `docs:`"), "{}", err);
    assert_eq!(run(&["issues", "add", "bug: split is odd", " "]).0, Some(2));
    assert_eq!(run(&["issues", "add", "bug: only one argument"]).0, Some(2));
    let (code, out, _) = run(&["issues", "add", "BUG: split(\",\") of \"\" gives [\"\"]", "add .filter(s => s != \"\")"]);
    assert!(code == Some(0) && out.starts_with("added issue #1"), "{}", out);
    assert!(run(&["issues", "add", "gotcha: a { in a \"double\" string", "single quotes"]).1.starts_with("added issue #2"));
    // the same problem twice is one issue
    let (code, out, _) = run(&["issues", "add", "bug: SPLIT(\",\") of \"\" gives [\"\"]", "x"]);
    assert!(code == Some(0) && out.contains("already known as issue #1"), "{}", out);

    let listed = issues();
    assert!(listed.contains("#1 bug: split(\",\") of \"\" gives [\"\"]\n   instead: add .filter(s => s != \"\")\n   reported "), "{}", listed);
    assert!(listed.contains("#2 gotcha: a { in a \"double\" string"), "{}", listed);
    // whoever reads the cheat sheet is told, on stderr, so that its text stays the same
    let (_, out, err) = run(&["cheatsheet", "gotchas"]);
    assert!(!out.contains("known issues"), "{}", out);
    assert!(
        err.contains("note: 2 known issues of this balm, found by other sessions and not fixed in it yet:\n  #1 bug: split(\",\") of \"\" gives [\"\"]\n     instead: add .filter(s => s != \"\")\n  #2 gotcha:"),
        "{}",
        err
    );

    // run into again, with or without a remark; the latest remark is shown
    assert!(run(&["issues", "seen", "1", "also rsplit"]).1.contains("issue #1 was run into again (1 time)"));
    assert!(run(&["issues", "seen", "#1"]).1.contains("(2 times)"));
    assert!(issues().contains("run into again 2 times, latest remark: also rsplit"));
    let (code, _, err) = run(&["issues", "seen", "9"]);
    assert!(code == Some(2) && err.contains("there is no issue #9"), "{}", err);
    assert_eq!(run(&["issues", "seen", "one"]).0, Some(2));

    // resolved with this binary: it and every later build have the fix, so it is not listed
    assert_eq!(run(&["issues", "resolve", "1", ""]).0, Some(2));
    let (code, out, _) = run(&["issues", "resolve", "1", "split of \"\" is now []"]);
    assert!(code == Some(0) && out.starts_with("issue #1 resolved: taken to be fixed in this balm ("), "{}", out);
    let listed = issues();
    assert!(!listed.contains("#1 ") && listed.contains("#2 "), "{}", listed);
    assert!(run(&["issues", "--all"]).1.contains("fixed in this balm ("));
    // run into with a balm that has that fix: it was no fix, and the issue is open again,
    // whether the session says `seen` or, not seeing it listed, adds it once more
    assert!(run(&["issues", "add", "bug: split(\",\") of \"\" gives [\"\"]", "x"]).1.contains("already known as issue #1"));
    let (code, out, _) = run(&["issues", "seen", "1", "still [\"\"]"]);
    assert!(code == Some(0) && out.contains("(3 times)") && out.contains("it is open again"), "{}", out);
    assert!(issues().contains("resolved on 20") && issues().contains("but run into again with a balm that has that change: not fixed"));
    assert!(run(&["issues", "resolve", "1", "now really"]).1.starts_with("issue #1 resolved"));
    assert!(!issues().contains("#1 "));

    // resolved by a balm built after this one: still listed here, workaround and all
    use std::io::Write;
    let file = home.join("issues.jsonl");
    std::fs::OpenOptions::new()
        .append(true)
        .open(&file)
        .unwrap()
        .write_all(b"{\"date\":\"2030-01-01 10:00:00\",\"op\":\"resolve\",\"id\":2,\"change\":\"documented\",\"built\":4102444800000}\n")
        .unwrap();
    let listed = issues();
    assert!(listed.contains("fixed in Balm's source on 2030-01-01 (documented), after this balm was built: here the workaround still applies"), "{}", listed);

    // dropped: listed nowhere
    assert_eq!(run(&["issues", "drop", "2", ""]).0, Some(2));
    assert!(run(&["issues", "drop", "2", "same as #1"]).1.starts_with("issue #2 dropped"));
    let (code, _, err) = run(&["issues", "seen", "2"]);
    assert!(code == Some(2) && err.contains("issue #2 was dropped on 20") && err.contains("add it again"), "{}", err);
    let (_, out, _) = run(&["issues"]);
    assert!(out.starts_with("No known issues") && out.contains("(2 fixed in it or dropped: `balm issues --all`)"), "{}", out);
    assert!(run(&["issues", "--all"]).1.contains("dropped 20"));
    assert_eq!(run(&["cheatsheet", "gotchas"]).2, "");

    // a command line it does not understand shows what it does understand
    let (code, _, err) = run(&["issues", "list"]);
    assert!(code == Some(2) && err.contains("unknown: balm issues list") && err.contains("balm issues seen <n>"), "{}", err);
    // every line of the file is one event, in JSON, that Balm reads itself
    let ops = run(&["-c", "print(read_lines(args[0]).map(from_json).map(e => e.op).join(\" \"))", file.to_str().unwrap()]).1;
    assert_eq!(ops, "add add seen seen resolve seen resolve resolve drop\n");

    let _ = std::fs::remove_dir_all(&home);
}

/// The examples of the browser playground (web/examples) are ordinary Balm programs: each must
/// run, next to the sample files the page provides (web/samples), with the normal interpreter.
/// A scratch directory for the dry-run tests: `work` (where programs run) holds a few files,
/// `tmp` is where the programs' temporary files go.
struct Lab {
    root: PathBuf,
}

impl Lab {
    fn new(name: &str) -> Lab {
        let root = std::env::temp_dir().join(format!("balm-{}-{}", name, std::process::id()));
        let lab = Lab { root };
        lab.reset();
        lab
    }

    fn reset(&self) {
        let _ = std::fs::remove_dir_all(&self.root);
        let work = self.root.join("work");
        std::fs::create_dir_all(work.join("build").join("sub")).unwrap();
        std::fs::create_dir_all(self.root.join("tmp")).unwrap();
        std::fs::write(work.join("notes.txt"), "one\ntwo\n").unwrap();
        std::fs::write(work.join("app.toml"), "version = \"0.1.0\"\n").unwrap();
        std::fs::write(work.join("build").join("a.o"), "x").unwrap();
        std::fs::write(work.join("build").join("sub").join("b.o"), "y").unwrap();
        // an old modification time, so that touch() makes a difference that can be seen
        let old = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        std::fs::File::options().write(true).open(work.join("notes.txt")).unwrap().set_modified(old).unwrap();
    }

    fn run(&self, args: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String, String) {
        let mut command = balm_command();
        command.args(args).current_dir(self.root.join("work")).env("NO_COLOR", "1");
        for name in ["TMP", "TEMP", "TMPDIR"] {
            command.env(name, self.root.join("tmp"));
        }
        for (name, value) in env {
            command.env(name, value);
        }
        let out = command.stdin(std::process::Stdio::null()).output().expect("failed to start balm");
        (out.status.code(), String::from_utf8_lossy(&out.stdout).into_owned(), String::from_utf8_lossy(&out.stderr).into_owned())
    }

    /// Everything in the directory: path (relative, with `/`) -> what is there.
    fn tree(&self) -> std::collections::BTreeMap<String, String> {
        fn walk(dir: &Path, prefix: &str, out: &mut std::collections::BTreeMap<String, String>) {
            for entry in std::fs::read_dir(dir).unwrap().filter_map(|e| e.ok()) {
                let name = format!("{}{}", prefix, entry.file_name().to_string_lossy());
                let meta = entry.metadata().unwrap();
                #[cfg(unix)]
                let mode = std::os::unix::fs::PermissionsExt::mode(&meta.permissions());
                #[cfg(not(unix))]
                let mode = 0;
                if meta.is_dir() {
                    out.insert(name.clone(), format!("dir {:o}", mode));
                    walk(&entry.path(), &format!("{}/", name), out);
                } else {
                    let text = String::from_utf8_lossy(&std::fs::read(entry.path()).unwrap()).into_owned();
                    out.insert(name, format!("file {:o} {:?} {:?}", mode, meta.modified().unwrap(), text));
                }
            }
        }
        let mut out = std::collections::BTreeMap::new();
        walk(&self.root, "", &mut out);
        out
    }
}

impl Drop for Lab {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// The lines a dry run reports, without their `dry run: ` prefix.
fn dry_lines(stderr: &str) -> Vec<String> {
    stderr.lines().filter_map(|l| l.strip_prefix("dry run: ")).map(str::to_string).collect()
}

#[test]
fn dry_run() {
    let lab = Lab::new("dry");
    let before = lab.tree();
    let last = |n: usize| match n {
        0 => "nothing would have been changed".to_string(),
        1 => "the 1 step listed above was not carried out".to_string(),
        n => format!("the {} steps listed above were not carried out", n),
    };

    // every kind of step is listed and left out; the script goes on as if it had worked, and
    // later steps find what earlier ones would have done (the copy is of the longer notes.txt,
    // the directory is deleted with one file less)
    let program = r#"
print(write("out/report.txt", "hello\n"))
append("notes.txt", "three\n")
mkdir("build")
mkdir("fresh/dir")
print(cp("notes.txt", "backup/"))
print(edit("app.toml", '0.1.0', '0.2.0'))
print(mv("app.toml", "conf/app.toml"))
mv("build/a.o", "objects/")
print(rm("build"), rm("nothing-here"), rm("build"))
touch("notes.txt")
touch("new.txt")
write_json("data.json", {a: 1})
$ balm --version
print("[{$(balm --version)}]")
print($?(balm -c 'exit(3)'))
$ balm --version > log.txt
$ balm --version 2>> err.txt | balm -c 'print(1)'
let p = spawn(["balm", "--version"])
print(wait(p).ok, is_running(p), kill(p))
print(run(["balm", "--version"], {cwd: ".."}).out == "")
print($?(no-such-program-xyz --flag).code)
print("end")
"#;
    for option in ["--dry-run", "-n"] {
        let (code, out, err) = lab.run(&[option, "-c", program], &[]);
        assert_eq!(code, Some(0), "{}", err);
        assert_eq!(
            out,
            "out/report.txt\nbackup/notes.txt\n1\nconf/app.toml\ntrue false false\n[]\n{ok: true, code: 0, out: \"\", err: \"\"}\ntrue false false\ntrue\n127\nend\n"
        );
        let lines = dry_lines(&err);
        let expected = [
            "write out/report.txt (6 bytes, new file)",
            "append to notes.txt (6 bytes)",
            "create directory fresh/dir",
            "copy notes.txt -> backup/notes.txt (file, 14 bytes)",
            "edit app.toml (1 replacement)",
            "move app.toml -> conf/app.toml (file, 18 bytes)",
            "move build/a.o -> objects/a.o (file, 1 byte)",
            "delete build (directory, 1 file)",
            "touch notes.txt",
            "write new.txt (0 bytes, new file)",
            "write data.json (13 bytes, new file)",
            "run balm --version",
            "run balm --version",
            "run balm -c 'exit(3)'",
            "run balm --version > log.txt",
            "run balm --version 2>> err.txt | balm -c 'print(1)'",
            "start balm --version (in the background)",
        ];
        assert_eq!(&lines[..expected.len()], &expected[..], "{}", err);
        assert!(lines[expected.len()].starts_with("run balm --version (in "), "{}", err);
        assert!(lines.last().unwrap().starts_with(&format!("{} (paths are relative to ", last(18))), "{}", err);
        assert_eq!(lines.len(), expected.len() + 2);
        assert_eq!(lab.tree(), before, "a dry run changed something");
    }

    // $BALM_DRY_RUN=1 does the same without the option
    let (code, out, err) = lab.run(&["-c", "print(rm(\"notes.txt\"))"], &[("BALM_DRY_RUN", "1")]);
    assert_eq!((code, out.as_str()), (Some(0), "true\n"));
    assert_eq!(dry_lines(&err)[0], "delete notes.txt (file, 8 bytes)");
    assert_eq!(lab.run(&["-c", "print(rm(\"notes.txt\"))"], &[("BALM_DRY_RUN", "0")]).2, "");
    lab.reset(); // that one was real
    let before = lab.tree();

    // a program that only reads has nothing to list; help and syntax checks are not runs
    assert_eq!(lab.run(&["-n", "-c", "print(len(read(\"notes.txt\")))"], &[]), (Some(0), "8\n".to_string(), format!("dry run: {}\n", last(0))));
    let (code, out, err) = lab.run(&["--dry-run", "help", "rm"], &[]);
    assert!(code == Some(0) && out.starts_with("rm(path) -> bool") && err.is_empty(), "{}{}", out, err);

    // what cannot work fails as in a real run: a program that does not exist, a refused deletion
    let (code, _, err) = lab.run(&["-n", "-c", "$ no-such-program-xyz"], &[]);
    assert!(code == Some(127) && err.contains("command not found: no-such-program-xyz"), "{}", err);
    let (code, _, err) = lab.run(&["-n", "-c", "$ cd build"], &[]);
    assert!(code == Some(127) && err.contains("cd(\"path\")"), "{}", err);
    let (code, _, err) = lab.run(&["-n", "-c", "rm(\".\")"], &[]);
    assert!(code == Some(1) && err.contains("refusing to delete") && err.contains(&last(0)), "{}", err);
    let (code, _, err) = lab.run(&["-n", "-c", "cp(\"nothing-here\", \"x\")"], &[]);
    assert!(code == Some(1) && err.contains("cannot copy 'nothing-here'"), "{}", err);

    // a copy or a move onto something says what is in the way
    let (_, _, err) = lab.run(&["-n", "-c", "cp(\"notes.txt\", \"app.toml\")\nmv(\"notes.txt\", \"build/\")\nmv(\"app.toml\", \"build/a.o\")"], &[]);
    assert_eq!(
        dry_lines(&err)[..3],
        [
            "copy notes.txt -> app.toml (file, 8 bytes; replaces 18 bytes)",
            "move notes.txt -> build/notes.txt (file, 8 bytes)",
            "move app.toml -> build/a.o (file, 8 bytes; replaces 1 byte)"
        ],
        "{}",
        err
    );

    // what the script itself would have written is there for its later steps...
    let (code, out, _) = lab.run(&["-n", "-c", "write(\"x.txt\", \"a\")\nprint(read(\"x.txt\"))"], &[]);
    assert_eq!((code, out.as_str()), (Some(0), "a\n"));
    // ...but not what a program would have made: that step fails, and the error says what kind of run this is
    let (code, _, err) = lab.run(&["-n", "-c", "$ balm -c 'write(\"x.txt\", \"a\")'\nprint(read(\"x.txt\"))"], &[]);
    assert!(code == Some(1) && err.contains("cannot read 'x.txt'"), "{}", err);
    assert!(err.contains("note: this is a dry run. The 1 step before this was only listed, not carried out"), "{}", err);
    let (_, _, err) = lab.run(&["-c", "print(read(\"x.txt\"))"], &[]);
    assert!(!err.contains("dry run"), "{}", err);

    // --allow: commands that begin with these words really run (and a Balm among them is a dry run too)
    let program = "print(\"[{$(balm -c 'print(40 + 2)')}] [{$(balm --version)}]\")\n$ balm -c 'write(\"by-child.txt\", \"x\")'\n$ balm -c 'print(1)' > log.txt\n";
    let (code, out, err) = lab.run(&["--dry-run", "--allow", "balm -c", "-c", program], &[]);
    assert_eq!((code, out.as_str()), (Some(0), "[42] []\n"), "{}", err);
    assert_eq!(
        dry_lines(&err)[..3],
        ["run balm --version", "write by-child.txt (1 byte, new file)", "run balm -c 'print(1)' > log.txt"],
        "{}",
        err
    );
    assert!(dry_lines(&err)[3].starts_with(&format!("{}; 2 allowed commands really ran", last(2))), "{}", err);
    assert_eq!(dry_lines(&err).len(), 4, "{}", err);
    assert_eq!(lab.tree(), before);
    let (code, _, err) = lab.run(&["--allow", "balm -c", "-c", "print(1)"], &[]);
    assert!(code == Some(2) && err.contains("--allow only means something in a dry run"), "{}", err);
    let (code, _, err) = lab.run(&["--dry-run", "--allow"], &[]);
    assert!(code == Some(2) && err.contains("--allow needs the first words of a command"), "{}", err);

    // requests: reading goes out as usual, anything else is listed (nothing listens on port 9)
    if cfg!(feature = "net") {
        let program = "print(fetch(\"http://127.0.0.1:9/x\", {json: {a: 1}}).ok)\nprint(download(\"http://127.0.0.1:9/f.zip\", \"vendor/f.zip\"))\nprint(try { fetch(\"http://127.0.0.1:9/x\", {timeout: 2}) } catch e { e.kind })";
        let (code, out, err) = lab.run(&["-n", "-c", program], &[]);
        assert_eq!((code, out.as_str()), (Some(0), "true\nvendor/f.zip\nnet\n"), "{}", err);
        assert_eq!(
            dry_lines(&err)[..2],
            ["send POST http://127.0.0.1:9/x", "download http://127.0.0.1:9/f.zip -> vendor/f.zip"],
            "{}",
            err
        );
    }

    // the run log says that it was a dry run, and how many steps it listed
    let log = lab.root.join("runs.jsonl");
    lab.run(&["-n", "-c", "rm(\"notes.txt\")\nrm(\"app.toml\")"], &[("BALM_LOG", log.to_str().unwrap())]);
    lab.run(&["-c", "print(1)"], &[("BALM_LOG", log.to_str().unwrap())]);
    let lines: Vec<String> = std::fs::read_to_string(&log).unwrap().lines().map(str::to_string).collect();
    assert!(lines[0].contains(r#""dry_run":2"#) && !lines[1].contains("dry_run"), "{:?}", lines);
}

/// The promise of a dry run: its list is what a real run changes. Each program is run twice in
/// the same starting state, dry and for real, and the list is compared with what really changed.
#[test]
fn dry_run_lists_what_a_real_run_changes() {
    let lab = Lab::new("dry-real");
    let root = lab.root.to_string_lossy().replace('\\', "/");

    // The paths one report line names, relative to the lab: `tmp/...` or `work/...`.
    let named = |line: &str| -> Vec<String> {
        let line = match line.rfind(" (") {
            Some(i) if line.ends_with(')') => &line[..i],
            _ => line,
        };
        let place = |path: &str| -> String {
            let path = path.replace('\\', "/");
            let inside = path.len() > root.len() && path[..root.len()].eq_ignore_ascii_case(&root);
            let rel = if inside { path[root.len() + 1..].to_string() } else { format!("work/{}", path) };
            // temporary names differ from run to run
            match rel.strip_prefix("tmp/balm-") {
                Some(rest) => format!("tmp/balm-X{}", rest.find('/').map(|i| &rest[i..]).unwrap_or("")),
                None => rel,
            }
        };
        if let Some(command) = line.strip_prefix("run ") {
            // a command: only the files its output is sent to are known
            let words: Vec<&str> = command.split(' ').collect();
            return words.windows(2).filter(|w| [">", ">>", "2>", "2>>"].contains(&w[0])).map(|w| place(w[1])).collect();
        }
        for verb in ["write ", "append to ", "create directory ", "create temporary directory ", "create temporary file ", "delete ", "touch ", "edit "] {
            if let Some(path) = line.strip_prefix(verb) {
                return vec![place(path)];
            }
        }
        if let Some(rest) = line.strip_prefix("chmod ") {
            return vec![place(rest.split_once(' ').unwrap().1)];
        }
        if let Some((from, to)) = line.strip_prefix("copy ").and_then(|r| r.split_once(" -> ")) {
            let _ = from;
            return vec![place(to)];
        }
        if let Some((from, to)) = line.strip_prefix("move ").and_then(|r| r.split_once(" -> ")) {
            return vec![place(from), place(to)];
        }
        panic!("a report line this test does not know: {}", line);
    };
    let normal = |tree: std::collections::BTreeMap<String, String>| -> std::collections::BTreeMap<String, String> {
        tree.into_iter()
            .map(|(path, what)| match path.strip_prefix("tmp/balm-") {
                Some(rest) => (format!("tmp/balm-X{}", rest.find('/').map(|i| &rest[i..]).unwrap_or("")), what),
                None => (path, what),
            })
            .collect()
    };

    // an archive from outside the lab: four files and an empty directory
    let unzip = format!("unzip(\"{}/tests/data/sample.zip\", \"unpacked/here\")", env!("CARGO_MANIFEST_DIR").replace('\\', "/"));
    // (the program, how many steps a dry run lists)
    let mut programs = vec![
        (unzip.as_str(), 5),
        ("write(\"out/deep/report.txt\", \"hello\\n\")", 1),
        ("write(\"notes.txt\", \"replaced\")", 1),
        ("append(\"notes.txt\", \"three\\n\")\nappend(\"fresh.log\", \"x\\n\")", 2),
        ("write_lines(\"lines.txt\", [\"a\", \"b\"])\nwrite_json(\"data.json\", {a: 1})", 2),
        ("mkdir(\"fresh/dir\")\nmkdir(\"build\")", 1),
        ("rm(\"build\")\nrm(\"notes.txt\")\nrm(\"nothing-here\")", 2),
        ("cp(\"notes.txt\", \"backup/\")\ncp(\"build\", \"dist/build\")\ncp(\"notes.txt\", \"app.toml\")", 3),
        ("mv(\"app.toml\", \"conf/app.toml\")\nmv(\"build\", \"old/\")", 2),
        ("touch(\"notes.txt\")\ntouch(\"new.txt\")", 2),
        ("edit(\"app.toml\", '0.1.0', '0.2.0')", 1),
        ("let t = tempdir()\nwrite(\"{t}/x.txt\", \"data\")", 2),
        ("tempfile(\".json\")", 1),
        ("$ balm --version > log.txt\n$ balm --version &>> all.txt", 2),
        ("print(read(\"notes.txt\"), ls(\"build\"), exists(\"x\"), glob(\"**/*.o\"), stat(\"app.toml\").size)\ncd(\"build\")\nenv.X = \"1\"", 0),
    ];
    if cfg!(unix) {
        programs.push(("chmod(\"notes.txt\", \"600\")\nchmod(\"app.toml\", \"+x\")", 2));
    }

    for (program, steps) in programs {
        lab.reset();
        let before = normal(lab.tree());
        let (code, printed_dry, err) = lab.run(&["--dry-run", "-c", program], &[]);
        assert_eq!(code, Some(0), "dry run of:\n{}\n{}", program, err);
        assert_eq!(normal(lab.tree()), before, "the dry run changed something:\n{}", program);
        let mut lines = dry_lines(&err);
        lines.pop(); // the last line is the summary
        assert_eq!(lines.len(), steps, "steps listed for:\n{}\n{}", program, err);
        let listed: Vec<String> = lines.iter().flat_map(|l| named(l)).collect();

        let (code, printed, err) = lab.run(&["-c", program], &[]);
        assert_eq!((code, err.as_str()), (Some(0), ""), "real run of:\n{}", program);
        assert_eq!(printed_dry, printed, "the dry run printed something else than the real run:\n{}", program);
        let after = normal(lab.tree());
        let changed: Vec<&String> =
            before.keys().chain(after.keys()).filter(|path| before.get(*path) != after.get(*path)).collect::<std::collections::BTreeSet<_>>().into_iter().collect();

        let under = |path: &str, top: &str| path == top || path.starts_with(&format!("{}/", top));
        for path in &changed {
            // a directory made on the way to a listed path comes with that path
            let made_on_the_way = |top: &String| !before.contains_key(*path) && after[*path].starts_with("dir") && under(top, path);
            assert!(
                listed.iter().any(|top| under(path, top) || made_on_the_way(top)),
                "the real run changed {} but the dry run did not list it:\n{}\nlisted: {:?}",
                path,
                program,
                listed
            );
        }
        for top in &listed {
            assert!(
                changed.contains(&top),
                "the dry run listed {} but the real run did not change it:\n{}\nchanged: {:?}",
                top,
                program,
                changed
            );
        }
    }
}

/// A dry run remembers its own steps: a later step finds what an earlier one would have made,
/// moved or deleted. So a program that reads back what it wrote prints the same in a dry run as
/// in a real one, lists every step, and still changes nothing.
#[test]
fn a_dry_run_sees_its_own_steps() {
    let lab = Lab::new("dry-own");
    let unpack = format!(
        "let z = \"{}/tests/data/sample.zip\"\nlet files = unzip(z, \"u\")\nprint(files, read(\"u/dir/notes.txt\"), ls(\"u\"), is_dir(\"u/empty\"), len(read_lines(\"u/big.txt\")), zip_names(z) == files.map(f => relpath(f, \"u\")))",
        env!("CARGO_MANIFEST_DIR").replace('\\', "/")
    );
    // (the program, how many steps a dry run lists)
    let mut programs = vec![
        // written, copied, added to, read back; a directory is made once
        (
            r#"mkdir("out")
write("out/a.txt", "A")
mkdir("out")
cp("out/a.txt", "out/b.txt")
append("out/b.txt", "B")
append("out/b.txt", "C")
print(read("out/b.txt"), ls("out"), exists("out/a.txt"), is_file("out/b.txt"), is_dir("out"), stat("out/b.txt").size, stat("out").type)
print(walk("."), glob("out/*.txt"), glob("**/b.*"))"#,
            5,
        ),
        // deleted is gone, also for the second rm; what is made again there is empty
        (
            r#"rm("build/a.o")
print(exists("build/a.o"), ls("build"), glob("build/**/*.o"), walk("build"))
rm("build")
print(exists("build"), is_dir("build"), try { ls("build") } catch e { e.kind }, try { read("build/sub/b.o") } catch e { e.kind })
print(rm("build"), try { stat("build") } catch e { e.kind })
mkdir("build")
print(ls("build"), exists("build/sub/b.o"))
write("build/new.o", "n")
print(ls("build"), read("build/new.o"))"#,
            4,
        ),
        // the next free name, as a file sorter picks it; a directory emptied by moves can go
        (
            r#"for f in ["notes.txt", "app.toml", "build/a.o", "build/sub/b.o"] {
    let n = 0
    let target = "sorted/item.txt"
    while exists(target) {
        n += 1
        target = "sorted/item_{n}.txt"
    }
    mv(f, target)
}
print(ls("sorted"), exists("notes.txt"), read("sorted/item_3.txt"))
for d in ["build/sub", "build"] {
    if ls(d).is_empty() { rm(d) }
}
print(exists("build"), ls("."))"#,
            6,
        ),
        // a backup made, put back, and the file rewritten from it
        (
            r#"if !exists("notes.bak") { cp("notes.txt", "notes.bak") }
cp("notes.bak", "notes.txt")
write("notes.txt", read("notes.bak").upper())
print(read("notes.txt"), read_lines("notes.bak"), hash_file("notes.bak") == hash("one\ntwo\n"), hash_file("notes.txt", {length: 3}) == hash("ONE"))
if !exists("notes.bak") { cp("notes.txt", "notes.bak") }"#,
            3,
        ),
        // a directory moved with what is in it, and a part of it moved on
        (
            r#"mv("build", "old/build")
print(walk("old"), read("old/build/a.o"), exists("build"), glob("**/*.o"), is_dir("old"))
mv("old/build/sub", "sub2")
print(walk("old", {dirs: true}), walk("sub2"), read("sub2/b.o"))
cp("old", "copy")
rm("old")
print(walk("copy"), exists("old"), read("copy/build/a.o"))
mv("copy/build/a.o", "copy/build/A.O")
print(ls("copy/build"))"#,
            5,
        ),
        // edited and rewritten files read as they would be
        (
            r#"edit("app.toml", '0.1.0', '0.2.0')
print(read_toml("app.toml").version)
write_json("d/x.json", {a: [1, 2]})
print(read_json("d/x.json").a)
write_lines("notes.txt", read_lines("notes.txt").reverse())
print(read("notes.txt"), grep("tw", "notes.txt").map(m => m.line), grep("0\\.2", ".").map(m => m.file))
touch("empty.txt")
print(read("empty.txt") == "", stat("empty.txt").size)"#,
            4,
        ),
        // cd into a directory that an earlier step makes
        (
            r#"mkdir("gen/deep")
cd("gen/deep")
write("x.txt", "x")
print(cwd().ends_with("work/gen/deep"), ls("."), abspath("x.txt").ends_with("work/gen/deep/x.txt"), exists("../../notes.txt"), read("../../notes.txt"))
cd("..", () => {
    print(cwd().ends_with("work/gen"), ls("."), glob("**/*.txt"), relpath("deep/x.txt"))
})
print(cwd().ends_with("work/gen/deep"))
cd("../..")
print(cwd().ends_with("work"), ls("gen/deep"), exists("notes.txt"))
print(try { cd("gen/nowhere") } catch e { e.kind })"#,
            2,
        ),
        // a temporary directory
        (
            r#"let t = tempdir()
write("{t}/a.txt", "1")
print(ls(t).map(basename), read("{t}/a.txt"), is_dir(t))
let f = tempfile(".json")
print(read(f) == "", exists(f))"#,
            3,
        ),
        // an archive unpacked: its files can be read back
        (unpack.as_str(), 5),
        // what a program would write is there, though not readable
        ("$ balm --version > v.txt\nprint(exists(\"v.txt\"), is_file(\"v.txt\"), ls(\".\").contains(\"v.txt\"))", 1),
    ];
    if cfg!(unix) {
        programs.push(("write(\"run.sh\", \"echo hi\")\nchmod(\"run.sh\", \"+x\")\nprint(exists(\"run.sh\"))", 2));
    }
    for (program, steps) in programs {
        lab.reset();
        let before = lab.tree();
        let (code, printed_dry, err) = lab.run(&["--dry-run", "-c", program], &[]);
        assert_eq!(code, Some(0), "dry run of:\n{}\n{}", program, err);
        assert_eq!(lab.tree(), before, "the dry run changed something:\n{}", program);
        let mut lines = dry_lines(&err);
        lines.pop(); // the last line is the summary
        assert_eq!(lines.len(), steps, "steps listed for:\n{}\n{}", program, err);

        let (code, printed, err) = lab.run(&["-c", program], &[]);
        assert_eq!((code, err.as_str()), (Some(0), ""), "real run of:\n{}", program);
        assert_eq!(printed_dry, printed, "the dry run printed something else than the real run:\n{}", program);
        assert_ne!(lab.tree(), before, "the real run changed nothing:\n{}", program);
    }

    // a module the script writes can be imported
    lab.reset();
    let program = "write_lines(\"m.balm\", ['let n = 41', 'fn up(x) { return x + 1 }'])\nlet m = import(\"m.balm\")\nprint(m.up(m.n))";
    std::fs::write(lab.root.join("work").join("main.balm"), program).unwrap();
    let (code, out, err) = lab.run(&["--dry-run", "main.balm"], &[]);
    assert_eq!((code, out.as_str()), (Some(0), "42\n"), "{}", err);
    assert!(!lab.root.join("work").join("m.balm").exists());

    // An allowed program really runs, but not "in" a directory that is not there yet: it would
    // run somewhere else and answer for the wrong place.
    lab.reset();
    let program = "print(\"[{$(balm -c 'print(cwd().ends_with(\"work\"))')}]\")\nmkdir(\"gen\")\ncd(\"gen\")\nprint(\"[{$(balm -c 'print(1)')}]\")\nprint(run([\"balm\", \"-c\", \"print(1)\"]).out == \"\")\ncd(\"..\")\nprint(\"[{$(balm -c 'print(2)')}]\")\nprint(run([\"balm\", \"-c\", \"print(3)\"], {cwd: \"gen\"}).out == \"\", run([\"balm\", \"-c\", \"print(3)\"], {cwd: \"build\"}).out)";
    let (code, out, err) = lab.run(&["--dry-run", "--allow", "balm -c", "-c", program], &[]);
    assert_eq!((code, out.replace("\r\n", "\n").as_str()), (Some(0), "[true]\n[]\ntrue\n[2]\ntrue 3\n"), "{}", err);
    let lines = dry_lines(&err);
    assert_eq!(
        lines[..4],
        [
            "create directory gen",
            "run balm -c 'print(1)' (allowed, but not started: gen is only there in a real run)",
            "run balm -c 'print(1)' (allowed, but not started: gen is only there in a real run)",
            "run balm -c 'print(3)' (in gen) (allowed, but not started: gen is only there in a real run)",
        ],
        "{}",
        err
    );

    // what only a real run can know is said, not guessed
    lab.reset();
    let (code, _, err) = lab.run(&["--dry-run", "-c", "$ balm --version > v.txt\nprint(read(\"v.txt\"))"], &[]);
    assert_eq!(code, Some(1));
    assert!(err.contains("io error: cannot read 'v.txt': this is a dry run, and only a real run can tell what is in it (a program would write it)"), "{}", err);
    // a file of a size that is not kept in memory is known by its size
    let big = "let block = \"x\".repeat(1024 * 1024)\nfor i in range(70) { append(\"big.bin\", block) }\nprint(stat(\"big.bin\").size, exists(\"big.bin\"))\nprint(try { read(\"big.bin\") } catch e { e.msg })";
    let (code, out, err) = lab.run(&["--dry-run", "-c", big], &[]);
    assert_eq!(code, Some(0), "{}", err);
    assert_eq!(out.replace("\r\n", "\n"), "73400320 true\ncannot read 'big.bin': this is a dry run, and only a real run can tell what is in it (it is larger than a dry run keeps in memory)\n");
    assert!(!lab.root.join("work").join("big.bin").exists());
}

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
        let out = balm_command()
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
        let out = balm_command().arg(f).env("NO_COLOR", "1").output().expect("failed to start balm");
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
        let out = balm_command().args(args).env("NO_COLOR", "1").output().expect("failed to start balm");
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
        let out = balm_command().args(args).env_remove("NO_COLOR").env("FORCE_COLOR", "1").output().expect("failed to start balm");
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
    // `balm run script.balm` is `balm script.balm`, as other tools have it; alone, it says what to type
    let script = std::env::temp_dir().join(format!("balm-run-word-{}.balm", std::process::id()));
    std::fs::write(&script, "print(\"ran\", args)").unwrap();
    let (code, out, err) = run(&["run", script.to_str().unwrap(), "a"]);
    assert_eq!((code, out.as_str()), (Some(0), "ran [\"a\"]\n"), "{}", err);
    let _ = std::fs::remove_file(&script);
    let (code, _, err) = run(&["run"]);
    assert_eq!(code, Some(2));
    assert!(err.contains("to run a script, name its file: balm script.balm"), "{}", err);
    // what a thing is called elsewhere leads to the function that does it here
    for (word, function) in [("include", "import(path)"), ("xlsx", "read_xlsx(path)"), ("tally", "inc(record, key, by?)"), ("setdefault", "push_to(record, key, ...items)")] {
        let (code, out, _) = run(&["help", word]);
        assert!(code == Some(0) && out.starts_with(function), "help {}: {}", word, out);
    }
    assert!(run(&["help", "zip"]).1.contains("For a zip archive see zip_names(), read_zip() and unzip()"));
    // a search may be several words, and looks below the first sentence when nothing has them there
    let (code, out, _) = run(&["help", "time zone"]);
    assert!(code == Some(0) && out.contains("date(format?, timestamp?, zone?)"), "{}", out);
    let (_, out, _) = run(&["help", "offset"]);
    assert!(out.contains("date(format?, timestamp?, zone?)") && out.contains("hash_file(path, options?)"), "{}", out);
    let (_, out, _) = run(&["help", "json"]);
    assert!(out.contains("from_json(") && !out.contains("tempfile("), "{}", out);
    assert_eq!(run(&["help", "no such thing anywhere"]).0, Some(1));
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

/// Windows PowerShell 5.1 puts a byte order mark in front of what it pipes into a program. It
/// says how the text is encoded and is not part of the answer, the text or the script.
#[test]
fn a_byte_order_mark_on_stdin_is_dropped() {
    use std::io::Write;
    use std::process::Stdio;
    let piped = |args: &[&str], stdin: &str| {
        let mut child = balm_command().args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().expect("failed to start balm");
        child.stdin.take().unwrap().write_all(stdin.as_bytes()).unwrap();
        let out = child.wait_with_output().unwrap();
        (out.status.code(), String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n"), String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n"))
    };
    let (_, out, err) = piped(&["-c", "print(repr(input()), repr(input()), repr(input()))"], "\u{feff}Y\nsecond\n");
    assert_eq!(out, "\"Y\" \"second\" null\n", "{}", err);
    // only at the very start: later it is text like any other
    let (_, out, _) = piped(&["-c", "print(len(input()), len(input()))"], "a\n\u{feff}b\n");
    assert_eq!(out, "1 2\n");
    let (_, out, _) = piped(&["-c", "print(repr(read_stdin()))"], "\u{feff}all of it\n");
    assert_eq!(out, "\"all of it\\n\"\n");
    let (_, out, _) = piped(&["-c", "print(confirm(\"sure?\"))"], "\u{feff}yes\n");
    assert_eq!(out, "true\n");
    let (code, out, err) = piped(&["-"], "\u{feff}print(\"a script\")\n");
    assert_eq!((code, out.as_str()), (Some(0), "a script\n"), "{}", err);
    let (code, out, err) = piped(&["-i"], "\u{feff}1 + 1\n");
    assert!(code == Some(0) && out.trim_end().ends_with("\n2"), "{}{}", out, err);
}

/// Type these lines into the interactive shell; returns (exit code, stdout, stderr).
fn shell(lines: &[&str], env: &[(&str, &str)]) -> (Option<i32>, String, String) {
    use std::io::Write;
    use std::process::Stdio;
    let mut child = balm_command()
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
    // the gotchas grow with every finding, so their length is not pinned here: q stopped after 8 lines
    assert!(notes[2].starts_with("-- 8 of ") && out.contains(&format!("{}\nsplit(text, sep?, limit?) -> list\n", notes[2])), "{}", out);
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
    let out = balm_command().args(["help", "--markdown"]).output().expect("failed to start balm");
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
            let check = balm_command().arg("--check").args(&paths).env("NO_COLOR", "1").output().unwrap();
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
            let check = balm_command().arg("--check").arg(&script).env("NO_COLOR", "1").output().unwrap();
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
            let mut command = balm_command();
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
