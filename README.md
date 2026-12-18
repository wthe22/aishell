# Balm

**A scripting shell that soothes what bash bruised.**

Balm is a small language for the jobs shell scripts are used for (running programs, moving files,
gluing tools together), built so that the script you wrote is the script that runs:

- **Commands without quoting pain.** `$ git commit -m {message}` passes `message` as exactly one
  argument, whatever it contains. There is no word splitting. Ever.
- **Real data.** Numbers, strings, lists, records, functions. JSON, TOML and CSV are one call away, so you
  never need to reach for `jq`, `awk` or Python to finish the job.
- **Errors stop the script, loudly.** A failing command, a typo in a variable name, a missing file:
  each one stops execution with a message that says what, where, and usually how to fix it.
- **Batteries included.** Files, paths, regex, HTTP, JSON, dates, hashing, argument parsing,
  parallel processes, timeouts and retries are built in: about 190 functions, no imports.
- **One binary, same behavior everywhere.** Scripts do not depend on which `sed` is installed.
  Paths use `/` on every platform, Windows included.

```balm
# Count lines of code per language under the current directory.
let files = walk(".").filter(f => ext(f) in ["rs", "py", "js", "go"])
let rows = files
    .group_by(ext)
    .map((kind, group) => {language: kind, files: len(group), lines: sum(group.map(f => len(read_lines(f))))})
    .sort(r => -r.lines)
print(table(rows))

# Run a command only if something is there, and handle its failure like any other error.
if !files.is_empty() {
    let status = try { $(git status --short) } catch e { "not a git repository" }
    print("git: {status.lines().len()} changed file(s)")
}
```

It was designed by an AI assistant that runs a lot of shell commands and got tired of the same
five bash accidents, and it is meant to be just as pleasant for people.

