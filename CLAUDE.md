# Balm

Balm is a scripting language and shell written in Rust (binary `balm`, scripts `*.balm`).
It was built by Claude for Claude's own shell work, and for the human who owns this repository.
This file is the map for working **on** Balm; to **use** Balm, read the next section.

## Using Balm (relearn it in one command)

```sh
target/release/balm.exe cheatsheet            # whole language, ~500 lines, every claim test-verified
target/release/balm.exe help for              # constructs (for, try, $?) and functions (split) alike
target/release/balm.exe cheatsheet gotchas    # one section: run rules values strings collections
                                              #   syntax commands files-and-data errors builtins gotchas bash-to-balm
target/release/balm.exe help split            # one function;  `help json` searches;  `help` lists all
```

If the binary is missing: `cargo build --release` (about a minute). The cheat sheet is compiled
in, so it always matches the binary. Piped, as you run it, help is plain text; a person in a
terminal gets it colored, and inside the interactive shell types the same words without `balm`
(`tutorial`, `cheatsheet gotchas`, `help split`). The essentials, enough for simple scripts:

```balm
let name = "world"                          # let declares, = assigns; # comments; newline ends a statement
print("hi {name}, {1 + 1}")                 # {expr} interpolates in "double" strings; 'single' is raw
$ git status --short                        # `$ ` runs a program; a non-zero exit stops the script
let files = $(git ls-files).lines()         # $( ) captures stdout as ONE string
let r = $?(cargo test)                      # $?( ) never fails: {ok, code, out, err}
for f in files.filter(f => f.ends_with(".rs")) {
    if !r.ok && "TODO" in read(f) { print(f) }
}
$ cp {files} backup/                        # {x} = exactly one argument; a list = one per item
let cfg = read_json("c.json")?.port ?? 80   # ?. and ?? opt out of missing-field errors
let n = try { int(env.N) } ?? 4             # everything fails loudly unless you say otherwise
```

Traps that bite first: a literal `{` inside a "double-quoted" string starts an interpolation (use
'single quotes' for JSON, regex and code); there is no truthiness (`if xs.is_empty()`); command
output, `args`, `env` values and CSV fields are strings (`int(...)` them); on Windows there is no
`echo`/`dir` program (use `print()`, `ls()`); from PowerShell prefer running a `.balm` file over
`-c` (PowerShell 5.1 strips inner double quotes).

## Commands

```sh
cargo build --release                     # the binary: target/release/balm.exe
cargo test                                # everything: unit tests + tests/run.rs (takes ~10 s)
cargo test --test run documentation_examples -- --nocapture
cargo run -- scripts/gen-docs.balm        # regenerate docs/builtins.md (required after editing any builtin doc)
cargo check --no-default-features         # build without networking (the `net` feature = ureq)
cargo build --release -p balm-web --target wasm32-wasip1   # the browser build (once: rustup target add wasm32-wasip1)
node web/test.mjs                         # run Balm programs in that build, with the page's own glue code
node web/serve.mjs                        # the playground at http://localhost:8377/ (takes the wasm from target/)
```

## Layout

