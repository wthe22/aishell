# Balm cheat sheet

Balm 0.1: a scripting language that runs commands like a shell and computes like Python.
Written for a reader (human or AI) who knows bash and Python and has two minutes.
`code  # => value` shows a result in Balm notation and `# !>` an error; every such claim on this
page is executed by the test suite, so trust it over your intuition.
One section only: `balm cheatsheet gotchas` (or `commands`, `syntax`, ...). One function:
`balm help split`. A construct: `balm help for`. Search: `balm help json`. Index: `balm help`.
Full function reference: `balm help --markdown` (also docs/builtins.md in the repository).
Inside the interactive shell the same words work without `balm` (`cheatsheet gotchas`,
`help split`), and `tutorial` is the slower, friendlier way in. Piped, all of it is plain text;
a terminal gets colors (`NO_COLOR=1` for none) and the shell shows long texts a screen at a time.

## Run

```text
balm script.balm [args]      run a file; arguments arrive in `args` (list of str); `balm run script.balm` too
balm -c 'code' [args]        run a string
balm - [args] < script       run stdin, e.g. a heredoc:  balm - <<'EOF' ... EOF
balm                         REPL: echoes values, bare program names run, `cd dir`, and the
                             help words without `balm`: `help x`, `cheatsheet`, `tutorial`
balm --check a.balm b.balm   syntax check only
balm --dry-run a.balm [args] change nothing, start no program: each such step is listed on stderr
                             (`dry run: delete build (directory, 3 files)`) and skipped. Also -n.
                             `--allow "git status"` before the script: commands beginning so
                             really run. BALM_DRY_RUN=1 makes every run a dry run.
balm help [name|word]        balm cheatsheet [section]        balm tutorial [chapter]
balm feedback "text"         leave a note for whoever improves Balm (kept in ~/.balm, never sent)
balm issues                  problems of this balm that other sessions ran into, each with what
                             to do instead. Tell the next one: balm issues add 'bug: ...' '...'
exit code: 0 ok | uncaught command failure -> that command's code | other error -> 1
           syntax error, unreadable script, parse_args usage error -> 2 | exit(n) -> n
```

From bash, single-quote the code: `balm -c 'print("hi")'`. PowerShell 5.1 strips inner double
quotes from arguments, so there use Balm's single-quoted strings (`balm -c "print('hi')"`), or
better: write a `.balm` file, or pipe the script on stdin.

## Rules

1. `$ cmd arg` runs a program (in a script the `$` is required). Everything else is a
   Python/JS-like language: `{ }` blocks, `#` comments, a newline ends a statement.
2. Interpolation is `{expr}` in "double-quoted" strings and in commands alike. Never `$var`.
3. In a command `{x}` is exactly one argument (never split, never globbed); a list is spliced
   as several arguments; null is an error.
4. Every failure is an error that stops the script: non-zero exit, missing file, field, index or
   variable, wrong type. Opt out explicitly: `$?`, `try`, `?.`, `.get()`; `??` replaces a null only.
5. No truthiness (conditions must be bool) and no implicit conversion (`"5" + 1` fails).
6. `'single quotes'` are raw: no escapes, no interpolation. Use them for regex, Windows paths,
   JSON text and code. A literal `{` in a "double" string must be written `\{`.
7. `x.f(a)` is `f(x, a)` for every function, built in or yours: `len(xs)` and `xs.len()` are
   equal. (Only a record field that holds a function takes precedence: `r.run()` calls the field.)
8. Lists and records are mutable references. `map filter sort reverse unique` return new values;
   `push pop insert remove` and `x[i] = v`, `r.k = v` mutate. `clone()` deep-copies.
9. `let` declares (and may redeclare), `=` assigns an existing variable (assigning an undeclared
   name is an error). Every block is a scope; functions close over the variables around them.
10. `if`, `match`, `try` and `{ }` blocks are expressions; a function returns its last expression.

## Values