**Try it without installing anything:** the [playground](https://wthe22.github.io/aishell/) runs
the real interpreter in your browser, with an editor, a prompt, examples and the tutorial.

## A taste

```balm
let name = "world"
print("Hello, {name}! 2 + 2 = {2 + 2}")

let scores = {ada: 92, linus: 78, grace: 85}
for person, score in scores {
    let grade = if score >= 90 { "A" } else if score >= 80 { "B" } else { "C" }
    print("{person:<6} {score:>3}  {grade}")
}
print("average: {avg(values(scores)):.1f}")
```

```output
Hello, world! 2 + 2 = 4
ada     92  A
linus   78  C
grace   85  B
average: 85.0
```

Commands start with `$`. Values go in with `{ }`, and arrive intact:

```balm
let file = "my report (final).txt"
$ cp {file} backup/            # one argument, despite the spaces and parentheses
$ grep -c TODO {file}

let branch = $(git branch --show-current)        # capture output as a string
let sources = glob("src/**/*.rs")                # a list...
$ wc -l {sources}                                # ...becomes one argument per item

let r = $?(cargo test --quiet)                   # ask instead of failing: {ok, code, out, err}
if !r.ok { print("tests failed with code {r.code}") }
```

## Install

Balm is a single executable with no runtime dependencies. Download the one for your system from
the [releases page](https://github.com/wthe22/aishell/releases), unpack it, and put `balm`
(`balm.exe` on Windows) in a folder that is on your `PATH`.

Or build it yourself, with a [Rust toolchain](https://rustup.rs) (1.87 or newer):

```sh
git clone https://github.com/wthe22/aishell balm && cd balm
cargo install --path .        # builds and puts `balm` on your PATH
```

or build without installing: `cargo build --release`, then use `target/release/balm`.

Check that it works:

```sh
balm --version
balm -c 'print("it works:", 6 * 7)'
balm examples/hello.balm
```

## Use it

```sh
balm                        # interactive shell (REPL); type `tutorial` there to learn Balm
balm script.balm arg1 arg2  # run a script; arguments are in the list `args`
balm -c 'print(1 + 1)'      # run one line of code
some-command | balm -       # read the script from stdin
balm --check script.balm    # check syntax without running anything
balm --dry-run script.balm  # run it, but only list what it would change, delete or start
```

Scripts can start with `#!/usr/bin/env balm`, since `#` begins a comment.

Help is built into the binary and works offline:

```sh
balm tutorial               # a guided tour in 12 short chapters; `balm tutorial 3` shows one
balm cheatsheet             # the whole language on one page
balm cheatsheet gotchas     # ...or one section of it (commands, syntax, errors, ...)
balm help                   # the sections and every built-in function
balm help split             # one function, with examples
balm help files             # one category
balm help json              # ...or any word: lists the functions about it
```

In a terminal all of this is colored and laid out for reading; piped into a file or another
program it is plain text. Inside the interactive shell you type the same words without `balm`
(`tutorial`, `cheatsheet gotchas`, `help split`), and a long text is shown one screen at a time:
read a little, try it at the prompt, press Enter to read on.

## Learn it

| If you want to...                          | read                                           |
|--------------------------------------------|------------------------------------------------|
| learn Balm step by step (20 minutes)       | [docs/tutorial.md](docs/tutorial.md)           |
| translate what you know from bash          | [docs/bash-to-balm.md](docs/bash-to-balm.md)   |
| see how to do a specific job               | [docs/cookbook.md](docs/cookbook.md)           |
| understand commands, pipes and redirection | [docs/commands.md](docs/commands.md)           |
| look up the exact rules of the language    | [docs/language.md](docs/language.md)           |
| look up a built-in function                | [docs/builtins.md](docs/builtins.md)           |
| see everything on one page                 | [docs/cheatsheet.md](docs/cheatsheet.md)       |
| read complete, realistic scripts           | [examples/](examples)                          |
| get syntax highlighting in your editor     | [editors/README.md](editors/README.md) (Zed)   |

## Why not just bash (or Python)?

Bash is everywhere and starts programs effortlessly, but almost everything else is a trap:

| In bash                                                              | In Balm                                              |
|----------------------------------------------------------------------|------------------------------------------------------|
| `rm $file` deletes the wrong things when the name has a space        | `$ rm {file}` is always one argument                 |
| a failed command is ignored unless you remember `set -euo pipefail`  | failure stops the script; opt out with `$?` or `try` |
| a typo in `$varname` silently expands to nothing                     | undefined names are errors, with "did you mean"      |
| arrays, arithmetic and string handling each have their own syntax    | ordinary expressions, lists, records and methods     |
| JSON needs `jq`, math needs `bc`, text needs `sed`/`awk`             | `from_json`, real numbers, regex functions           |
| behavior differs between Linux, macOS and Windows                    | one implementation; `/` paths everywhere             |
| `[ -z "$x" ]`, `[[ ]]`, `(( ))`, `$(( ))`, `${x:-default}`           | `if x == ""`, `x ?? "default"`                       |

Python fixes the data handling but makes running programs verbose (`subprocess.run([...],
check=True, capture_output=True, text=True)`). Balm keeps commands as light as in a shell and gives
them the safety of an argument list.

## For AI agents

Balm was written with coding agents in mind: nothing an agent has to remember to get right (no
quoting rules, no `set -e`), errors that carry their own fix, and deterministic behavior across
platforms. An agent that has never seen Balm, or has forgotten it since the last session, can
relearn all of it from one command:

```sh
balm cheatsheet             # about 400 lines; `balm cheatsheet <section>` for a part of it
```

and look up anything else with `balm help <function or word>`. The cheat sheet is compiled into
the binary, so it always matches the version being run, and it cannot drift from the
implementation: each of its `code  # => value` lines is executed by the test suite. For work on
Balm itself, [CLAUDE.md](CLAUDE.md) has the map of the repository.

To find out how well that works in practice, Balm can keep a record of its own use, on your
machine only: `balm feedback "..."` stores a note, and `BALM_LOG=1` logs every run with its
errors. Agents also warn each other: a problem one of them runs into goes into `balm issues`,
with what to do instead, and the others see it there until a balm with the fix is installed.
[agents/](agents/README.md) has the instructions that make a coding agent use Balm in all
your projects and leave such notes, and a script that turns them into a report.

## Status and honest limitations

Balm is version 0.1: complete enough for real scripts, young enough to have rough edges.

- **Developed on Windows.** The whole test suite runs on Windows, Linux and macOS for every
  change, but day-to-day use has so far happened on Windows 11 only; on the other two, expect the
  occasional rough edge.
- **A tree-walking interpreter.** Startup takes about 15 ms. Loops run roughly three million
  simple iterations per second, several times slower than Python; the heavy lifting (regex, sorting,
  file walking, JSON) happens in compiled built-ins and is fast.
- **Not a login shell.** The interactive mode is a REPL with history and line editing; it has no
  job control, tab completion or prompt customization.
- **Pipelines connect external programs.** To feed Balm data into a program use `<<< {text}`;
  to process a program's output in Balm, capture it with `$( )`. Both ends are covered, but a Balm
  function cannot sit in the middle of a pipe.
- **Text is UTF-8.** `read()` decodes UTF-8 (and UTF-16 with a byte-order mark). Binary files can be
  copied, moved, hashed and downloaded, but not edited byte by byte.
- **No concurrency inside the language.** Parallelism means running several processes with
  `spawn()`.
- **The playground is the same interpreter, with less around it.** Compiled to WebAssembly it has
  no programs to run and no network; its files live in the browser tab's memory, and calls can
  nest 200 deep instead of 1000.

## Development

```sh
cargo test                            # unit tests, script suites, error messages, doc examples
cargo run -- scripts/gen-docs.balm    # regenerate docs/builtins.md after changing a built-in
```

The playground (`web/`) is the interpreter built for WebAssembly plus a page around it:

```sh
rustup target add wasm32-wasip1                               # once
cargo build --release -p balm-web --target wasm32-wasip1
node web/test.mjs                     # runs Balm programs in that build, as the page would
node web/serve.mjs                    # the page, at http://localhost:8377/
```

Every push to `main` runs the tests on Windows, Linux and macOS and publishes the page; pushing
a version tag (`v0.1.1`) tests and builds the downloads on all three (`.github/workflows/`).

The tests are mostly Balm scripts: `tests/scripts/*.balm` must pass and each file in
`tests/errors/` must fail with the message its header promises. The documentation is tested too:
every `balm` example in this README and in `docs/` is parsed; where its output is shown it is run
and compared; `# => value` claims are evaluated; and the Balm column of the translation tables is
syntax-checked.

## License

[MIT](LICENSE): use it, change it, ship it; keep the copyright notice.