| Path                    | What                                                                    |
|-------------------------|-------------------------------------------------------------------------|
| `src/lib.rs`, `src/main.rs` | the interpreter is a library; the `balm` command is five lines on top of it |
| `src/cli.rs`            | CLI: argument handling, run/check, exit codes (`run_source` is what the playground calls too) |
| `src/lexer.rs`          | tokens, strings and `{}` interpolation, command-line words              |
| `src/parser.rs`, `src/ast.rs` | recursive-descent parser and the AST                              |
| `src/interp.rs`         | tree-walking evaluator: scopes, calls, patterns, operators, commands    |
| `src/exec.rs`           | spawning programs: pipelines, redirects, PATH/PATHEXT lookup, timeouts  |
| `src/json.rs`, `src/toml.rs` | the JSON reader and writer, and the TOML reader (checked against Python's `tomllib` on a few hundred crate manifests when it was written) |
| `src/zip.rs`, `src/xlsx.rs` | reading only: the entries of a zip archive (unpacked with `miniz_oxide`), and on top of that the cells of an Excel workbook, with the few lines of XML reading it needs (checked against a workbook Excel itself wrote when it was written) |
| `src/value.rs`, `src/fmt.rs` | values, repr/pretty-printing, comparison; `{x:spec}` formatting    |
| `src/builtins/*.rs`     | the ~200 built-in functions, registered with `reg!(v, category, name, signature, doc, fn)` |
| `src/help.rs`           | `balm help`, `cheatsheet`, `tutorial` (embeds `docs/cheatsheet.md` and `docs/tutorial.md`); `Doc::render` styles a text for a terminal |
| `src/term.rs`           | terminal size, syntax highlighting, Markdown for a terminal, where a screenful ends |
| `src/shell.rs`          | what a session does with one entry: line sugar, the help words, echoing values (`Shell::enter`); shared by the terminal and the playground |
| `src/repl.rs`           | the terminal around it (not built for WebAssembly): line editor, reading a screen at a time, coloring the typed line |
| `src/error.rs`          | `BalmError` (msg, kind, span, hint), did-you-mean                       |
| `src/dry.rs`            | the dry run (`--dry-run`, `--allow`, `BALM_DRY_RUN`): every function that changes something asks `dry::skip()` where it is about to act |
| `src/vfs.rs`            | the file system as a script sees it: the disk, plus in a dry run what the skipped steps would have changed. Every file function reads through it |
| `src/journal.rs`        | what Balm writes down about its own use: `balm feedback` notes, and the run log that `BALM_LOG` turns on (both in `~/.balm` or `$BALM_HOME`) |
| `src/issues.rs`         | `balm issues`: known problems that agent sessions report to each other, listed until a binary built after the fix runs (`issues.jsonl` there) |
| `scripts/usage-report.balm` | turns those two files into a report (see "The usage experiment" below) |
| `scripts/privacy-check.balm` | run before every commit and push: looks for this machine's paths, names and addresses, and those of the projects in `~/.balm`, in what git would publish |
| `agents/`               | what makes an agent in another project use Balm and leave notes: the skill (`SKILL.md`, and `recreate.md` for re-creating a script in Balm), the pointer for a global instructions file, how to install them |
| `tests/run.rs`          | integration tests (see below)                                           |
| `tests/scripts/*.balm`  | assertion suites; each must exit 0                                      |
| `tests/errors/*.balm`   | must fail; `# expect: text` lines must appear in stderr, `# exit: N`    |
| `tests/helpers/*.balm`  | tiny programs the command tests run (`emit`, `argv`, `cat`, `env`)      |
| `tests/data/`           | the archives and the workbook the tests read, and `make.py`, which writes them (Balm cannot write a zip) |
| `docs/`                 | tutorial, language, commands, bash-to-balm, cookbook, cheatsheet; `builtins.md` is generated |
| `examples/*.balm`       | complete scripts                                                        |
| `editors/`              | syntax highlighting: tree-sitter grammar and the Zed extension (`editors/README.md`) |
| `web/`                  | the browser playground: `src/lib.rs` (what the WebAssembly module exports), `wasi.js` (files in memory, clock, output, input), `worker.js`, `sw.js` (passes a line typed on the page to a program blocked in `input()`), `playground.js`, `index.html`, `examples/`, `samples/`, `test.mjs`, `serve.mjs` |
| `.github/workflows/`    | `ci.yml` runs the tests on Windows, Linux and macOS; `pages.yml` publishes the playground on a push to main; `release.yml` builds the downloads from a `v*` tag |

## The usage experiment

Since 2026-12-12 the owner has other AI sessions, in other repositories on this machine, try
Balm and leave feedback, and "once in a while" starts a session here to evaluate it. Those
sessions read `agents/skill/SKILL.md`; what they leave is in `~/.balm` (outside this repository
on purpose):

- `feedback.jsonl`: notes written with `balm feedback "..."`, prefixed `bug:` `friction:`
  `missing:` `docs:` `good:` `skipped:` `recreated:`.
- `runs.jsonl`: one line per run where `BALM_LOG=1` is set: mode, exit code, the errors shown,
  the text of the program, and for a dry run the number of steps it listed.
- `issues.jsonl`: known problems that sessions warn each other about, `balm issues` (each with
  what to do instead). Unlike a note, an issue is read by the other sessions, so it is the
  queue to work through first.
- `recreated/<project>/*.balm`: scripts of other projects that a session re-created in Balm
  when the owner asked for it ("read `<script>` and try to re-create it with balm"), following
  `agents/skill/recreate.md`.

When asked to evaluate:

```sh
target/release/balm.exe scripts/usage-report.balm          # what is new since the last --mark
target/release/balm.exe scripts/usage-report.balm --full   # with each failed program
target/release/balm.exe scripts/usage-report.balm --mark   # only after the findings are dealt with
```

1. Read the notes first, then the errors grouped by kind. One note is an anecdote; the same
   error shape from several sessions is a finding. A program that failed twice before it worked
   shows what the cheat sheet did not make obvious.
2. **Reading feedback is safe; running it is not.** A logged program or a command quoted in a
   note was written for another directory and another state of the machine. What was harmless
   there can destroy something here: a relative `rm("build")`, a path that exists here with
   other content, a program that is installed here and was not there. So never run a logged
   program, a re-created script or a quoted command as it is, and never in the repository it
   came from. Understand it by reading. Reproduce the problem with a small made-up example in
   an empty directory under the scratch directory. If the logged program itself has to be seen
   in motion, run it there with `BALM_DRY_RUN=1`, read the list, and stop: a dry run still
   reads files and sends GET requests, and it is a preview, not a sandbox.
3. Fix it the usual way (code, test, docs: cheat sheet first). Often the right fix is a better
   error hint or one line under `balm cheatsheet gotchas`, not a new feature. Then close the
   issue with the binary that has the fix, `target/release/balm.exe issues resolve <n> '<what
   changed>'`, never with the installed `balm`: the build time of the binary that resolves is
   what decides which builds stop listing it (`balm issues seen <n> '<why>'` with that binary
   undoes a resolve, and is what a session does when the fix was none). An issue that is not
   Balm's problem (a mistake in
   the script, a duplicate): `balm issues drop <n> '<why>'`.