```balm
[type(null), type(true), type(1), type(1.5), type("s"), type([1]), type({a: 1}), type(print)]  # => ["null", "bool", "int", "float", "str", "list", "record", "fn"]
7 / 2  # => 3.5  # `/` is always a float
7 // 2  # => 3
-7 % 3  # => 2
2 ** 10  # => 1024
1 == 1.0  # => true
"1" == 1  # => false  # == never fails; different types are unequal
null == "x"  # => false  # so `r?.kind == "text"` is a whole guard: no null test in front of it
null < "x"  # !> cannot compare  # but ordering null is an error
"a" + 1  # !> type error
"10" < 9  # !> type error
1 < 2 < 3  # !> type error  # comparisons do not chain
if 1 { 2 }  # !> must be a bool
int("42") + 1  # => 43
int("x")  # !> cannot convert
int("x", 0)  # => 0  # second argument = fallback
[int(3.9), int("0xff"), float("2.5"), str(1.0), round(3.14159, 2), round(2.5)]  # => [3, 255, 2.5, "1.0", 3.14, 3]
1..4  # => [1, 2, 3]
1..=4  # => [1, 2, 3, 4]
range(10, 0, -5)  # => [10, 5]
3.5 in 1..5  # => true  # `in` + a written range tests the bounds
null ?? "default"  # => "default"
0 ?? 5  # => 0  # only null triggers ??
[is_empty(""), is_empty([]), is_empty(null), [1].is_empty()]  # => [true, true, true, false]
9223372036854775807 + 1  # !> math error  # so is division by zero
```

## Strings

```balm
let name = "Ada"
"hi {name}, {1 + 1} {name.upper()}"  # => "hi Ada, 2 ADA"
"{1234.5:,.2f}|{42:>6}|{42:<6}|{42:06}|{0.256:.1%}|{255:x}"  # => "1,234.50|    42|42    |000042|25.6%|ff"
'raw {name} \n'  # => 'raw {name} \n'
len("a\{b\tc")  # => 5  # escapes: \n \t \r \\ \" \' \{ \} \0 \e \xHH \u{HHHH}
"v={null}"  # => "v=null"  # null in a string is the word null, not an error
"{["a", "b"].join(" ")}"  # => "a b"  # double quotes nest inside { }
let text = """
    first line
      indented, {name}
    """
text  # => "first line\n  indented, Ada\n"  # common indentation removed; ''' is the raw version
"a,b,,c".split(",")  # => ["a", "b", "", "c"]
" a  b ".split()  # => ["a", "b"]
"k=v=w".split("=", 2)  # => ["k", "v=w"]
"x\r\ny\n".lines()  # => ["x", "y"]
["a", 1].join("-")  # => "a-1"
"  hi ".trim()  # => "hi"
"hello"[1..3]  # => "el"
"hello"[-1]  # => "o"
"ell" in "hello"  # => true
"a.b.c".replace(".", "-")  # => "a-b-c"
"ab" * 3  # => "ababab"
len("héllo")  # => 5  # characters, not bytes
["x.tar.gz".ends_with(".gz"), "Hello".lower(), "7".pad_left(3, "0"), "long text".truncate(7)]  # => [true, "hello", "007", "long..."]
re_test("abc123", '\d+')  # => true
re_find("v1.20.3", '(\d+)\.(\d+)')  # => ["1.20", "1", "20"]  # [whole, groups...] or null
re_find("abc", '\d')?.[0]  # => null
re_find("ab", '(a)(x)?b')  # => ["ab", "a", null]  # a group that took no part is null, not ""
re_find_all("a1b22", '\d+')  # => ["1", "22"]
re_find_all("a=1,b=2", '(\w)=(\d)')  # => [["a=1", "a", "1"], ["b=2", "b", "2"]]
re_replace("2026-03-01", '(\d+)-(\d+)-(\d+)', '$3/$2/$1')  # => "01/03/2026"
re_groups("ERROR disk", '(?P<level>\w+) (?P<what>.+)')  # => {level: "ERROR", what: "disk"}
re_split("a1b22c", '\d+')  # => ["a", "b", "c"]
re_matches("a1 b22", '\d+').map(m => [m.text, m.start, m.end])  # => [["1", 1, 2], ["22", 4, 6]]  # also m.groups
```

Format spec after `:` is `[[fill]align][+][0][width][,][.precision][type]`, align `< > ^`,
type `d f e % x X o b s ?`. Same spec: `format(value, spec)`.

## Collections

