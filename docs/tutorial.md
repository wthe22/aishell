# Balm tutorial

This tutorial takes you from zero to writing useful scripts in about twenty minutes. It assumes
you have used a command line before; it does not assume you know bash well (if you do, keep
[bash-to-balm.md](bash-to-balm.md) open in another tab).

Every example on this page is tested: the code is run and its output compared with what you see
here, so you can trust it and paste it.

Contents: [1. Running Balm](#1-running-balm) ·
[2. Values and variables](#2-values-and-variables) ·
[3. Strings](#3-strings) ·
[4. Lists and records](#4-lists-and-records) ·
[5. Decisions and loops](#5-decisions-and-loops) ·
[6. Functions](#6-functions) ·
[7. Running commands](#7-running-commands) ·
[8. Files](#8-files) ·
[9. When things go wrong](#9-when-things-go-wrong) ·
[10. Data: JSON, CSV, regex](#10-data-json-csv-regex) ·
[11. A complete script](#11-a-complete-script) ·
[12. Where next](#12-where-next)

## 1. Running Balm

Start the interactive shell by running `balm` with no arguments. Type an expression and Balm
prints its value:

```text
$ balm
balm> 6 * 7
42
balm> "hello".upper()
"HELLO"
balm> git status --short
 M README.md
balm> cwd
"C:/Users/ada/projects/site"
balm> help upper
upper(text) -> str
...
balm> exit
```

In the interactive shell (and only there) you can type a program's name directly, as with
`git status` above, and a function's name on its own calls it (`cwd`, `ls`) or shows its help.
In a script, commands always start with `$`, which you will meet in section 7.

The shell is also the most comfortable place to read about Balm. Type `tutorial` to see the
chapters of this tutorial and `tutorial 2` to read one; `cheatsheet` shows the whole language on
one page, and `help split` explains a function. A long text stops after each screen: press Enter
on an empty line to read on, and try things at the prompt in between.

To write a script, put code in a file ending in `.balm` and run it:

```balm
# hello.balm: everything after a `#` is a comment
print("Hello from a script!")
print("I was given these arguments:", args)
```

```text
$ balm hello.balm one "two words"
Hello from a script!
I was given these arguments: ["one", "two words"]
```

For a quick one-liner there is `balm -c 'print(2 ** 10)'`.

Two things to remember from this section: `print()` shows things, and when you are stuck,
`balm help <anything>` (or just `help split` inside the interactive shell) tells you about it.

## 2. Values and variables

`let` creates a variable. A plain `=` changes one that already exists.

```balm
let count = 3
let price = 4.5
let name = "tea"
let ready = true
let nothing = null

count = count + 1
count += 1
print(count, price, name, ready, nothing)
print(type(count), type(price), type(name), type(ready), type(nothing))
```

```output
5 4.5 tea true null
int float str bool null
```

Balm is strict where bash is sloppy. Each of these is an error that stops your script, instead
of a silent surprise three steps later:

```text
print(cuont)        # name error: undefined variable `cuont`  (hint: did you mean `count`?)
total = 5           # error: cannot assign to undefined variable `total` (hint: let total = ...)
"3 items" + 4       # type error: cannot apply `+` to str and int
if count { }        # type error: `if` condition must be a bool, got int
```

Arithmetic works the way a calculator does. `/` always gives a decimal number; use `//` when you
want a whole number.

```balm
print(7 + 2, 7 - 2, 7 * 2)
print(7 / 2, 7 // 2, 7 % 2, 2 ** 10)
print(round(2 / 3, 2), max(3, 9, 4), abs(-5))
```

```output
9 5 14
3.5 3 1 1024
0.67 9 5
```

## 3. Strings

Double-quoted strings can contain values: anything inside `{ }` is evaluated and inserted.
Add `:` and a format to control how it is shown.

```balm
let user = "ada"
let files = 1234
let ratio = 0.4567
print("User {user} has {files} files")
print("Shouting: {user.upper()}! Next year: {2026 + 1}")
print("Formatted: {files:,} files, {ratio:.1%} done, pi = {3.14159:.2f}")
print("Aligned: [{user:<8}] [{user:>8}] [{user:^8}] [{42:05}]")
```

```output
User ada has 1234 files
Shouting: ADA! Next year: 2027
Formatted: 1,234 files, 45.7% done, pi = 3.14
Aligned: [ada     ] [     ada] [  ada   ] [00042]
```

Single-quoted strings are *raw*: no escapes, no interpolation. They are perfect for Windows
paths and regular expressions. Triple quotes hold several lines, and the indentation of the
block is removed for you.

```balm
print('C:\Users\ada\notes.txt is {not} touched')
print("A tab:\tand a literal brace: \{")

let message = """
    Dear {"reader"},
      this text keeps its inner indentation
    but not the indentation of the code around it.
    """
print(message)
```

```output
C:\Users\ada\notes.txt is {not} touched
A tab:	and a literal brace: {
Dear reader,
  this text keeps its inner indentation
but not the indentation of the code around it.

```

Strings come with the functions you would expect. Any function can be called "method style":
`text.upper()` means exactly the same as `upper(text)`.

```balm
let line = "  name = Balm ; version = 0.1  "
print(line.trim().split(";").map(trim))
print("report.final.pdf".replace(".", "_", 1), "report.pdf".ends_with(".pdf"))
print("a,b,,c".split(","), "one two  three".split())
print(len("héllo"), "hello"[0], "hello"[-1], "hello"[1..3])
print("=".repeat(20))
```

```output
["name = Balm", "version = 0.1"]
report_final.pdf true
["a", "b", "", "c"] ["one", "two", "three"]
5 h o el
====================
```

## 4. Lists and records

A **list** is an ordered sequence. A **record** is a set of named fields, like a JSON object.
Together they can describe almost any data.

```balm
let fruits = ["apple", "banana", "cherry"]
fruits.push("date")
print(fruits, len(fruits))
print(fruits[0], fruits[-1], fruits[1..3])
print("banana" in fruits, fruits.index_of("cherry"))

let user = {name: "Ada", langs: ["en", "fr"], admin: false}
user.admin = true
user.email = "ada@example.com"
print(user.name, user.langs[0], user["email"])
print(keys(user))
```

```output
["apple", "banana", "cherry", "date"] 4
apple date ["banana", "cherry"]
true 2
Ada en ada@example.com
["name", "langs", "admin", "email"]
```

Asking for something that is not there is an error, because that is nearly always a bug. When
"missing" is a normal case, say so with `?.` (give me null instead) and `??` (use this if null):

```balm
let config = {port: 8080}
print(config?.host)
print(config?.host ?? "localhost")
print(config.get("timeout", 30))
print([10, 20].get(5) ?? "no such item")
```

```output
null
localhost
30
no such item
```

The real power is in transforming lists. These functions take a small function written as
`x => expression`:

```balm
let nums = [5, 3, 8, 1, 9, 2]
print(nums.map(n => n * 10))
print(nums.filter(n => n > 4))
print(nums.sort(), nums.sort().reverse())
print(sum(nums), min(nums), max(nums), avg(nums))
print(nums.any(n => n > 8), nums.all(n => n > 0), nums.find(n => n > 5))

let people = [
    {name: "Ada", team: "eng", age: 36},
    {name: "Linus", team: "eng", age: 28},
    {name: "Grace", team: "ops", age: 45},
]
print(people.filter(p => p.age > 30).map(p => p.name))
print(people.sort(p => p.age).map(p => p.name))
print(people.group_by(p => p.team).map((team, members) => "{team}: {len(members)}"))
print(table(people))
```

```output
[50, 30, 80, 10, 90, 20]
[5, 8, 9]
[1, 2, 3, 5, 8, 9] [9, 8, 5, 3, 2, 1]
28 1 9 4.666666666666667
true true 8
["Ada", "Grace"]
["Linus", "Ada", "Grace"]
["eng: 2", "ops: 1"]
name   team  age
-----  ----  ---
Ada    eng    36
Linus  eng    28
Grace  ops    45
```

Note that `sort`, `map`, `filter` and friends return a *new* list and leave the original alone;
only a few functions change a list in place (`push`, `pop`, `insert`, `remove`).

## 5. Decisions and loops

`if` needs a real condition (`true` or `false`), and it is an expression: it produces a value,
so you can use it on the right-hand side of `let`.

```balm
let temperature = 23
if temperature > 30 {
    print("hot")
} else if temperature > 15 {
    print("pleasant")
} else {
    print("cold")
}

let label = if temperature % 2 == 0 { "even" } else { "odd" }
print(label)
print(temperature > 15 && temperature < 30, !(temperature == 23), temperature < 0 || temperature > 20)
```

```output
pleasant
odd
true false true
```

`for` walks over lists, records, ranges and strings. Ask for two names to also get the index
(or, for a record, the value). To take apart a list of pairs, use a pattern instead:
`for [name, score] in pairs { }`.

```balm
for fruit in ["apple", "banana"] {
    print("I like {fruit}")
}
for i, fruit in ["apple", "banana"] {
    print("{i}: {fruit}")
}
for key, value in {host: "example.com", port: 443} {
    print("{key} -> {value}")
}
for n in 1..4 {          # 1, 2, 3   (use 1..=4 to include the 4)
    print(n * n)
}

let countdown = 3
while countdown > 0 {
    countdown -= 1
    if countdown == 1 { continue }      # `break` and `continue` work as usual
    print("countdown at {countdown}")
}
```

```output
I like apple
I like banana
0: apple
1: banana
host -> example.com
port -> 443
1
4
9
countdown at 2
countdown at 0
```

`match` compares one value against several possibilities, top to bottom:

```balm
fn describe(code) {
    match code {
        200 => "ok"
        301 | 302 => "redirect"
        400..500 => "your mistake"
        n if n >= 500 => "their mistake ({n})"
        _ => "no idea"
    }
}
print([200, 302, 404, 503, 7].map(describe))
```

```output
["ok", "redirect", "your mistake", "their mistake (503)", "no idea"]
```

## 6. Functions

Define a function with `fn`. The value of its last expression is what it returns; use `return`
to leave early. Parameters can have defaults, and `...rest` collects any extra arguments.

```balm
fn greet(name, greeting = "Hello") {
    "{greeting}, {name}!"
}

fn average(first, ...others) {
    let all = [first] + others
    sum(all) / len(all)
}

fn first_word(text) {
    if text.trim() == "" { return null }
    text.split()[0]
}

print(greet("Ada"), greet("Ada", "Welcome back"))
print(average(4), average(1, 2, 3, 4))
print(first_word("  lorem ipsum"), first_word("   "))
```

```output
Hello, Ada! Welcome back, Ada!
4.0 2.5
lorem null
```

Small functions are often written inline as lambdas, and functions are ordinary values: you can
store them, pass them around, and they remember the variables around them.

```balm
let double = x => x * 2
let add = (a, b) => a + b
let shout = text => {
    let loud = text.upper()
    loud + "!"
}
print(double(21), add(2, 3), shout("hey"))

fn make_counter() {
    let count = 0
    () => {
        count += 1
        count
    }
}
let next = make_counter()
next()
next()
print("called {next()} times")

# your own functions can be called method style too
fn initials(name) { name.split().map(w => w[0]).join(".") + "." }
print("grace brewster hopper".upper().initials())
```

```output
42 5 HEY!
called 3 times
G.B.H.
```

`let` can take values apart, which pairs nicely with functions that return several things:

```balm
let [first, second, ...rest] = [1, 2, 3, 4, 5]
let {name, age = 0} = {name: "Ada"}
print(first, second, rest, name, age)

let [big, small] = [5, 12, 7, 3].partition(n => n > 6)
print(big, small)
```

```output
1 2 [3, 4, 5] Ada 0
[12, 7] [5, 3]
```

## 7. Running commands

This is where Balm earns its keep. A line that starts with `$` runs a program:

```balm
$ git status --short
$ cargo build --release
print("both commands succeeded, or we would not be here")
```

Three rules cover almost everything:

**Rule 1: `{value}` inserts a value as exactly one argument.** It does not matter whether it
contains spaces, quotes, stars or dollar signs. Nothing is split and nothing is reinterpreted, so
there is nothing to quote "just in case".

```balm
let file = "holiday photos/beach (1).jpg"
let message = "fix: don't crash on *.tmp files"
$ cp {file} backup/
$ git commit -m {message}
$ convert {file} -resize 50% small-{basename(file)}
```

**Rule 2: a list becomes several arguments.** One per item, and an empty list adds none. This is
how you build up options without string gymnastics.

```balm
let sources = glob("src/**/*.c")
let flags = ["-O2", "-Wall"]
if env.DEBUG != null { flags.push("-g") }
$ gcc {flags} -o app {sources}
```

**Rule 3: a failing command stops the script.** If `cargo build` fails, the next line does not
run: the script ends with the same exit code. There is nothing to switch on first.

When you want the output rather than just the effect, wrap the command in `$( )`. You get a
string with the final newline removed; split it with `.lines()` when you expect several.

```balm
let branch = $(git branch --show-current)
let changed = $(git diff --name-only).lines()
print("on {branch} with {len(changed)} changed files")
let commits = int($(git rev-list --count HEAD))
```

When failure is an expected answer rather than a disaster, ask with `$?`. It never fails; it
gives you a record to inspect.

```balm
let r = $?(ping -c 1 example.com)       # {ok: true/false, code: 0, out: "...", err: "..."}
if r.ok {
    print("online")
} else {
    print("offline (exit code {r.code})")
}

if $?(git diff --quiet).ok { print("nothing to commit") }
```

Pipes and redirection look familiar:

```balm
$ cat access.log | grep ERROR | sort | uniq -c > errors.txt
$ make 2> build-errors.log
$ make &> everything.log
$ sort < names.txt >> sorted.txt

let report = "line one\nline two"
$ wc -l <<< {report}                    # feed a string (or a list of lines) to a program
```

In a pipeline, *any* stage failing counts as a failure (bash calls this `pipefail`, and makes
you ask for it).

Environment variables live in `env`. Reading one that is not set gives `null`, so `??` supplies
a default. To set a variable for a single command, write it in front, as in a shell.

```balm
let editor = env.EDITOR ?? "vi"
env.RUST_BACKTRACE = "1"                # set it for everything this script runs from now on
env.RUST_BACKTRACE = null               # unset it
$ NODE_ENV=production npm run build     # just for this one command
```

Changing directory is a function, and it has a form that changes back automatically:

```balm
cd("projects/website")
cd("frontend", () => {
    $ npm install
    $ npm test
})                                      # back in projects/website here, even if a command failed
```

There is more (timeouts, background processes, what exactly counts as a word) in
[commands.md](commands.md). If you type a bash habit that Balm does not have, such as `$VAR`,
`&&` or a backtick, the error message tells you what to write instead.

## 8. Files

Reading and writing files takes one call each. Paths always use `/`, on Windows too.

```balm
let dir = tempdir()          # a fresh, empty directory for this example
defer rm(dir)                # `defer` runs when the script ends, even if it fails halfway

write("{dir}/notes/todo.txt", "buy milk\nwrite docs\n")      # creates notes/ as needed
append("{dir}/notes/todo.txt", "sleep\n")

let lines = read_lines("{dir}/notes/todo.txt")
print(lines)
print(read("{dir}/notes/todo.txt").count("\n"), "lines")

write_json("{dir}/config.json", {name: "demo", retries: 3})
print(read_json("{dir}/config.json").retries + 1)

print(exists("{dir}/notes"), is_file("{dir}/notes"), is_dir("{dir}/notes"))
print(ls(dir).map(basename))
cp("{dir}/notes/todo.txt", "{dir}/backup/")                 # trailing slash: copy *into* backup/
mv("{dir}/config.json", "{dir}/settings.json")
print(walk(dir).map(f => relpath(f, dir)))
print(stat("{dir}/settings.json").size, "bytes")
```

```output
["buy milk", "write docs", "sleep"]
3 lines
4
true false true
["config.json", "notes"]
["backup/todo.txt", "notes/todo.txt", "settings.json"]
37 bytes
```

Finding files and taking paths apart:

```balm
let path = "projects/site/index.final.html"
print(basename(path), dirname(path), ext(path), stem(path))
print(with_ext(path, "md"), join_path("a", "b", "c.txt"))
print(glob_match("**/*.html", path))
```

```output
index.final.html projects/site html index.final
projects/site/index.final.md a/b/c.txt
true
```

- `ls(dir)` lists one directory; `walk(dir)` lists every file below it;
  `glob("src/**/*.rs")` finds files by pattern.
- `grep('TODO', "src")` searches file contents and returns `{file, line, text}` records.
- `edit(path, old, new)` replaces an exact piece of text in a file, and refuses if the text is
  missing or ambiguous, so an edit never lands in the wrong place.
- `rm(path)` deletes files and whole directories. It refuses to delete your home directory, the
  current directory, or a filesystem root, which is what a path built from an empty variable
  usually turns out to be.

## 9. When things go wrong

An error stops the script and prints what happened and where:

```text
error: cannot read 'settings.json': no such file or directory
 --> deploy.balm:3:14
  |
3 | let settings = read_json("settings.json")
  |                ^^^^^^^^^^^^^^^^^^^^^^^^^^
```

To handle an error yourself, wrap the risky part in `try`. Like `if`, it is an expression: it
produces the value of whichever block ran.

```balm
let settings = try {
    read_json("settings.json")
} catch e {
    print("using defaults ({e.msg})")
    {theme: "light"}
}
print(settings.theme)

# The caught error is a record: e.msg, e.kind, e.line, and for commands e.code.
let outcome = try { int("12abc") } catch e { "kind={e.kind}" }
print(outcome)

# A bare try gives null on failure, which combines well with ??
let port = try { int(env.PORT) } ?? 8080
print(port)
```

```output
using defaults (cannot read 'settings.json': no such file or directory)
light
kind=error
8080
```

Raise your own errors with `throw`, and guarantee cleanup with `defer` or `finally`:

```balm
fn withdraw(balance, amount) {
    if amount > balance {
        throw "insufficient funds: need {amount}, have {balance}"
    }
    balance - amount
}

fn careful() {
    defer print("  (cleanup always runs)")
    print("  working...")
    withdraw(10, 50)
}

try {
    careful()
} catch e {
    print("failed: {e.msg}")
} finally {
    print("done")
}

# throw works inside expressions, which makes required values easy
let home = env.HOME ?? env.USERPROFILE ?? throw "cannot find the home directory"
assert(home != "", "the home directory is empty")
```

```output
  working...
  (cleanup always runs)
failed: insufficient funds: need 50, have 10
done
```

Two helpers cover the classic reliability chores: `retry(times, fn, delay)` repeats something
flaky, and `timeout(seconds, fn)` gives up on something slow (and kills the command it was
waiting for).

```balm
let page = retry(3, () => fetch("https://example.com/api/status").json, 2)
timeout(60, () => { $ cargo test })
```

## 10. Data: JSON, CSV, regex

Since records and lists map directly onto JSON, working with APIs and config files needs no
extra tools:

```balm
let text = '{"name": "balm", "tags": ["shell", "script"], "stats": {"stars": 42}}'
let project = from_json(text)
print(project.name, project.tags[1], project.stats.stars)

project.stats.stars += 1
project.license = "none yet"
print(to_json(project))
print(to_json({ok: true, items: [1, 2]}, 2))
```

```output
balm script 42
{"name":"balm","tags":["shell","script"],"stats":{"stars":43},"license":"none yet"}
{
  "ok": true,
  "items": [
    1,
    2
  ]
}
```

CSV rows become records keyed by the header line:

```balm
let csv = "city,population\nOslo,709000\nBergen,289000\n"
let cities = from_csv(csv)
print(cities[0].city, int(cities[0].population) + int(cities[1].population))
print(to_csv(cities.map(c => {...c, country: "NO"})))
```

```output
Oslo 998000
city,population,country
Oslo,709000,NO
Bergen,289000,NO

```

Regular expressions are functions that start with `re_`. Write patterns in single quotes so
backslashes stay as they are.

```balm
let log = "2026-03-01 ERROR disk full (code 28)\n2026-03-02 INFO all good\n2026-03-03 ERROR timeout (code 7)"

print(re_test(log, 'ERROR'))
print(re_find(log, '(\d+)-(\d+)-(\d+)'))                 # first match: [whole, group 1, group 2, ...]
print(re_find_all(log, 'code (\d+)').map(m => int(m[1])))
print(re_replace("2026-03-01", '(\d+)-(\d+)-(\d+)', '$3.$2.$1'))
print(re_groups("ERROR disk full", '(?P<level>\w+) (?P<what>.*)'))

for line in log.lines().filter(l => l.contains("ERROR")) {
    let [_, date, problem] = re_find(line, '^(\S+) ERROR (.*?) \(')
    print("{date}: {problem}")
}
```

```output
true
["2026-03-01", "2026", "03", "01"]
[28, 7]
01.03.2026
{level: "ERROR", what: "disk full"}
2026-03-01: disk full
2026-03-03: timeout
```

And when the data lives on the web, `fetch` gets it:

```balm
let repo = fetch("https://api.github.com/repos/rust-lang/rust").json
print("{repo.full_name}: {repo.stargazers_count:,} stars")

let created = fetch("https://example.com/api/items", {
    json: {name: "widget", price: 9.5},
    headers: {Authorization: "Bearer {env.API_TOKEN ?? ""}"},
})
print(created.status, created.json?.id)
```

## 11. A complete script

Here is a small but real tool: it finds the biggest files under a directory. It takes options,
validates its input, and reports errors properly. Save it as `biggest.balm`.

```balm
#!/usr/bin/env balm
# Show the largest files under a directory.
#   balm biggest.balm [dir] [--top 5] [--ext rs] [--json]

# parse_args turns `--top 3 --ext rs --json src` into {top: 3, ext: "rs", json: true, _: ["src"]}.
# The defaults give each option its type; --help is generated.
let opts = parse_args({top: 5, ext: null, json: false})
let dir = opts._.get(0) ?? "."

if !is_dir(dir) {
    eprint("error: {dir} is not a directory")
    exit(2)
}

let files = walk(dir)
if opts.ext != null {
    files = files.filter(f => ext(f) == opts.ext)
}

let biggest = files
    .map(f => {path: relpath(f, dir), bytes: stat(f).size})
    .sort(f => -f.bytes)
    .take(opts.top)

if opts.json {
    print(to_json(biggest, 2))
} else if biggest.is_empty() {
    print("no matching files under {dir}")
} else {
    print(table(biggest.map(f => {size: human_size(f.bytes), path: f.path})))
    print("\n{len(files)} files, {human_size(sum(files.map(f => stat(f).size)))} in total")
}
```

```text
$ balm biggest.balm src --top 3
   size  path
-------  -----------------
66.0 KB  interp.rs
45.4 KB  lexer.rs
36.4 KB  builtins/lists.rs

21 files, 415 KB in total

$ balm biggest.balm --tpo 3
error: unknown option --tpo (did you mean --top?)

usage: balm biggest.balm [options] [arguments]

options:
  --top <int>  (default: 5)
  --ext <value>
  --json
  --help
```

Notice what is *not* in the script: no quoting, no `set -e`, no `find ... -print0 | xargs -0`,
no `awk` to add up a column, no checking `$?` after each step.

## 12. Where next

- **[cookbook.md](cookbook.md)**: short recipes for common jobs.
- **[commands.md](commands.md)**: everything about running programs.
- **[bash-to-balm.md](bash-to-balm.md)**: a side-by-side translation table.
- **[language.md](language.md)** and **[builtins.md](builtins.md)**: the full reference.
- **[../examples/](../examples)**: complete scripts you can run and adapt.
- `balm cheatsheet` (inside the shell: `cheatsheet`): the whole language on one page, in your
  terminal.
