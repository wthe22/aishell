# Running commands

Starting other programs is what a shell is for, and it is where Balm differs most from bash.
This page covers everything: the four command forms, how a command line turns into arguments,
pipes and redirection, the environment, failures, timeouts and background processes.

The short version:

```balm
$ git add {files}                      # run it; stop the script if it fails
let head = $(git rev-parse HEAD)       # run it and capture what it prints
let r = $?(git diff --quiet)           # run it and ask how it went: {ok, code, out, err}
```

Contents: [The four forms](#the-four-forms) · [From text to arguments](#from-text-to-arguments) ·
[Wildcards](#wildcards) · [Pipes](#pipes) · [Redirection](#redirection) ·
[Environment and directory](#environment-and-working-directory) · [Failure](#failure) ·
[Time limits](#time-limits) · [Background processes](#background-processes) ·
[run()](#run-the-function-form) · [Which program runs](#which-program-runs) ·
[The interactive shell](#the-interactive-shell) · [Not supported](#not-supported-on-purpose)

Some examples below use a tiny helper so that they can actually be run and checked:
`show` prints the arguments it receives, as a list.

## The four forms

|                           | fails the script on a non-zero exit | never fails; you inspect the result |
|---------------------------|-------------------------------------|-------------------------------------|
| **output goes to the terminal** | `$ cmd args`                  | `$? cmd args`                       |
| **output is captured**          | `$(cmd args)`                 | `$?(cmd args)`                      |

- **`$ cmd args`** is the everyday form: the program's output appears as it is produced, the
  program can read the keyboard, and if it exits with a non-zero code the script stops. The line
  form needs a space after the `$`.
- **`$(cmd args)`** returns the program's standard output as a string, with trailing newlines
  removed. Error output still goes to the terminal. A non-zero exit is an error.
- **`$?(cmd args)`** captures both streams and never raises an error, not even when the program
  does not exist. It returns a record:

  | field  | meaning                                                          |
  |--------|------------------------------------------------------------------|
  | `ok`   | `true` if the exit code was 0                                    |
  | `code` | the exit code (127 if the program was not found)                 |
  | `out`  | standard output, trailing newlines removed                       |
  | `err`  | error output, trailing newlines removed                          |

- **`$? cmd args`** shows the output like `$` but returns the same record (with empty `out` and
  `err`) instead of failing.

All four are expressions and can be used anywhere a value can:

```balm
let show = [exe_path(), "-c", "print(args)"]     # the helper: prints its arguments

let line = $({show} captured text)
print("got: {line}")
print($({show} a b).len(), [$({show} 1), $({show} 2)])

let result = $?({show} hello)
print(result.ok, result.code, result.out)

if $?(no-such-program --version).ok { print("installed") } else { print("not installed") }
```

```output
got: ["captured", "text"]
10 ['["1"]', '["2"]']
true 0 ["hello"]
not installed
```

The line form ends at the end of the line, at a `;`, or at the `}` that closes the block it is
in, so `if ready { $ make install }` works on one line. It does *not* end at a `,` or `)`: as a
function argument or list item, use the parenthesized forms `$( )` and `$?( )`. To continue a long command on the next
line, end the line with a backslash:

```balm
$ docker run --rm \
    --volume {cwd()}:/work \
    --env MODE=test \
    my-image:latest
```

## From text to arguments

A command is a sequence of **words** separated by spaces. The first word is the program, the
rest are its arguments. What matters is how a word is built, and there are only four building
blocks:

| You write              | The program receives                                                        |
|------------------------|-----------------------------------------------------------------------------|
| `plain-text`           | the text as it is; `\` is an ordinary character (so `C:\dir\file` just works) |
| `"double quoted"`      | one piece of text; escapes and `{ }` interpolation work as in any Balm string |
| `'single quoted'`      | one piece of text, completely literal                                         |
| `{expression}`         | the value of any Balm expression                                              |

Pieces written next to each other join into one word: `--output={dir}/report.txt`,
`pre"mid dle"post`.

### Values are never split

`{value}` always produces **exactly one argument**, whatever the value contains: spaces, quotes,
newlines, wildcards, dollar signs, an empty string. Balm passes the argument list straight to the
operating system; no shell ever re-reads it.

```balm
let show = [exe_path(), "-c", "print(args)"]

let title = "Q3 report (final) *draft*"
let empty = ""
$ {show} {title} {empty} --name={title} {40 + 2} {true}
```

```output
["Q3 report (final) *draft*", "", "--name=Q3 report (final) *draft*", "42", "true"]
```

Strings pass through unchanged; numbers and booleans are converted to text. `null` and records
are errors, because passing the word "null" to a program is never what you meant:

```text
type error: null cannot be used as a command argument
hint: provide a fallback with `??`, e.g. {name ?? "default"}, or skip the argument with an empty list: {[]}
```

### A list is several arguments

When `{expression}` is a *whole word* and its value is a list, each item becomes one argument.
An empty list contributes nothing at all. This replaces bash arrays, `"$@"` and `xargs`:

```balm
let show = [exe_path(), "-c", "print(args)"]

let files = ["a.txt", "notes for me.txt"]
let verbose = false
let extra = if verbose { ["--verbose"] } else { [] }      # an optional argument
$ {show} {extra} --files {files} --upper {files.map(upper)}

let command = ["git", "log", "--oneline"]                 # a whole command line kept in a list
print(len(command))                                       # ...could be run with:  $ {command} -n 5
```

```output
["--files", "a.txt", "notes for me.txt", "--upper", "A.TXT", "NOTES FOR ME.TXT"]
3
```

A list inside a larger word (`--files={files}`) is an error; join it yourself:
`--files={files.join(",")}`.

### What needs quoting

Because values go in through `{ }`, you rarely write special characters literally. When you do,
these have a meaning in a command and must be quoted (with either kind of quote) to be passed
as text:

| Character           | Meaning when unquoted                                          |
|---------------------|----------------------------------------------------------------|
| space, tab          | separates words                                                |
| `"` `'`             | start a quoted piece                                           |
| `{` `}`             | interpolation; an unmatched `}` ends the command               |
| `\|`                | pipe                                                           |
| `<` `>`             | redirection                                                    |
| `;`                 | ends the command                                               |
| `#` at the start of a word | starts a comment (in the middle, as in `a#b`, it is literal) |
| `*`                 | wildcard, see below                                            |
| `~` at the start of a word | your home directory                                      |
| `(` `)` `$` `` ` `` `&` | not allowed unquoted: Balm reports them with a hint, since they are almost always a bash habit (`$VAR`, `$(...)`, `&&`, `&`) |

Everything else is literal, including `?`, `[`, `]`, `!`, `=`, `:`, `@`, `%`, `+`, `,` and `\`.
An `&` inside a word (`https://example.com/?a=1&b=2`) is fine too.

```balm
let show = [exe_path(), "-c", "print(args)"]
$ {show} 'a;b' "x | y" '*' '{' a#b [abc]? 100%
$ {show} C:\temp\file.txt https://example.com/?q=1&lang=en
$ {show} "it's" 'say "hi"' "tab:\t|" 'raw \t {untouched}'
```

```output
["a;b", "x | y", "*", '{', "a#b", "[abc]?", "100%"]
['C:\temp\file.txt', "https://example.com/?q=1&lang=en"]
["it's", 'say "hi"', "tab:\t|", 'raw \t {untouched}']
```

(The output is in Balm notation, which shows a string with single quotes when it contains a
backslash, double quote or brace.)

Note that there is no backslash-escaping in bare words: `a\ b` is two arguments, `a\` and `b`.
Use quotes for a space.

## Wildcards

In a bare word, `*` matches any part of a file name and `**` matches any number of directories.
The word is replaced by the matching paths, sorted. Matching is done by Balm, so it works the
same on every platform.

```balm
$ wc -l src/*.rs
$ cp docs/**/*.md {backup_dir}/
$ ls {project}/build/*.log            # interpolated parts are literal; only the typed * is a wildcard
```

- **No match is an error** (`no files match ...`), not a literal `*.rs` passed to the program.
  If "no files" is a normal case, get the list first: `let logs = glob("*.log")`, check it, then
  pass `{logs}`.
- A `*` inside quotes or inside an interpolated value is never a wildcard.
- Files whose names start with `.` are matched only when the pattern spells out the dot (`.*`).
- Only `*` and `**` are special. `?` and `[abc]` are plain characters in commands; the
  `glob()` function supports them when you need them.
- A leading `~` or `~/` in a bare word is replaced by your home directory.

## Pipes

`a | b | c` connects the standard output of each program to the standard input of the next. The
programs run concurrently and data streams between them, so large outputs are fine.

```balm
$ git log --format=%an | sort | uniq -c | sort -rn
let top = $(du -a . | sort -rn | head -n 5).lines()
```

**A pipeline fails if any stage fails.** Its exit code is that of the last stage that exited
non-zero. (In bash this is `set -o pipefail`, off by default, and the source of many scripts that
"succeed" after `curl | tar` downloaded an error page.) With `$?( )` you get that code in the
record instead of an error.

A stage killed for writing into a closed pipe (as in `yes | head -n 1` on Unix) is not counted
as a failure.

Pipes connect programs to programs. For the two ends that involve Balm data there are better
tools than a pipe:

```balm
let show = [exe_path(), "-c", "print(read_stdin().upper())"]

let names = ["ada", "grace"]
$ {show} <<< {names}                     # Balm data into a program: a here-string
let shouted = $({show} <<< "quiet").trim()   # a program's output into Balm: capture
print(shouted.lower())
```

```output
ADA
GRACE

quiet
```

## Redirection

| Syntax          | Effect                                                                         |
|-----------------|--------------------------------------------------------------------------------|
| `> file`        | write standard output to the file (replacing it)                               |
| `>> file`       | append standard output to the file                                             |
| `2> file`       | write error output to the file; `2>> file` appends                             |
| `&> file`       | write both to the file; `&>> file` appends                                     |
| `2>&1`          | send error output to wherever standard output goes (a file, a pipe, a capture) |
| `< file`        | read standard input from the file                                              |
| `<<< value`     | use a value as standard input: text gets a final newline; a list is one line per item |

The target is a word like any other, so `{ }` works and paths with spaces need no special care:
`> {out_dir}/{name}.log`. Missing parent directories of an output file are created.

To discard output, redirect it to `/dev/null`, to `NUL`, or to `{null}`; all three work on every
platform.

```balm
$ make > build.log 2>&1                 # everything into one file
$ make &> build.log                     # the same
$ cargo build 2> {null}                 # hide error output
let both = $(some-tool --check 2>&1)    # capture standard and error output together
$ sort < unsorted.txt > sorted.txt
$ python analyze.py <<< {to_json(data)}
```

In a pipeline, `<` and `<<<` belong on the first command and `>`, `>>`, `&>` on the last; `2>`
and `2>&1` can be used on any stage.

There are no here-documents (`<<EOF`). Use a here-string with a triple-quoted string instead,
which also gives you interpolation and sane indentation:

```balm
let user = "ada"
$ sqlite3 app.db <<< """
    INSERT INTO users (name) VALUES ('{user}');
    SELECT count(*) FROM users;
    """
```

## Environment and working directory

Programs started by Balm inherit its environment variables and its working directory.

```balm
print(env.HOME ?? env.USERPROFILE)       # read; a variable that is not set is null
env.LANG = "C"                           # set, for this script and everything it starts
env.DEBUG = null                         # unset
if "CI" in env { print("running in CI") }

$ TZ=UTC LC_ALL=C date                   # set variables for one command only
$ API_KEY={key} node deploy.js           # values can be interpolated, and are never split
```

`cd(path)` changes the working directory for the rest of the script; `cd(path, fn)` changes it
only while the function runs and always changes back, even when something inside fails:

```balm
cd("backend", () => {
    $ cargo test
})
let version = cd("frontend", () => $(npm pkg get version))
```

There is no `export`, `source` or `alias`: `env.NAME = value` is the export, and Balm functions
replace aliases. `$ cd dir` is an error with a hint, because a child process cannot change its
parent's directory.

## Failure

A command that exits non-zero raises an error of kind `command`. Uncaught, it stops the script,
and the script exits with that same code:

```text
command error: command failed with exit code 2: grep -q needle 'my file.txt'
 --> check.balm:4:1
  |
4 | $ grep -q needle {file}
  | ^^^^^^^^^^^^^^^^^^^^^^^
hint: to handle failures yourself, use `$?` (returns {ok, code, out, err}) or try/catch
```

Three ways to deal with a failure, from most to least common:

```balm
# 1. The exit code is an answer, not an accident: ask.
if $?(grep -q TODO notes.txt).ok {
    print("there is work to do")
}

# 2. You want the result either way.
let r = $?(cargo test)
print("tests {if r.ok { "passed" } else { "failed with code {r.code}" }}")

# 3. Recover from a failure somewhere in a larger block.
try {
    $ npm ci
    $ npm run build
} catch e {
    eprint("build failed: {e.msg}")     # e.code is the exit code, e.cmd the argument list
    exit(1)
}
```

A program that cannot be found is the same kind of error, with code 127. For names that are shell
built-ins rather than programs (`cd`, `export`, `source`, `echo` on Windows, ...) the message
says what to use in Balm.

## Time limits

`timeout(seconds, fn)` runs a function and, if it has not finished in time, kills the command it
is waiting for and raises an error of kind `timeout`. It works around any code, not just a single
command, and limits nest.

```balm
timeout(120, () => { $ cargo test })

let answer = try {
    timeout(5, () => $(slow-service --query status))
} catch e {
    if e.kind != "timeout" { throw e }
    "unknown"
}
```

`retry(times, fn, delay)` calls a function until it succeeds, waiting `delay` seconds after the
first failure and doubling the wait each time (up to one minute):

```balm
retry(5, () => { $ curl --fail --silent -o data.json https://example.com/data.json }, 2)
```

## Background processes

A `$` command waits for the program to finish. To start a program and carry on, use `spawn`,
which takes the command as a list and returns a handle:

```balm
let server = spawn(["python", "-m", "http.server", "8000"])
defer kill(server)                       # make sure it is stopped when the script ends

sleep(1)
$ curl --silent http://localhost:8000/ -o {null}
print("server running: {is_running(server)}, pid {pid(server)}")
```

`wait(process)` blocks until it exits and returns the usual `{ok, code, out, err}` record (`out`
and `err` are filled when you spawned it with `{capture: true}`). That makes running jobs in
parallel a three-liner:

```balm
let hosts = ["alpha", "beta", "gamma"]
let jobs = hosts.map(h => spawn(["ping", "-c", "1", h], {capture: true}))
let results = jobs.map(wait)
for [host, r] in zip(hosts, results) {
    print("{host}: {if r.ok { "up" } else { "down" }}")
}
```

To limit how many run at once, spawn them in batches with `chunk()`; see
[examples/parallel-jobs.balm](../examples/parallel-jobs.balm).

## run(): the function form

`run(argv, options)` runs a command given as a list and returns the `{ok, code, out, err}`
record, like `$?( )`. Use it when you need options that the `$` syntax does not have:

```balm
let r = run(["git", "status", "--short"], {cwd: "../other-repo"})
run(["npm", "test"], {timeout: 300, check: true, capture: false})
let out = run(["python", "-"], {stdin: "print(6 * 7)", env: {PYTHONUTF8: "1"}}).out
```

| Option     | Meaning                                                                  |
|------------|--------------------------------------------------------------------------|
| `cwd`      | working directory for this command only                                  |
| `env`      | record of variables to set (a null value removes the variable)           |
| `stdin`    | text to feed to the program                                              |
| `timeout`  | seconds; raises a `timeout` error and kills the program when exceeded    |
| `check`    | `true` = raise an error on a non-zero exit, like `$`                     |
| `capture`  | `false` = show the output instead of capturing it                        |

## Which program runs

- The first word is looked up on `PATH`. On Windows the usual executable extensions (`.exe`,
  `.cmd`, `.bat`, and the rest of `PATHEXT`) are tried, so `$ npm install` finds `npm.cmd`.
- A word containing a path separator (`./tool`, `bin/tool`, `C:\tools\x.exe`) is run as given.
- A file ending in `.balm` is run with Balm itself, on every platform: `$ ./deploy.balm staging`.
- The name `balm` is always the Balm that is running your script, whether or not one is installed
  on `PATH`: `$ balm other.balm --flag` starts a second interpreter of the same version.
- `which("name")` returns the full path that would be run, or `null`.
- `cd`, `export`, `unset`, `alias`, `source`, `exit` and `read` are never run as programs, even
  where one exists (macOS has a `/usr/bin/cd`): a program can change only its own directory and
  variables, never those of the script that started it. Balm reports `command not found` and
  names the function to use instead, such as `cd("path")` or `env.NAME = "value"`.
- **No shell is involved.** Shell built-ins, aliases and shell functions do not exist as
  programs. If you really want a shell to interpret a string, say so explicitly:

  ```balm
  $ bash -c {script_text}
  $ cmd /c dir
  $ powershell -NoProfile -Command {ps_code}
  ```

## The interactive shell

In the interactive shell (`balm` with no arguments), a few conveniences apply to what you type at
the prompt, and never to scripts:

- A line whose first word is not a Balm name but is a program on your `PATH` runs as a command,
  as if you had typed `$` in front: `git status`, `cargo build`.
- A function name followed by shell-style words also runs the *program* of that name, if there
  is one: `ls -la`, `rm old.txt`, `grep -rn TODO src`. (With parentheses it is the Balm function:
  `ls("src")`.) If no such program exists, Balm says so and shows how to call the function.
- A function name on its own is called when it needs no arguments (`ls`, `cwd`, `date`, `now`);
  any other function name on its own shows that function's help.
- `cd some/dir` works without parentheses and quotes; `cd` alone goes to your home directory.
- `help`, `cheatsheet` and `tutorial` are answered by the shell itself: `help split`,
  `cheatsheet gotchas`, `tutorial 3`. The command-line spellings mean the same thing there
  (`balm help split`, `$ balm cheatsheet`), so whatever the documentation says to type works.
- A text longer than the screen stops after each screenful. Press Enter on an empty line to read
  on, or `q` to stop. You can also type code to try what you just read: the text keeps its
  place, and Enter continues it afterwards. Set `BALM_PAGE=0` to switch this off, or
  `BALM_PAGE=30` to choose the number of lines yourself.

Everything else is ordinary Balm: `let x = $(hostname)`, `x.upper()`.
Ctrl-C interrupts the running command or loop without leaving the shell; `exit` or Ctrl-D leaves.

The line you are typing is syntax-highlighted as you type it. Help texts, echoed values and
error messages are colored when they go to a terminal, and plain when they are piped or
redirected. `NO_COLOR=1` turns the colors off everywhere; `FORCE_COLOR=1`
keeps them on when piping.

## Dry run

`balm --dry-run script.balm` (or `-n`) runs a script without letting it change anything. Reading
and computing happen as usual; every step that would change something is written to stderr as
one line and left out, and the script goes on as if the step had worked. Its later steps find
what the earlier ones would have done, so the list is the list of a real run:

```text
$ balm --dry-run release.balm 0.2.0
dry run: run git status --short
dry run: edit app.toml (1 replacement)
dry run: delete dist (directory, 2 files)
dry run: run cargo build --release
dry run: write dist/VERSION (6 bytes, new file)
dry run: run git tag v0.2.0
released 0.2.0
dry run: the 6 steps listed above were not carried out (paths are relative to /home/me/app)
```

The list is the point: it is what a real run would touch, there to be read before the real run
is made. Paths inside the directory the run started in are shown relative to it (also after a
`cd()` in the script), all others in full.

- **What is listed:** files written (`write`, `write_lines`, `write_json`, `append`, `edit`,
  `touch`, `tempfile`), directories made (`mkdir`, `tempdir`), `rm`, `cp`, `mv`, `chmod`,
  `download`, a `fetch` that is not a GET or HEAD, and every program: `$`, `$( )`, `$?( )`,
  `run()` and `spawn()`, with the files their output is redirected to. A step that would change
  nothing (`mkdir` of a directory that exists, `rm` of a path that does not) is not listed.
- **What still happens:** everything that only reads (`read`, `ls`, `glob`, `grep`, a GET
  request), printing, `sleep()`, and what only concerns the running script (`cd()`, `env.X = ...`).
- **What a skipped step returns:** what it returns when it works. `rm` gives true, `write` and
  `cp` their path, `edit` its count; captured output is `""`, and `$?( )` and `run()` give
  `{ok: true, code: 0, out: "", err: ""}`.
- **What still fails:** whatever Balm checks before it acts. A program that does not exist is
  `command not found` (with the same hints), `rm` refuses what it always refuses, `cp` and `mv`
  need their source, `edit` must find its text. The exit code is the one of a real run that got
  as far.
- **The dry run remembers its own steps.** After `mkdir("out")` the directory is there for
  `exists`, `ls`, `glob` and `cd`; a file the script wrote, copied or moved reads back with the
  content it would have; what it deleted is gone. So a script that numbers files until a name
  is free, or makes a backup and reads it again, lists the same steps and prints the same text
  as in a real run. This holds for Balm's own functions; a program that `--allow` lets run
  looks at the disk, where nothing has changed. While the script is in a directory that is not
  there yet (`mkdir` then `cd`), such a program is listed and not started: it would answer for
  another place.
- **What it cannot know** is what a program or a download would have produced. A file that a
  command's output is redirected to (or `download()` saves) is known to be there, and reading it
  fails with `only a real run can tell what is in it`. A branch on a skipped command's output
  sees `""`, and a file a skipped program would have made is missing: such an error ends with a
  note that this is a dry run. The list up to that point is still right. (A file of more than
  64 MB that the script writes is also only known by its size.)

Balm cannot know what a program does, so by default none is started. Name the ones that only
read, before the script, and they really run:

```sh
balm --dry-run --allow "git status" --allow "git ls-files" release.balm 0.2.0
```

A command is allowed when it begins with those words (`git status --short` is; `git push` is
not), a pipeline when all of its commands are and nothing is redirected to a file. A Balm
started that way is a dry run too. Allowing a command is your word that it changes nothing:
Balm starts it as it is.

`BALM_DRY_RUN=1` in the environment makes every run a dry run, however Balm is started. The
dry run is a preview and not a sandbox: it lists what Balm
itself would do, with one line per program whatever that program then does. That the list is
what a real run changes is tested function by function (run both ways, results compared); a
difference is a bug worth reporting. Balm's own notes and log (below) are written as usual.

## Feedback, known issues and the run log

Balm can write down how it is used, for whoever improves it. These records are files on your own
machine, in `~/.balm` (or the directory named by `BALM_HOME`); nothing is ever sent anywhere.

- `balm feedback "text"` keeps a note in `feedback.jsonl`, with the time, the Balm version and
  the directory it was left from. A long note can come from stdin (`balm feedback < note.txt`);
  `balm feedback` alone says where the notes are and how many there are.
- With `BALM_LOG=1` in the environment, every run adds one line to `runs.jsonl`: what was run
  (a script, `-c` code, a help topic), how long it took, its exit code, the errors it showed and
  the text of the program. `BALM_LOG=path/to/file` logs to that file instead. It is off unless
  you set it, and it never changes a run: a line that cannot be written is dropped.
- `balm issues` lists the known problems of the balm you run, in `issues.jsonl`: things other
  sessions ran into, each with what to do instead. It is how one agent warns the next between
  finding a problem and getting a balm with the fix. `balm cheatsheet` prints them after its
  text, on stderr, when there are any: whoever reads it is about to write Balm.

  ```text
  balm issues add 'bug: split(",") of "" gives [""]' 'add .filter(s => s != "")'
  balm issues seen 3 'also with rsplit'    # you ran into #3 too
  balm issues resolve 3 'split of "" is now []'
  balm issues drop 3 'same as #1'          # not a problem of Balm
  balm issues --all                        # also the fixed and dropped ones
  ```

  The kind (`bug:`, `gotcha:` or `docs:`) comes first, and the same problem reported twice is
  one issue. `resolve` belongs to whoever fixes Balm and is run with a balm that has the fix: it
  records when that binary was built, so it and every later build stop listing the issue, while
  an older one (an installed copy that has not been reinstalled yet) keeps showing it with its
  workaround. `seen` from a balm that should have the fix means it was no fix: the issue is open
  again for everyone (which is also how a mistaken `resolve` is undone). Error messages never
  mention issues: most errors are the script's own, and stderr of a script stays what the script
  caused. The file only grows, one event per line, so sessions writing at the same time do not
  lose each other's lines.

Both files hold one JSON record per line, so Balm reads them itself:

```balm
let runs = read_lines(join_path(home(), ".balm/runs.jsonl")).map(from_json)
print(runs.filter(r => r.exit != 0).map(r => r.errors.map(e => e.kind)).flatten().count_by())
```

`scripts/usage-report.balm` in Balm's repository turns them into a report; `agents/` there
describes how to have a coding agent use Balm and leave such notes. The log contains the
programs that were run and the paths they ran in: treat it as private.

## Not supported, on purpose

Each of these produces an error that explains the Balm way, so you do not need to memorize the
list.

| Bash                         | Why not, and what to write                                               |
|------------------------------|--------------------------------------------------------------------------|
| `$VAR`, `${VAR}`             | variables are `{name}`; environment variables are `{env.NAME}`           |
| `` `cmd` ``, nested `$(cmd)` inside a command | capture first: `let x = $(cmd)`, then use `{x}`; or `{$(cmd)}` |
| `a && b`                     | just write two lines: a failure already stops the script                 |
| `a \|\| b`                   | `if !$?(a).ok { $ b }`, or `try { $ a } catch { $ b }`                   |
| `cmd &`                      | `spawn([...])`                                                           |
| `<<EOF` here-documents       | `<<< """ ... """`                                                        |
| `2>&1 > file` ordering tricks | `&> file`                                                               |
| process substitution `<(cmd)` | capture to a variable or a `tempfile()`                                 |
| `$?`, `$!`, `$$`             | `$?(cmd).code`, `pid(process)`, `pid()`                                  |
| word splitting, `IFS`, `"$@"` | not needed: values are never split; lists splice                        |