```balm
let xs = [3, 1, 2]
[xs[0], xs[-1], xs[1..], xs[..2]]  # => [3, 2, [1, 2], [3, 1]]
xs[5]  # !> index error
[xs.get(5), xs.get(5, 0), xs?.[5]]  # => [null, 0, null]
xs.sort()  # => [1, 2, 3]
xs  # => [3, 1, 2]  # sort returned a new list
xs.push(9)  # => [3, 1, 2, 9]  # push mutates (and returns the list)
xs.pop()  # => 9
xs.map(x => x * 2)  # => [6, 2, 4]
xs.map((x, i) => i)  # => [0, 1, 2]  # a callback that requires 2 parameters also gets the index
xs.map((x, pad = 0) => x + pad)  # => [3, 1, 2]  # ...a defaulted 2nd parameter keeps its default
xs.filter(x => x > 1)  # => [3, 2]
xs.reduce((a, b) => a + b)  # => 6
[sum(xs), min(xs), max(xs), avg(xs), len(xs)]  # => [6, 1, 3, 2.0, 3]
xs.sort(x => -x)  # => [3, 2, 1]  # sort by key; several keys: .sort(p => [p.team, p.name])
[xs.any(x => x > 2), xs.all(x => x > 2), xs.find(x => x > 5), 2 in xs, xs.index_of(2)]  # => [true, false, null, true, 2]
[1, 2] + [3]  # => [1, 2, 3]
[0, ...xs, 4]  # => [0, 3, 1, 2, 4]
[[1, 2], [3]].flatten()  # => [1, 2, 3]
[1, 2, 3, 4, 5].chunk(2)  # => [[1, 2], [3, 4], [5]]
zip([1, 2], ["a", "b"])  # => [[1, "a"], [2, "b"]]
["b", "a", "b"].unique()  # => ["b", "a"]
[1, 1.0, 2].unique()  # => [1, 2]  # same notion of equality as ==
["b", "a", "b"].count_by()  # => {b: 2, a: 1}
["apple", "avocado", "bean"].group_by(w => w[0])  # => {a: ["apple", "avocado"], b: ["bean"]}
[1, 2, 3, 4].partition(x => x % 2 == 0)  # => [[2, 4], [1, 3]]
[xs.take(2), xs.skip(2), xs.first(), xs.last(), xs.reverse()]  # => [[3, 1], [2], 3, 2, [2, 1, 3]]
xs.take(-1)  # !> must not be negative  # drop from the end with a slice: xs[..-1]
[1, "a"].sort()  # !> cannot compare

let r = {name: "x", "my key": 1, n: {deep: [10, 20]}}
[r.name, r["my key"], r.n.deep[1]]  # => ["x", 1, 20]
r.missing  # !> key error
[r?.missing, r.get("missing", 0), r?.n?.nope?.deeper, dig(r, "n", "deep", 5)]  # => [null, 0, null, null]
["name" in r, keys(r), len(r)]  # => [true, ["name", "my key", "n"], 3]
{...r, name: "y", extra: true}.name  # => "y"
r.map((k, v) => k)  # => ["name", "my key", "n"]  # record callbacks get (key, value); map gives a list
r.filter((k, v) => k == "name")  # => {name: "x"}
pick(r, ["name"])  # => {name: "x"}
remove(r, "n")  # => {deep: [10, 20]}  # mutates; also remove(list, index)
from_items([["a", 1], ["b", 2]])  # => {a: 1, b: 2}
items({a: 1})  # => [["a", 1]]
let key = "dyn"
{[key]: 1, plain: 2}  # => {dyn: 1, plain: 2}
{key, n: 1}  # => {key: "dyn", n: 1}  # a name alone is the field of that name: key: key
let counts = {}
for w in ["a", "b", "a"] { counts.inc(w) }  # inc: add under a key that may be new (starts at 0)
[counts, counts.inc("a", 10)]  # => [{a: 12, b: 1}, 12]  # one record, seen after the second inc
let by_len = {}
for w in ["ab", "c", "de"] { by_len.push_to(str(len(w)), w) }  # push_to: append under a key that may be new
by_len  # => {"2": ["ab", "de"], "1": ["c"]}  # each item once: by_len.map_values(unique) when the loop is done
try { counts["zzz"] += 1 } catch e { e.kind }  # => "key"  # += reads the old value first: inc() is for a new key
let seen = from_items(["a", "b"].map(id => [id, true]))  # a set is a record; `in` on it is one fast lookup
["a" in seen, "q" in seen]  # => [true, false]  # (`x in list` walks the list: slow inside a loop over thousands)
```

## Syntax

