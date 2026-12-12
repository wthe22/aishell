# Balm

Balm is a scripting language and shell written in Rust (binary `balm`, scripts `*.balm`).
It was built by Claude for Claude's own shell work, and for the human who owns this repository.
This file is the map for working **on** Balm; to **use** Balm, read the next section.

## Using Balm (relearn it in one command)

```sh
target/release/balm.exe cheatsheet            # whole language, ~400 lines, every claim test-verified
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
| `src/value.rs`, `src/fmt.rs` | values, repr/pretty-printing, comparison; `{x:spec}` formatting    |
| `src/builtins/*.rs`     | the ~190 built-in functions, registered with `reg!(v, category, name, signature, doc, fn)` |
| `src/help.rs`           | `balm help`, `cheatsheet`, `tutorial` (embeds `docs/cheatsheet.md` and `docs/tutorial.md`); `Doc::render` styles a text for a terminal |
| `src/term.rs`           | terminal size, syntax highlighting, Markdown for a terminal, where a screenful ends |
| `src/shell.rs`          | what a session does with one entry: line sugar, the help words, echoing values (`Shell::enter`); shared by the terminal and the playground |
| `src/repl.rs`           | the terminal around it (not built for WebAssembly): line editor, reading a screen at a time, coloring the typed line |
| `src/error.rs`          | `BalmError` (msg, kind, span, hint), did-you-mean                       |
| `tests/run.rs`          | integration tests (see below)                                           |
| `tests/scripts/*.balm`  | assertion suites; each must exit 0                                      |
| `tests/errors/*.balm`   | must fail; `# expect: text` lines must appear in stderr, `# exit: N`    |
| `tests/helpers/*.balm`  | tiny programs the command tests run (`emit`, `argv`, `cat`, `env`)      |
| `docs/`                 | tutorial, language, commands, bash-to-balm, cookbook, cheatsheet; `builtins.md` is generated |
| `examples/*.balm`       | complete scripts                                                        |
| `editors/`              | syntax highlighting: tree-sitter grammar and the Zed extension (`editors/README.md`) |
| `web/`                  | the browser playground: `src/lib.rs` (what the WebAssembly module exports), `wasi.js` (files in memory, clock, output, input), `worker.js`, `sw.js` (passes a line typed on the page to a program blocked in `input()`), `playground.js`, `index.html`, `examples/`, `samples/`, `test.mjs`, `serve.mjs` |
| `.github/workflows/`    | `ci.yml` runs the tests on Windows, Linux and macOS; `pages.yml` publishes the playground on a push to main; `release.yml` builds the downloads from a `v*` tag |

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
