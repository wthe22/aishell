# From bash to Balm

If you already write shell scripts, this page is the fastest way in: a translation table, the
bash traps that no longer exist, the handful of new habits to pick up, and one script translated
start to finish. (The Balm column of every table on this page is syntax-checked by the test suite.)

Contents: [The five differences](#the-five-differences) · [Translation tables](#translation-tables) ·
[Traps that are gone](#traps-that-are-gone) · [New habits](#new-habits) ·
[A script, translated](#a-script-translated) · [What Balm does not do](#what-balm-does-not-do)

## The five differences

1. **Commands are marked.** A line starting with `$ ` runs a program. Everything else is an
   ordinary programming language with variables, functions and data structures.
2. **Values are never split or re-read.** `{value}` in a command is exactly one argument, no
   matter what is in it. There is nothing to quote "defensively".
3. **Errors stop the script.** A failing command, a missing file, a typo in a variable name: all
   stop execution with a message that shows the line. There is no `set -euo pipefail` to forget.
4. **Data has types.** Numbers, booleans, lists, records and `null` exist, so there is no
   guessing whether `"10" < "9"`, and JSON maps straight onto values.
5. **One tool instead of twenty.** What bash delegates to `sed`, `awk`, `cut`, `tr`, `jq`,
   `find`, `xargs`, `date`, `basename`, `mktemp`, `curl` is built in, behaves the same on Linux,
   macOS and Windows, and returns values rather than text to re-parse.

## Translation tables

### Variables and output

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `x=5`                                  | `let x = 5`                                       |
| `x=$((x + 1))`                         | `x += 1`                                          |
| `name="Ada"; echo "Hi $name"`          | `let name = "Ada"`, then `print("Hi {name}")`     |
| `echo "$((a * b))"`                    | `print(a * b)`                                    |
| `echo -n text`                         | `printn("text")`                                  |
| `echo error >&2`                       | `eprint("error")`                                 |
| `printf '%5.2f\n' "$x"`                | `print("{x:5.2f}")`                               |
| `printf '%-10s\|%5d\n' "$s" "$n"`      | `print("{s:<10}\|{n:5}")`                         |
| `local x=1`                            | `let x = 1` (every block is a scope)              |
| `readonly`, `declare -i`               | not needed                                        |
| `read -r -p "Name: " name`             | `let name = input("Name: ")`                      |
| `read -r -p "Sure? [y/N] " a`          | `if confirm("Sure?") { }`                         |

### Environment and script arguments

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `"$HOME"`                              | `env.HOME`                                        |
| `export KEY=value`                     | `env.KEY = "value"`                               |
| `unset KEY`                            | `env.KEY = null`                                  |
| `${VAR:-default}`                      | `env.VAR ?? "default"`                            |
| `${VAR:?VAR is not set}`               | `env.VAR ?? throw "VAR is not set"`               |
| `[ -n "${CI:-}" ]`                     | `"CI" in env`                                     |
| `KEY=value cmd`                        | `$ KEY=value cmd`                                 |
| `$1`, `$2`                             | `args[0]`, `args[1]`                              |
| `${1:-default}`                        | `args.get(0) ?? "default"`                        |
| `$#`                                   | `len(args)`                                       |
| `"$@"`                                 | `$ cmd {args}`                                    |
| `shift`                                | `let rest = args[1..]`                            |
| `$0`, `$(dirname "$0")`                | `script_path()`, `script_dir()`                   |
| `getopts` / hand-rolled `while case`   | `let opts = parse_args({verbose: false, out: "dist"})` |
| `$$`, `$RANDOM`                        | `pid()`, `random_int(0, 32767)`                   |

### Running commands

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `cmd arg`                              | `$ cmd arg`                                       |
| `cmd "$file" "${opts[@]}"`             | `$ cmd {file} {opts}`                             |
| `out=$(cmd)`                           | `let out = $(cmd)`                                |
| `mapfile -t lines < <(cmd)`            | `let lines = $(cmd).lines()`                      |
| `cmd1 && cmd2`                         | two lines: `$ cmd1` then `$ cmd2`                 |
| `cmd \|\| true`                        | `$? cmd`                                          |
| `cmd \|\| fallback`                    | `if !$?(cmd).ok { $ fallback }`                   |
| `if cmd; then ... fi`                  | `if $?(cmd).ok { }`                               |
| `cmd; code=$?`                         | `let code = $?(cmd).code`                         |
| `cmd > /dev/null 2>&1`                 | `$ cmd &> {null}`                                 |
| `cmd 2>&1 \| tee log`                  | `$ cmd 2>&1 \| tee log`                           |
| `cmd <<< "$text"`                      | `$ cmd <<< {text}`                                |
| `cmd <<EOF ... EOF`                    | `$ cmd <<< {text}` (a triple-quoted string works too) |
| `cmd &`, `wait $!`                     | `let p = spawn(["cmd"])`, `wait(p)`               |
| `timeout 10 cmd`                       | `timeout(10, () => { $ cmd })`                    |
| `command -v git >/dev/null`            | `which("git") != null`                            |
| `(cd dir && cmd)`                      | `cd("dir", () => { $ cmd })`                      |
| `xargs cmd < list.txt`                 | `$ cmd {read_lines("list.txt")}`                  |
| `set -x`                               | no trace mode; `dbg(value)` prints a value with its line |
| `trap cleanup EXIT`                    | `defer cleanup()`                                 |
| `source lib.sh`                        | `let lib = import("lib.balm")`                    |
| `exit 1`                               | `exit(1)`                                         |

### Tests and control flow

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `[ -f "$p" ]`, `[ -d "$p" ]`, `[ -e "$p" ]` | `is_file(p)`, `is_dir(p)`, `exists(p)`       |
| `[ -s "$p" ]`                          | `stat(p).size > 0`                                |
| `[ "$a" -nt "$b" ]`                    | `stat(a).modified > stat(b).modified`             |
| `[ -z "$s" ]`, `[ -n "$s" ]`           | `s == ""`, `s != ""`                              |
| `[ "$a" = "$b" ]`                      | `a == b`                                          |
| `[ "$n" -gt 5 ] && [ "$n" -le 9 ]`     | `n > 5 && n <= 9`                                 |
| `[[ $s == *.txt ]]`                    | `s.ends_with(".txt")` or `glob_match("*.txt", s)` |
| `[[ $s =~ ^[0-9]+$ ]]`                 | `re_test(s, '^[0-9]+$')`                          |
| `if ...; then ...; elif ...; else ...; fi` | `if a { } else if b { } else { }`             |
| `case "$x" in a\|b) ...;; *) ...;; esac` | `match x { "a" \| "b" => 1, _ => 2 }`           |
| `for f in *.txt; do ...; done`         | `for f in glob("*.txt") { }`                      |
| `for i in $(seq 1 10)`                 | `for i in 1..=10 { }`                             |
| `for ((i = 0; i < n; i++))`            | `for i in 0..n { }`                               |
| `while read -r line; do ...; done < f` | `for line in read_lines("f") { }`                 |
| `while true; do ...; done`             | `while true { }`                                  |
| `f() { local a=$1; ...; }`             | `fn f(a) { }`                                     |
| `return 1` (meaning failure)           | `throw "what went wrong"`                         |
| `result=$(f arg)`                      | `let result = f(arg)`                             |

### Strings

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `${#s}`                                | `len(s)`                                          |
| `${s^^}`, `${s,,}`                     | `upper(s)`, `lower(s)`                            |
| `${s:2:3}`                             | `s[2..5]`                                         |
| `${s/old/new}`, `${s//old/new}`        | `s.replace("old", "new", 1)`, `s.replace("old", "new")` |
| `${s#prefix}`, `${s%suffix}`           | `s.strip_prefix("prefix")`, `s.strip_suffix("suffix")` |
| `"$a$b"`                               | `a + b` or `"{a}{b}"`                             |
| `IFS=, read -ra parts <<< "$s"`        | `let parts = s.split(",")`                        |
| `echo "$s" \| tr -d ' '`               | `s.replace(" ", "")`                              |
| `echo "$s" \| xargs` (to trim)         | `s.trim()`                                        |
| `echo "$s" \| cut -d: -f2`             | `s.split(":")[1]`                                 |
| `echo "$s" \| sed -E 's/([0-9]+)/<\1>/g'` | `re_replace(s, '([0-9]+)', '<$1>')`            |
| `echo "$s" \| grep -oE '[0-9]+'`       | `re_find_all(s, '[0-9]+')`                        |
| `[[ $s == *needle* ]]`                 | `"needle" in s`                                   |
| `$(printf '%s,' "${a[@]}")`            | `a.join(",")`                                     |

### Arrays and maps

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `arr=(a b c)`                          | `let arr = ["a", "b", "c"]`                       |
| `${arr[0]}`, `${arr[-1]}`              | `arr[0]`, `arr[-1]`                               |
| `${#arr[@]}`                           | `len(arr)`                                        |
| `arr+=(d)`                             | `arr.push("d")`                                   |
| `"${arr[@]:1:2}"`                      | `arr[1..3]`                                       |
| `for x in "${arr[@]}"`                 | `for x in arr { }`                                |
| `declare -A m; m[key]=v`               | `let m = {}`, then `m.key = "v"` or `m[name] = "v"` |
| `${m[key]}`                            | `m.key` or `m[name]`                              |
| `${m[key]:-default}`                   | `m.get("key", "default")`                         |
| `[[ -v m[key] ]]`                      | `"key" in m`                                      |
| `for k in "${!m[@]}"`                  | `for k, v in m { }`                               |
| `sort \| uniq`                         | `xs.sort().unique()`                              |
| `sort \| uniq -c \| sort -rn`          | `items(xs.count_by()).sort(p => -p[1])`           |
| `sort -n`, `sort -r`                   | `nums.sort()`, `xs.sort().reverse()`              |
| `head -n 5`, `tail -n 5`               | `xs.take(5)`, `xs[-5..]`                          |
| `wc -l < file`                         | `len(read_lines("file"))`                         |
| `awk '{ s += $3 } END { print s }' f`  | `sum(read_lines("f").map(l => float(l.split()[2])))` |

### Files and paths

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `cat file`                             | `read("file")`                                    |
| `echo text > file`                     | `write("file", "text\n")`                         |
| `echo text >> file`                    | `append("file", "text\n")`                        |
| `mkdir -p a/b/c`                       | `mkdir("a/b/c")`                                  |
| `rm -rf dir`                           | `rm("dir")`                                       |
| `cp -r src dst`, `mv a b`              | `cp("src", "dst")`, `mv("a", "b")`                |
| `touch file`                           | `touch("file")`                                   |
| `ls dir`                               | `ls("dir")`                                       |
| `find . -type f`                       | `walk(".")`                                       |
| `find . -name '*.rs'`                  | `glob("**/*.rs")`                                 |
| `find . -type f -mtime +7`             | `walk(".").filter(f => now() - stat(f).modified > 7 * 86400)` |
| `grep -rn TODO src`                    | `grep('TODO', "src")`                             |
| `grep -q needle file`                  | `"needle" in read("file")`                        |
| `grep -c pattern file`                 | `len(grep('pattern', "file"))`                    |
| `sed -i 's/old/new/g' file`            | `write("file", read("file").replace("old", "new"))` |
| `basename "$p"`, `dirname "$p"`        | `basename(p)`, `dirname(p)`                       |
| `${p##*.}`, `${p%.*}`                  | `ext(p)`, `with_ext(p, "")`                       |
| `realpath "$p"`                        | `abspath(p)`                                      |
| `mktemp -d`, `mktemp`                  | `tempdir()`, `tempfile()`                         |
| `stat -c %s file`                      | `stat("file").size`                               |
| `sha256sum file`                       | `hash_file("file")`                               |
| `du -sh dir`                           | `human_size(sum(walk("dir").map(f => stat(f).size)))` |

### Data, network, time

| Bash                                   | Balm                                              |
|----------------------------------------|---------------------------------------------------|
| `jq -r .name file.json`                | `read_json("file.json").name`                     |
| `jq '.items[] \| .id' <<< "$json"`     | `from_json(json).items.map(i => i.id)`            |
| `jq -n --arg n "$name" '{name: $n}'`   | `to_json({name: name})`                           |
| `curl -fsS "$url"`                     | `fetch(url).body`                                 |
| `curl -fsS "$url" \| jq .`             | `fetch(url).json`                                 |
| `curl -fsSL -o file "$url"`            | `download(url, "file")`                           |
| `curl -X POST -H 'Content-Type: application/json' -d "$body" "$url"` | `fetch(url, {json: body})` |
| `date +%F`, `date +%s`                 | `date("%Y-%m-%d")`, `now()`                       |
| `date -d @"$ts" '+%H:%M'`              | `date("%H:%M", ts)`                               |
| `sleep 0.5`                            | `sleep(0.5)`                                      |
| `base64 <<< "$s"`                      | `base64_encode(s)`                                |
| `column -t`                            | `table(rows)`                                     |

## Traps that are gone

**Unquoted variables.** In bash, forgetting quotes splits the value at spaces and expands
wildcards in it.

```sh
file="my notes.txt"
rm $file                # removes "my" and "notes.txt"
rm "$file"              # what you meant
```

```balm
let file = "my notes.txt"
$ rm {file}             # always one argument; there is no wrong way to write it
```

**A failure nobody noticed.** In bash a failing command is ignored unless you check it, and
`set -e` has enough exceptions to fill a wiki page.

```sh
cd "$build_dir"         # if this fails...
rm -rf ./*              # ...this runs in the wrong directory
```

```balm
cd(build_dir)           # if this fails, the script stops here
for entry in ls(".") { rm(entry) }
```

**The empty variable.** `rm -rf "$PREFIX/"` with `PREFIX` unset deletes from the root. In Balm a
misspelled variable is an error before anything is deleted; an unset environment variable is
`null`, which is an error as a command argument and shows up as the visible word `null` (never
as nothing) inside a string; and `rm()` refuses to delete a filesystem root, your home directory
or the current directory whatever the path was built from.

**Pipelines that hide errors.**

```sh
curl -s "$url" | tar xz      # curl fails, tar unpacks nothing, exit status is tar's... success?
```

```balm
$ curl -s {url} | tar xz     # any failing stage fails the line
```

**Strings that are secretly numbers, and vice versa.**

```sh
[ "$a" > "$b" ]              # creates a file named after $b
[[ "10" < "9" ]]             # true: compared as text
```

```balm
print(10 < 9)                # false
print(int("10") < int("9"))  # convert text explicitly; "10" < 9 is a type error, not a guess
```

**Arithmetic.** No `$(( ))`, no `bc` for decimals, no `expr`.

```balm
let total_bytes = 123456789
let percent = 37 / 120 * 100
print("{total_bytes / 1024 ** 2:.1f} MB, {percent:.1f}%")
```

```output
117.7 MB, 30.8%
```

**Parsing program output.** Instead of `awk '{print $2}'` on text, structured data stays
structured:

```balm
let line = "ada   42   admin"
let [name, age, role] = line.split()
print({name: name, age: int(age), role: role})
```

```output
{name: "ada", age: 42, role: "admin"}
```

## New habits

These are the things bash users trip over in their first hour.

- **In a script, commands need the `$`.** `git status` on its own is a syntax error;
  `$ git status` runs it. (The interactive shell accepts bare program names.)
- **Outside commands, text needs quotes.** `let mode = fast` looks up a variable named `fast`.
- **It is `{name}`, not `$name`.** In commands and in double-quoted strings alike. Balm tells you
  if you forget.
- **A string is one argument.** `let flags = "-a -b"` followed by `$ cmd {flags}` passes a single
  argument `-a -b`. Keep options in a list: `let flags = ["-a", "-b"]`.
- **`$(...)` gives one string.** It is not split into words or lines for you. Use `.lines()`,
  `.split()` or `from_json()` to take it apart.
- **Conditions must be true or false.** `if $(cmd) { }` and `if count { }` are errors. Ask a real
  question: `if $?(cmd).ok { }`, `if count > 0 { }`, `if name != "" { }`.
- **A wildcard that matches nothing is an error** in a command, rather than being passed along
  literally. Use `glob()` and check the list when "none" is fine.
- **`"5" + 1` is an error.** Program output and file contents are text; convert with `int()` or
  `float()` when you mean a number.
- **There is no `&&` and `||` between commands.** Sequencing is the default; for "or", use
  `$?( )` or `try`.
- **Missing things are errors.** A missing record field, list index or variable stops the script.
  Use `?.`, `get()` and `??` where absence is expected.
- **Functions return values, not exit codes.** Signal failure with `throw`, not `return 1`.

## A script, translated

A typical maintenance script: rotate old logs into an archive and report what happened.

```sh
#!/usr/bin/env bash
set -euo pipefail

LOG_DIR="${1:-/var/log/myapp}"
KEEP_DAYS="${KEEP_DAYS:-7}"
ARCHIVE="$LOG_DIR/archive/$(date +%Y%m%d).tar.gz"

if [[ ! -d "$LOG_DIR" ]]; then
    echo "error: $LOG_DIR is not a directory" >&2
    exit 2
fi

mapfile -d '' old_logs < <(find "$LOG_DIR" -maxdepth 1 -name '*.log' -mtime +"$KEEP_DAYS" -print0)

if (( ${#old_logs[@]} == 0 )); then
    echo "nothing to rotate"
    exit 0
fi

total=0
for f in "${old_logs[@]}"; do
    size=$(stat -c %s "$f")
    total=$((total + size))
done

mkdir -p "$(dirname "$ARCHIVE")"
tar czf "$ARCHIVE" -C "$LOG_DIR" "${old_logs[@]##*/}"
rm -- "${old_logs[@]}"

echo "rotated ${#old_logs[@]} files ($(numfmt --to=iec "$total")) into $ARCHIVE"
```

```balm
#!/usr/bin/env balm
let log_dir = args.get(0) ?? "/var/log/myapp"
let keep_days = int(env.KEEP_DAYS ?? "7")
let archive = "{log_dir}/archive/{date("%Y%m%d")}.tar.gz"

if !is_dir(log_dir) {
    eprint("error: {log_dir} is not a directory")
    exit(2)
}

let cutoff = now() - keep_days * 86400
let old_logs = glob("{log_dir}/*.log").filter(f => stat(f).modified < cutoff)

if old_logs.is_empty() {
    print("nothing to rotate")
    exit(0)
}

let total = sum(old_logs.map(f => stat(f).size))

mkdir(dirname(archive))
$ tar czf {archive} -C {log_dir} {old_logs.map(basename)}
old_logs.each(rm)

print("rotated {len(old_logs)} files ({human_size(total)}) into {archive}")
```

The Balm version has no `set` line, no `-print0`/`mapfile -d ''` dance to survive odd file names,
no subprocess per file to get a size, and it runs unchanged on Windows.

## What Balm does not do

Balm is a scripting language first and an interactive shell second. If you depend on these,
keep bash (or your usual shell) around for them:

- **Job control and terminal multiplexing**: no `fg`/`bg`/Ctrl-Z. Background work is
  `spawn()`/`wait()`.
- **A login shell**: no profile files, aliases, prompt themes or completion scripts.
- **Process substitution, here-documents, `exec` and file-descriptor juggling** beyond the
  redirections listed in [commands.md](commands.md#redirection).
- **Balm functions as pipeline stages**: `|` connects external programs. Balm data goes in with
  `<<<` and comes out with `$( )`.
- **`set -x` tracing.**
- **Running `.sh` files.** You can of course call them: `$ bash legacy.sh`.