```balm
let x = 1                                   # declare;  x = 2  and  x += 1  assign
let [a, b, ...rest] = [1, 2, 3, 4]          # destructure lists (strict length unless ...rest)
let {name, port = 80, host: h} = {name: "n", host: "example.com"}   # records: default, rename

fn add(a, b = 1, ...more) {                 # defaults, rest parameter
    if a < 0 { return 0 }                   # early return
    a + b + sum(more)                       # last expression is the result
}
let double = n => n * 2                     # lambdas:  n => e   (a, b) => e   () => { stmts; value }
let area = ({w, h}) => w * h                # parameters can destructure too

let label = if x > 0 { "pos" } else if x < 0 { "neg" } else { "zero" }
let kind = match x {
    0 | 1 => "small"                        # arms: values, a | b, ranges, `n if cond`, `_` or a name
    2..10 => "medium"
    n if n < 0 => "negative"
    _ => "large"
}
let total = 0
for item in [1, 2] { total += item }        # also: for i, item in list   for key, value in record
for [word, n] in [["a", 1], ["b", 2]] { total += n }   # a list of pairs: destructure with [ ]
for n in 0..3 { if n == 1 { continue }; if n == 2 { break } }
while x < 3 { x += 1 }

let safe = try { int("x") } catch e { -1 }  # e = {msg, kind, file, line, col, hint, ...}
let or_null = try { int("x") } ?? 0         # try without catch gives null on error
fn cleanup_demo() {
    defer { total += 100 }                  # runs when the function (or script) exits, even on error
    total
}
let chained = [1, 2, 3]
    .map(n => n * 2)                        # a line starting with .name or an operator continues
    .filter(n => n > 2)

[a, b, rest, name, port, h]  # => [1, 2, [3, 4], "n", 80, "example.com"]
[add(1), add(1, 2, 3, 4), add(-1), double(4), area({w: 2, h: 3})]  # => [2, 10, 0, 8, 6]
[label, kind, total, x, safe, or_null, chained]  # => ["pos", "small", 6, 3, -1, 0, [4, 6]]
[cleanup_demo(), total]  # => [6, 106]
```

- Raise: `throw "message"` or `throw {msg: "m", kind: "mine", any: 1}`; both are expressions, so
  `x ?? throw "missing"` and `0 => return "zero"` work. `assert(cond, msg)`, `assert_eq(a, b)`.
- `{` starts a record when followed by `}`, `key:`, `name,`, `name}`, `...` or `[expr]:`;
  otherwise a block. Directly after `=>`, `{}` and `{name}` are blocks: `x => {}` returns null
  and `x => {x}` returns x; the records there are `x => ({})` and `x => ({x})`.
- Continuation: inside `( )` and `[ ]`, after a trailing operator, or when the next line starts
  with `.name ?. && || ?? == != + * % < >`. A line starting with `-`, `!`, `(` or `[` is a NEW
  statement.
- A function must be defined before the call *executes* (no hoisting past the current point).
- Trailing commas are fine in lists, records, calls and parameter lists.
- `defer` runs at function (or script) exit, not at the end of a block or loop iteration; it
  takes an expression, so wrap statements in a block: `defer { n -= 1 }`.
- `match` compares with `==`; it does not destructure. No matching arm is an error.
- Modules: `let lib = import("lib.balm")` gives a record of its top-level names (`_x` private).
- Not in Balm: classes, `?:`, `++`, `elif`, `and/or/not`, bitwise operators, comprehensions,
  `None`/`nil`, `var`/`const`/`def`/`function`, `%` formatting, `//` comments.

## Commands

```balm
let balm = exe_path()                       # these examples use balm itself as the program
let show = [balm, "-c", "print(to_json(args))"]
which("balm") == balm  # => true  # the command `balm` is always this interpreter, on PATH or not
$ {balm} -c 'print("streamed")' > {null}
let out = $({balm} -c 'print("  two\nlines  \n\n")')
out  # => "  two\nlines  "  # ONE string; only trailing newlines are trimmed
out.lines()  # => ["  two", "lines  "]
$?({balm} -c 'eprint("oops"); exit(3)')  # => {ok: false, code: 3, out: "", err: "oops"}
$?(no-such-program-xyz).code  # => 127
$({balm} -c 'exit(1)')  # !> command error
try { $({balm} -c 'exit(7)') } catch e { e.code }  # => 7
let files = ["a b.txt", "c.txt"]
from_json($({show} x {files} --n={len(files)} "q {1 + 1}" 'raw {x}' C:\dir\f {[]}))  # => ["x", "a b.txt", "c.txt", "--n=2", "q 2", 'raw {x}', 'C:\dir\f']
$({show} {null})  # !> type error
$({balm} -c 'printn(read_stdin())' <<< {["l1", "l2"]})  # => "l1\nl2"
$(MODE=fast {balm} -c 'print(env.MODE)')  # => "fast"
$({balm} -c 'eprint("e"); print("o")' 2>&1 | {balm} -c 'print(read_stdin().lines().sort())')  # => '["e", "o"]'
$? {balm} -c 'exit(2)' 2> {null}  # => {ok: false, code: 2, out: "", err: ""}
```