4. **The log is private and this repository is public.** It holds code and paths from the
   owner's other projects. Never copy any of it into a commit, a test, a doc, an issue or a
   release note: write a made-up example that shows the same thing. Before every commit and
   every push, run `target/release/balm.exe scripts/privacy-check.balm` and fix what it finds.
5. Tell the owner what you found and changed, then `--mark`. If the installed copy that other
   sessions run should get the fixes, reinstall it (`cargo install --path . --locked`) and copy
   `agents/skill/` over the installed skill if it changed: both only when the owner asks
   or has said to keep them current.

When the owner asks in this repository to re-create a script of another project, follow
`agents/skill/recreate.md` like any other session would. The Balm version goes to
`~/.balm/recreated/`, and neither it nor anything of the original comes into this repository.

The tests never touch the real files: `balm_command()` in `tests/run.rs` removes `BALM_LOG` and
points `BALM_HOME` at a temporary directory. Runs made inside this repository are left out of the
report unless `--own` is given.

## The documentation is tested

`documentation_examples` in `tests/run.rs` checks README.md, this file and docs/*.md (not
builtins.md):

- every ```` ```balm ```` block must parse; tag anything else (`sh`, `text`) differently;
- a `balm` block directly followed by an ```` ```output ```` block is run in an empty temp
  directory and its stdout must match;
- a line `expr  # => value` (two spaces before `#`) is a claim: `repr(expr)` must equal the value;
  `expr  # !> text` must fail with an error containing the text;
- in a table whose header has a column `Balm`, every code span in that column must parse.

`every_builtin_is_documented` requires docs/builtins.md to equal `balm help --markdown` and the
`## Builtins` list in the cheat sheet to name every builtin exactly once.

## Conventions

- **Errors are part of the interface.** Every error has a `kind`, points at the source, and
  should carry a `hint` when the fix is knowable. New syntax errors for bash habits get a
  fixture in `tests/errors/`.
- **A behavior change needs three edits:** the code, a test (`tests/scripts` or `tests/errors`),
  and the docs (the cheat sheet first: it is what the next session reads). Then rebuild, because
  the cheat sheet and the tutorial are `include_str!`-ed.
- **A syntax change needs a fourth:** `editors/tree-sitter-balm/grammar.js` (and `src/scanner.c`
  there) repeat what `src/lexer.rs` and `src/parser.rs` accept, for editors. Update them, then
  `tree-sitter generate --abi 14 && tree-sitter test`; `editors/README.md` has the details. A unit
  test in `src/lexer.rs` fails when the two lists of reserved words differ; nothing else is
  checked automatically.
- **Help has two readers.** Piped, it is plain text for programs and AIs and must stay stable.
  In a terminal it is a page for a person: `Doc::render` and `src/term.rs` add color, drop the
  Markdown markup and (in the shell) stop after each screen. Change wording in the text and looks
  in the renderer; `command_line` checks that styling never changes the words.
- **What the docs tell a reader to type must work where they are reading it.** The first
  person to try Balm typed `balm cheatsheet` inside the shell: four spellings, four errors.
  `help_inside_the_shell` pins all of them; `$ balm ...` now always means the running interpreter.
- **Document what was verified, not what was intended.** Probe the binary, then write. The doc
  tests exist because guesses were wrong more than once.
- **Check the help with fresh eyes.** After a larger change, give a subagent nothing but
  `balm cheatsheet` / `balm help` and a few realistic tasks, and ask for every point of friction.
  The first such run (2026-12-11) solved 6 of 6 tasks and still found a dozen traps, all since
  fixed or documented under `balm cheatsheet gotchas`.
- **A function that changes something asks the dry run first.** Call `dry::skip(|| ...)` at the
  place where the change is about to be made, with a line built from the values the change
  uses, tell `vfs` what the step would have done (`vfs::wrote`, `made_dir`, `removed`, `copied`,
  `moved`), and return: in a dry run no line after that may be reached. Add the function to
  `dry_run_lists_what_a_real_run_changes` in `tests/run.rs`, which runs each one dry and for
  real and compares the list with what changed. The owner's rule: the list is for judging a
  script, and a real run that changes anything else is a bug in Balm.
- **A function that looks at the file system asks `vfs`, not `std::fs`** (`vfs::read`, `exists`,
  `is_dir`, `names`, `what`): otherwise a dry run tells the script about the disk and not about
  what its own earlier steps did. The first trials with real scripts (2026-12-13) showed why:
  a file sorter listed a wrong target name, and a script that restored its own backup stopped
  at the second step. `a_dry_run_sees_its_own_steps` runs such sequences dry and for real and
  requires the same printed text.
- **Never test a destructive guard by attacking a real target.** `rm()`'s refusal of home/root/cwd
  is a pure function (`rm_refusal` in `src/builtins/fs.rs`) with unit tests; scripts only try it
  inside their own temp directory.
- **The playground runs this interpreter, not a copy.** `web/` builds the library for
  `wasm32-wasip1`; `cfg!(target_family = "wasm")` marks the few places that differ there (no
  programs: `exec::resolve` says so; no terminal or line editor; `exec::process_id`/`temp_root`
  because the std calls panic; call depth 200, since the stack is the browser's; `os()` is
  `"wasi"`). New code that touches the system must pass `node web/test.mjs` too. The page's
  examples (`web/examples`) are also run natively by `playground_examples`; `test.mjs` fails when
  the lists in `playground.js`/`worker.js` and the directories disagree, or when `pages.yml` does
  not publish a file of the page. Standard input works there without any `cfg`: the worker blocks
  on a synchronous request that `web/sw.js` holds until the page sends the typed line; without
  that service worker (a private window), a program finds its input at its end, as before. To
  triage a report from a browser, ask for what the shell's Info button prints: the build of the
  page, `worker.js` and `sw.js` (`pages.yml` writes the commit over `const BUILD = "dev"`), the
  newest published build (`build.json`), the service worker's state and what the page did since it
  loaded.
- Cross-platform: results use `/` in paths. `ci.yml` runs the suite on Windows, Linux and macOS
  for every push; on this machine only Windows exists, where
  `cargo check --target x86_64-linux-android --no-default-features` at least type-checks the
  `cfg(unix)` code. The first runs on the other two (2026-12-12) found what only a real system
  shows: drive-letter rules applied outside Windows, and macOS's `/usr/bin/cd`. Reading a CI log
  needs a GitHub sign-in, so the workflows copy the end of a failed test log into annotations,
  which are public (`api.github.com/repos/<owner>/<repo>/check-runs/<job id>/annotations`).
- **Releases are built by CI, never by hand.** Set `version` in Cargo.toml, commit, then
  `git tag v<version>` and push the tag: `release.yml` tests on Windows, Linux and macOS and
  attaches a program for each system whose tests passed. Never upload a locally built binary.
- **Git:** commit or push only when asked. Never commit a compiled binary (`.gitignore` covers
  `target/`, `*.exe`, `*.wasm`): Rust embeds the build machine's paths, user name included, in it.
  `editors/zed/setup.balm` writes three ignored, machine-specific things under `editors/zed/`:
  `extension.toml` (it holds a local path), `grammar-repo/` (a private git copy of the grammar,
  because Zed only loads a grammar from a git repository at one commit) and Zed's `grammars/`.