```text
$ cmd a b              stream output; non-zero exit = error (kind "command", e.code, e.cmd)
$(cmd a b)             capture stdout as str; non-zero exit = error; stderr still shown
$?(cmd a b)            never fails: {ok, code, out, err} with both streams captured
$? cmd a b             never fails, output streamed (out/err empty)
words                  bare text | "interpolated {x}" | 'raw' | {expr}; adjacent pieces join: --o={dir}/x
{list} as a whole word one argument per item, [] adds nothing; {null} or {record} = error
* and **               glob in bare words only; no match = error (use glob() when none is fine)
a | b | c              any failing stage fails the line (pipefail is always on)
> f  >> f  2> f  &> f  2>&1  < f  <<< {value}      {null} or /dev/null discards; dirs are created
NAME=value cmd         environment for one command;  env.NAME = "v" for the rest of the script
program in a variable  let edge = 'C:\Program Files (x86)\App\app.exe'  then  $ {edge} --flag
                       ({x} is one word, so spaces and parentheses in the path need nothing more)
text in, JSON out      from_json($(tool --json <<< {query}))   <<< {value} is the program's stdin
JSON among log lines   out.lines().map(l => from_json(l, null)).filter(x => x != null)
line continuation      end the line with " \"
must be quoted         ( ) ; | < > & $ ` { } ' "   (backslash is literal)
at the start of a word # begins a comment, ~ expands to the home directory (quote to keep them)
inside ( ) or [ ]      use $(...) / $?(...): the line forms `$ cmd` and `$? cmd` run to the end of the line
not supported          $VAR  `cmd`  &&  ||  trailing &  <<EOF   -> each gives an error with a hint
no shell involved      `cd export source alias` are not programs; on Windows `echo dir type copy del`
                       are not either (unless Git/MSYS tools are on PATH): print() ls() read() cp() rm()
run(argv, {cwd, env, stdin, timeout, check, capture}) -> {ok, code, out, err}
spawn(argv, {capture: true}) -> p;  wait(p) -> {ok, code, out, err};  kill(p);  is_running(p)
timeout(secs, () => { $ cmd })    retry(times, () => ..., delay)    cd(dir, () => { ... })
```

## Files and data

```balm
write("d/a.txt", "one\ntwo\n")  # => "d/a.txt"  # creates parent directories; append(path, text)
read("d/a.txt")  # => "one\ntwo\n"
read_lines("d/a.txt")  # => ["one", "two"]
[exists("d/a.txt"), is_file("d/a.txt"), is_dir("d"), exists("nope")]  # => [true, true, true, false]
write_json("d/c.json", {a: [1, 2]})  # => "d/c.json"
read_json("d/c.json").a[1]  # => 2
ls("d")  # => ["d/a.txt", "d/c.json"]  # one level, usable paths, sorted
walk(".")  # => ["d/a.txt", "d/c.json"]  # recursive, files only, hidden skipped; {dirs, hidden, depth, skip}
walk(".", {skip: ["*.json", "node_modules"]})  # => ["d/a.txt"]  # skip: names not listed and not entered
glob("**/*.txt")  # => ["d/a.txt"]  # [] when nothing matches
grep('t.o', "d")  # => [{file: "d/a.txt", line: 2, text: "two"}]
edit("d/a.txt", "two", "2")  # => 1  # exact text; error if absent or ambiguous; {all: true}
cp("d/a.txt", "e/")  # => "e/a.txt"  # trailing / = into that directory; same for mv
stat("d/a.txt").size  # => 6  # also .modified (epoch seconds) .type .is_dir .readonly .hidden
[basename("x/y.tar.gz"), dirname("x/y.tar.gz"), ext("x/y.tar.gz"), stem("x/y.tar.gz")]  # => ["y.tar.gz", "x", "gz", "y.tar"]
[join_path("a", "b.txt"), with_ext("a/b.txt", "md"), relpath("a/b/c", "a")]  # => ["a/b.txt", "a/b.md", "b/c"]
join_path("a", null)  # !> type error  # path parts must be str: a null never becomes a directory named "null"
rm("d")  # => true  # recursive; false if it was not there; refuses cwd, home and roots
to_json({a: 1, b: [true, null]})  # => '{"a":1,"b":[true,null]}'  # to_json(v, 2) pretty-prints
to_json("café", {ascii: true})  # => '"caf\u00e9"'  # as Python's json.dump writes it; also write_json(p, v, {ascii: true})
from_json('{"a": {"b": [1, 2]}}').a.b[0]  # => 1
[from_json("not json", null), from_json("[1]", null)]  # => [null, [1]]  # second argument = what bad JSON gives
from_toml("[package]\nname = 'x'\ntags = [1, 2]").package  # => {name: "x", tags: [1, 2]}  # read_toml(path); no to_toml
hash("abc", "sha1")  # => "a9993e364706816aba3e25717850c26c9cd0d89d"  # sha256 (default), sha1, md5
from_csv("n,v\na,1\n")  # => [{n: "a", v: "1"}]  # fields are always str; blank lines are skipped
from_csv("id,id\n1,2\n")  # => [{id: "1", id_2: "2"}]  # a repeated column name gets a number
to_csv([{n: "a", v: 1, tags: ["x", "y"].join(";")}])  # => "n,v,tags\na,1,x;y\n"  # join lists yourself
table([{name: "a", n: 1}, {name: "bb", n: 22}])  # => "name   n\n----  --\na      1\nbb    22"
[human_size(1536), human_duration(75), date_utc("%Y-%m-%d %H:%M", 0)]  # => ["1.5 KB", "1m 15s", "1970-01-01 00:00"]
date("%Y-%m-%d %H:%M", parse_date("2026-03-01T23:30:00Z"), "+07:00")  # => "2026-03-02 06:30"  # 3rd argument: "utc" or an offset
[type(args), type(env), env.NOT_SET_ANYWHERE, type(now()), os() in ["windows", "linux", "macos"]]  # => ["list", "env", null, "float", true]
```

```text
paths      always "/" in results, both separators accepted; native_path(p) for picky programs
           a relative path starts at the current directory (cwd()), not at the script; for a file
           next to the script: join_path(script_dir(), "data.json"). Only import() starts at the script
temp       let t = tempdir(); defer rm(t)        tempfile(".json")
zip        zip_names("a.zip") -> the files in it    read_zip("a.zip", "dir/x.xml") -> str    unzip("a.zip", dir)
           -> the paths written. Reading only: there is no making of archives. (.docx .jar .epub are zips too)
excel      read_xlsx("a.xlsx") -> {sheet name: rows}; a row is a list, as wide as the sheet; a cell is str,
           int, float, bool or null (empty); dates come as "2026-03-01" or "2026-03-01 14:05:00"
             let [head, ...rows] = values(read_xlsx(f))[0]       # first sheet, row 1 = column names
             rows.map(r => from_items(zip(head, r)))             # the rows as records
           No writing of .xlsx (to_csv() gives what Excel opens); an old .xls is not read
hashes     hash_file(path) is sha256 of the whole file; {algo: "sha1" | "md5"}; {offset, length}
           hashes a part only (negative offset = from the end). Text files only otherwise:
           there is no reading of raw bytes
env        env.X (null if unset)  env.X = "v"  env.X = null  "X" in env  keys(env)
script     args  script_dir()  script_path()  exit(n)
           parse_args({flag: false, n: 4, name: "x", list: [], opt: null}) -> the same record filled in
             from --flag --n 8 --name=y --list a --list b; positionals under `_`; --help is generated;
             an unknown option is a usage error (exit code 2)
input      input("prompt: ") -> str | null at EOF    confirm("sure?") -> bool    read_stdin()
           (the prompt goes to stderr; for a prompt on stdout: printn("prompt: ") then input())
output     print(a, b)  printn  eprint (stderr)  dbg(x) (stderr, returns x)  style(s, "red bold")
time       now() epoch secs  clock() for elapsed  sleep(s)  date(fmt?, t?, zone?)  parse_date("2026-03-01")
           parse_date reads a text without Z or offset as LOCAL time: keep the Z of a UTC time
http       fetch(url, {method, headers, query, json | form | body, timeout, check})
             -> {status, ok, headers, body, json}; status >= 400 = error kind "http" (e.status)
             unless {check: false}; connection trouble = kind "net".   download(url, path)
```

## Errors

```balm
let e = try { read("missing.txt") } catch err { err }
[e.kind, e.msg]  # => ["io", "cannot read 'missing.txt': no such file or directory"]
keys(e)[..6]  # => ["msg", "kind", "file", "line", "col", "hint"]  # always present; more per kind
try { throw {msg: "bad", kind: "mine", n: 1} } catch x { [x.kind, x.msg, x.n] }  # => ["mine", "bad", 1]
try { throw "plain" } catch x { x.kind }  # => "error"
try { undefined_name } catch x { x.kind }  # => "name"
try { [1][3] } catch { "no name needed" }  # => "no name needed"
try { int("x") } catch x { x.kind }  # => "error"  # failed conversions and wrong argument counts are plain "error"
try { 1 } finally { 2 }  # => 1  # finally always runs, never changes the value
```

Kinds: `error type name key index math io command timeout http net json format glob assert
usage syntax`. Re-raise what you did not expect: `catch e { if e.kind != "io" { throw e }; ... }`.

## Builtins

`balm help <name>` prints signature, description and an example for each of these. The first
word of each row is the category: `balm help lists` describes that whole row.

```text
output    print printn eprint dbg input read_stdin confirm style table
types     type str repr int float len is_empty clone range
strings   upper lower capitalize trim trim_start trim_end split lines chars join replace
          starts_with ends_with strip_prefix strip_suffix repeat pad_left pad_right truncate
          indent dedent ord chr format version_cmp human_size human_duration
regex     re_test re_find re_groups re_find_all re_matches re_replace re_split re_escape
lists     push pop insert remove concat first last take skip slice reverse sort sort_by unique
          flatten zip enumerate chunk map filter reduce each find find_index any all flat_map
          group_by count_by partition contains index_of count
records   keys values items from_items has get inc push_to dig merge pick omit map_values
math      sum avg min max min_by max_by abs floor ceil round sqrt log random random_int
          shuffle choice
files     read read_lines write write_lines append exists is_file is_dir ls walk glob
          glob_match mkdir rm cp mv stat touch tempdir tempfile edit grep chmod zip_names read_zip unzip
paths     basename dirname ext stem with_ext join_path abspath relpath native_path cwd cd home
process   run spawn wait kill is_running pid which
system    os arch cpu_count term_size exe_path script_path script_dir parse_args
time      sleep now clock date date_utc parse_date
data      to_json from_json read_json write_json from_toml read_toml read_xlsx from_csv to_csv
          base64_encode base64_decode sha256 hash hash_file url_encode url_decode uuid
net       fetch download
control   assert assert_eq exit help import timeout retry
```

## Gotchas

Traps found since this balm was built: `balm issues` (`balm cheatsheet` ends with them, on stderr).

- **`{` in a "double-quoted" string starts an interpolation.** JSON, code and regex
  quantifiers (`\d{3}`) belong in 'single quotes'; otherwise write `\{`.
- **`print()` wraps long lists and records over several lines.** For one-line, machine-readable
  output use `print(to_json(x))`.
- **`$(...)` is one string.** Take it apart with `.lines()`, `.split()`, `from_json()`; convert
  numbers with `int()`. The same goes for `args`, `env` values, CSV fields and `read()`.
- **Truthiness does not exist.** `if xs { }` is an error: `if !xs.is_empty() { }`,
  `if s != "" { }`, `if x != null { }`, `if $?(cmd).ok { }`.
- **`for a, b in list` is (index, item), not pair unpacking.** For a list of pairs write
  `for [a, b] in pairs` (or `for [a, b] in zip(xs, ys)`). List callbacks are `(item, index)`;
  record loops and callbacks are `(key, value)`, except `map_values`, which is `(value, key)`.
- **Descending sort:** `.sort(x => -x.n)` or `.sort().reverse()`. `sort_by` takes a comparator.
- **Do not `cd(tmp)` into a directory you will `rm`:** use `cd(tmp, () => { ... })`.
- **A leading `-` starts a new statement.** Put a binary minus at the end of the line above.
- **`x => {}` returns null and `x => {x}` returns x** (blocks, also in a `match` arm). The
  records there are `x => ({})` and `x => ({x})`; `x => {x, n: 1}` needs no parentheses.
- **Functions are not hoisted;** define helpers above the code that runs them.
- **`??` reacts to null only,** not to `""`, `0`, `false` or `[]`, and not to an error: `xs[9] ?? 0`
  still fails where the index is missing (`xs.get(9, 0)`, `xs?.[9] ?? 0`).
- **No shell behind commands:** no `&&`, `||`, `$VAR`, aliases, shell built-ins. On Windows
  `echo`/`dir`/`type` are usually not programs. `$ cd dir` is an error on every system (also
  where a `cd` program exists: it could not change your script's directory): call `cd("dir")`.
- **`$ cmd` and `$? cmd` run to the end of the line.** As an argument or list item use the
  parenthesized forms: `f($?(cmd), 2)`, never `f($? cmd, 2)`.
- **A wildcard matching nothing is an error** in a command; `glob()` returns `[]` instead.
- **A string is one argument:** options kept in `"-a -b"` arrive as one word. Use a list.
- **Windows paths:** results use `/` (`C:/Users/me`); write literals as 'C:\raw' or "C:/fwd".
- **`input()` returns null and `confirm()` false when nobody can answer** (no terminal, EOF).
- **Regex has no look-around** (`(?=`, `(?!`). For "from this match up to the next one", take
  positions: `re_matches(text, p)` gives `{text, start, end, groups}` for each match.
- **`append()` in a loop of thousands is slow** (it opens the file each time): collect the
  lines and `write_lines()` once. `ls()` sorts as text, upper case first.
- **A variable may have the name of a function** (a loop variable or parameter too: `for type, n
  in counts` is fine): after `let len = 3`, `len(xs)` still calls the function. Only a variable that holds a function replaces it, also as a method: after
  `let get = k => ...`, `rec.get(k, 0)` calls yours (the error names the line it is from).
- **A format like `:,.2f` works in a string only:** `"{total:,.2f}"`; elsewhere `format(total, ",.2f")`.
- **`mv` and `cp` replace a file that is in the way,** without a question. Lines printed end
  with LF on every system; Python and cmd write CRLF on Windows (`diff --strip-trailing-cr`).
- **Python habits that differ.** The regex functions take the text first, `re_find_all(text,
  pattern)`: swapped, they find nothing and say nothing. `input("x: ")` writes its prompt to stderr. `write()` keeps
  `\n` as it is on Windows too (Python's text mode writes CRLF: `.replace("\n", "\r\n")`).
  `to_json` keeps characters outside ASCII (`{ascii: true}` for Python's `\u` escapes). Ints
  are 64-bit: beyond that is an `integer overflow` error. `int("0xff")` is 255. Record keys
  are strings (a `None` key has no counterpart). There is no `%=`, `//=` or `**=`.
- **A dry run is a preview, not a sandbox.** A skipped step counts as done and returns what
  success would (`rm` true, a path, captured output `""`, `$?` `{ok: true, code: 0}`). Later
  steps see what Balm's own functions would have done (a file written, moved or deleted), but
  not what a skipped program would have: its output is `""` and the files it makes are missing.
  An `--allow`ed command really runs, whatever it does, and sees the disk as it is.

## Bash to Balm

```text
x=$(cmd)                 let x = $(cmd)
"$x"  "${arr[@]}"        {x}  {arr}                 (one argument / one per item)
cmd || true              $? cmd
if cmd; then             if $?(cmd).ok { }
a && b                   two lines (failure already stops the script)
$1  "$@"  $#             args[0]  {args}  len(args)
${X:-d}  ${X:?msg}       env.X ?? "d"     env.X ?? throw "msg"
[ -f p ] [ -d p ] [ -e p ]   is_file(p)  is_dir(p)  exists(p)
for f in *.txt           for f in glob("*.txt") { }
cat f   echo s > f   >> f    read(f)   write(f, s)   append(f, s)
sed -i 's/a/b/g' f       edit(f, "a", "b", {all: true})   or   write(f, re_replace(read(f), 'a', "b"))
grep -rn pat dir         grep('pat', "dir")  -> [{file, line, text}]
find . -name '*.rs'      glob("**/*.rs")          find . -type f -> walk(".")
jq .a.b f.json           read_json("f.json").a.b
cmd <<< "$q" | jq .      from_json($(cmd <<< {q}))
unzip -l / -p / -d       zip_names(f)   read_zip(f, name)   unzip(f, dir)
curl -fsS url            fetch(url).body   or   .json
sort | uniq -c           xs.count_by()            cut -d: -f2 -> s.split(":")[1]
trap cleanup EXIT        defer cleanup()
source lib.sh            let lib = import("lib.balm")   then lib.name(...); the path is relative to the script
cd d && cmd; cd -        cd("d", () => { $ cmd })
cmd &  /  wait           let p = spawn(["cmd"])  /  wait(p)
set -euo pipefail        (always on)
```
