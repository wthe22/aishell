# Balm language reference

The precise rules of the language. For a gentler start read the [tutorial](tutorial.md); for the
functions see [builtins.md](builtins.md); for everything about running programs see
[commands.md](commands.md). The examples on this page are executed by the test suite.

Contents: [Source text](#source-text) · [Values](#values) · [Variables](#variables-and-scope) ·
[Numbers](#numbers) · [Strings](#strings) · [Lists](#lists) · [Records](#records) ·
[Operators](#operators) · [Control flow](#control-flow) · [Functions](#functions) ·
[Errors](#errors) · [Commands](#commands) · [Modules](#modules) ·
[The program](#the-program-and-its-environment) · [Grammar](#grammar-summary)

## Source text

A program is a sequence of statements in a UTF-8 text file, conventionally named `*.balm`.

**Comments** start with `#` and run to the end of the line. A first line `#!/usr/bin/env balm` is
therefore just a comment.

**Statements end at the end of the line.** A `;` also separates statements, so several fit on
one line. A statement continues onto the next line when:

- a `(` or `[` is still open (newlines inside parentheses and brackets are ignored);
- the next line starts with `.name` or `?.` (a method chain), with `&&`, `||` or `??`, or with one
  of the binary operators `+ * % < > == !=`;
- the line ends inside a `{ }` block, record, or string that is still open.

A line starting with `-`, `!`, `(`, `[` or `/` always begins a new statement, because each of
those can start an expression of its own.

```balm
let total = [1, 2, 3]
    .map(n => n * 10)
    .filter(n => n > 10)
let sum_of_parts = 1
    + 2
    + 3
let a = 1; let b = 2
print(total, sum_of_parts, a + b)
```

```output
[20, 30] 6 3
```

**Names** start with a letter or `_`, followed by letters, digits and `_`. They are case
sensitive. The reserved words are:

```text
let fn if else while for in break continue return match try catch finally throw defer
true false null
```

## Values

| Type      | Examples                          | Notes                                                    |
|-----------|-----------------------------------|----------------------------------------------------------|
| `null`    | `null`                            | "no value"; what a missing `else` or an empty block gives |
| `bool`    | `true`, `false`                   | the only values allowed as conditions                    |
| `int`     | `42`, `-7`, `1_000_000`, `0xff`   | 64-bit signed; overflow is an error                      |
| `float`   | `3.14`, `1e9`, `2.0`              | 64-bit floating point                                    |
| `str`     | `"text"`, `'raw'`                 | immutable Unicode text; indexed by character             |
| `list`    | `[1, "two", [3]]`                 | ordered, mutable, any mix of values                      |
| `record`  | `{name: "x", size: 3}`            | named fields in insertion order, mutable                 |
| `fn`      | `x => x + 1`, `print`             | functions are values                                     |
| `process` | `spawn(["sleep", "5"])`           | handle of a background process                           |
| `env`     | `env`                             | the environment variables, used like a record            |

`type(value)` returns the name in the first column.

**No truthiness.** Conditions (`if`, `while`, `&&`, `||`, `!`, match guards, and the functions
passed to `filter`, `any`, `find`...) must be exactly `true` or `false`. `if items { }` is a type
error; write `if !items.is_empty() { }` or `if len(items) > 0 { }`. Likewise there are no implicit
conversions: `"3" + 4` is an error, `"3" == 3` is `false`, and `"10" < 9` is an error.

**Lists and records are shared, not copied.** Assigning one to another variable or passing it to
a function gives the same object; a change through one name is visible through the other.
`clone(value)` makes an independent deep copy. Everything else is immutable, so the question does
not arise.

```balm
let a = [1, 2]
let b = a
b.push(3)
let c = clone(a)
c.push(4)
print(a, b, c)
```

```output
[1, 2, 3] [1, 2, 3] [1, 2, 3, 4]
```

## Variables and scope

```balm
let x = 1          # declare (a value is required)
x = x + 1          # assign to an existing variable
x += 10            # also -=  *=  /=
print(x)
```

```output
12
```

- Using a name that was never declared is an error (`undefined variable`), and so is assigning to
  one. Both suggest the closest existing name.
- Every `{ }` block, function body and loop iteration is a new scope. A variable is visible from
  its `let` to the end of the enclosing block, including in nested blocks and in functions defined
  there (closures).
- `let` may declare a name again. In the same scope this replaces the variable; in an inner
  scope it shadows the outer one until the block ends.
- Top-level variables of a script are global to that script. There is no `global` keyword:
  a function can read and assign any variable visible where the function was *defined*.

```balm
let level = "outer"
{
    let level = "inner"     # shadows only inside this block
    print(level)
}
print(level)

let counter = 0
fn bump() { counter += 1 }  # assigns the top-level variable
bump(); bump()
print(counter)
```

```output
inner
outer
2
```

### Destructuring

`let`, `for` and function parameters accept patterns that take lists and records apart.

```balm
let [first, second] = [10, 20]                 # the lengths must match...
let [head, ...tail] = [1, 2, 3, 4]             # ...unless a ...rest collects the remainder
let [_, middle, _] = ["a", "b", "c"]           # _ ignores a position
let {host, port} = {host: "example.com", port: 443, extra: true}
let {host: h, port: p = 80, tls = false} = {host: "localhost"}   # rename, and defaults
let [x, [y, {z}]] = [1, [2, {z: 3}]]           # patterns nest
print(first, second, head, tail, middle)
print(host, port, h, p, tls, x + y + z)

for [name, score] in [["ada", 3], ["bo", 5]] { print(name, score) }
let total = ([a, b]) => a + b
print(total([4, 5]))
```

```output
10 20 1 [2, 3, 4] b
example.com 443 localhost 80 false 6
ada 3
bo 5
9
```

A list pattern with the wrong number of names, or a record pattern naming a field that is missing
(and has no default), is an error.

## Numbers

Integers are 64-bit. They may be written in decimal, hex (`0xff`), octal (`0o17`) or binary
(`0b1010`), with `_` between digits for readability. A number with a decimal point or exponent is
a float.

| Operator          | Meaning                                                                  |
|-------------------|--------------------------------------------------------------------------|
| `+` `-` `*`       | int if both sides are int, otherwise float                               |
| `/`               | division, **always a float**: `7 / 2` is `3.5`, `6 / 2` is `3.0`         |
| `//`              | floor division: `7 // 2` is `3`, `-7 // 2` is `-4`                       |
| `%`               | remainder with the sign of the divisor: `-7 % 3` is `2`                  |
| `**`              | power, right-associative; a negative exponent gives a float              |
| `-x`              | negation; binds less tightly than `**`, so `-2 ** 2` is `-4`             |

Integer overflow and division by zero are errors (kind `math`), never silent wraparound or
`inf`. An int and a float compare by value: `1 == 1.0` is `true`.

```balm
print(7 / 2, 6 / 2, 7 // 2, -7 // 2, -7 % 3, 2 ** 10, 2 ** -1)
print(0xff, 0b1010, 1_000_000, 1.5e3, 1 == 1.0)
print(int("42") + 1, int(3.9), float("2.5"), round(3.14159, 2), round(2.5))
print(try { 9223372036854775807 + 1 } catch e { e.msg })
```

```output
3.5 3.0 3 -4 2 1024 0.5
255 10 1000000 1500.0 true
43 3 2.5 3.14 3
integer overflow
```

Conversions are explicit: `int(x)`, `float(x)`, `str(x)`. `int("abc")` fails; `int("abc", 0)`
returns the fallback instead. Math functions: `abs floor ceil round sqrt log min max sum avg`.

## Strings

There are four ways to write a string:

| Form            | Escapes and `{ }` interpolation | Spans lines |
|-----------------|---------------------------------|-------------|
| `"double"`      | yes                             | no          |
| `'single'`      | no: every character is literal  | no          |
| `"""triple"""`  | yes                             | yes         |
| `'''triple'''`  | no                              | yes         |

**Escapes** in double-quoted strings: `\n` newline, `\t` tab, `\r` carriage return, `\\`
backslash, `\"` quote, `\'` apostrophe, `\{` and `\}` literal braces, `\$` dollar, `\0` NUL,
`\e` escape (for ANSI codes), `\xHH` and `\u{HHHH}` code points. Any other backslash sequence is
a syntax error; the usual culprit is a Windows path, for which raw strings exist: `'C:\Users\me'`.

**Interpolation.** In double-quoted strings `{expression}` inserts the value of any expression,
converted as `str()` would. Write `\{` for a literal brace.

**Format specs.** `{expression:spec}` formats the value; the same spec works with
`format(value, spec)`.

```text
spec  = [[fill]align][+][0][width][,][.precision][type]
align = <  left      >  right      ^  center       (numbers default to right, text to left)
type  = d integer    f fixed       e scientific    %  percent
        x X hex      o octal       b binary        s  text       ?  repr (quoted)
```

Without a precision, `f`, `e` and `%` show six decimals, as in Python: `{0.5:%}` is
`50.000000%`, `{0.5:.0%}` is `50%`.

```balm
let n = 1234567.891
print("[{42:6}] [{42:<6}] [{42:^6}] [{42:06}] [{42:+}]")
print("[{"hi":6}] [{"hi":>6}] [{"hi":*^6}]")
print("{n:,.2f} | {n:.0f} | {n:e} | {0.256:.1%} | {255:x} | {255:08b}")
print("{"quoted":?} {[1, "a"]:?}")
```

```output
[    42] [42    ] [  42  ] [000042] [+42]
[hi    ] [    hi] [**hi**]
1,234,567.89 | 1234568 | 1.234568e6 | 25.6% | ff | 11111111
"quoted" [1, "a"]
```

**Triple-quoted strings** may contain newlines and unescaped quotes. If the text starts on the
line after the opening quotes, that first newline is dropped and the indentation common to all
lines is removed, so the string can be indented with the code. The final newline is kept.

```balm
fn usage() {
    """
    usage: tool [options] <file>
      -v   verbose
    """
}
printn(usage())
print('''raw: {no interpolation} and \no escapes, even over
several lines''')
```

```output
usage: tool [options] <file>
  -v   verbose
raw: {no interpolation} and \no escapes, even over
several lines
```

**Operations.** Strings are sequences of Unicode characters: `len("héllo")` is 5, and indexes
count characters, not bytes. `+` joins two strings, `*` repeats one, `in` tests for a substring,
`<` and friends compare alphabetically (by code point). `text[i]` is a one-character string,
negative indexes count from the end, and `text[a..b]` is a slice.

```balm
let s = "héllo wörld"
print(len(s), s[1], s[-1], s[0..5], s[6..], s[..-6])
print("ab" + "cd", "ab" * 3, "wör" in s, "apple" < "banana")
```

```output
11 é d héllo wörld héllo
abcd ababab true true
```

## Lists

```balm
let xs = [1, "two", [3, 4], null]      # any mix of values; a trailing comma is allowed
let more = [0, ...xs, 5]               # ... spreads another list in
print(len(more), more[0], more[-1], more[1..3], more[3][0])

xs[0] = "one"                          # assign to an index
xs.push("end")                         # grow in place
print(xs, 2 in [1, 2], [1, 2] + [3], [0] * 3, [1, 2] == [1, 2])
print(xs.get(99), xs.get(99, "default"), xs?.[99])
```

```output
6 0 5 [1, "two"] 3
["one", "two", [3, 4], null, "end"] true [1, 2, 3] [0, 0, 0] true
null default null
```

- Indexes start at 0; negative indexes count from the end. An index out of range is an error;
  `list.get(i)`, `list.get(i, default)` and `list?.[i]` return null (or the default) instead.
- A slice `list[a..b]` goes from `a` up to but not including `b` (`a..=b` includes it). Either
  bound may be omitted or negative. Slices never fail: out-of-range bounds are clamped.
- `==` compares lists item by item. `<` compares them item by item too, which makes
  `sort(p => [p.team, p.name])` sort by several keys.
- A **range** `a..b` or `a..=b` used as a value is simply the list of those integers; in a `for`
  loop it is iterated without building the list.

## Records

```balm
let key = "dynamic"
let user = {
    name: "Ada",                       # plain names as keys
    "full name": "Ada Lovelace",       # any string as a key
    [key + "_key"]: true,              # a computed key
}
let extended = {...user, name: "Countess", born: 1815}   # spread, later fields win
print(user.name, user["full name"], user.dynamic_key, extended.name, extended.born)

user.age = 36                          # assigning creates or replaces a field
user["nick name"] = "AAL"
print(keys(user), len(user), "age" in user, user == user)
print(user?.missing, user.get("missing", "n/a"), user?.["also missing"])
```

```output
Ada Ada Lovelace true Countess 1815
["name", "full name", "dynamic_key", "age", "nick name"] 5 true true
null n/a null
```

- Fields keep the order in which they were added. `==` ignores the order.
- Reading a field that does not exist is an error (kind `key`) that lists what is available;
  `?.name`, `?.[key]` and `get()` return null or a default instead. `?.` also tolerates the record
  itself being null, so `response?.data?.items` is safe at every step.
- A name alone is the field of that name with the variable's value: `{name, age}` is
  `{name: name, age: age}`, and both forms mix: `{name, age: 36}`.
- A `{` starts a record when it is followed by `}`, by a key and `:`, by a name and `,` or `}`,
  by `...`, or by `[` *expression* `]:`. Otherwise it starts a block. So `{}` is an empty record
  and `{name}` a record with one field... except directly after `=>` (a lambda or a `match`
  arm), where both are blocks: `x => {}` returns null and `x => {x}` returns x. The records
  there are `x => ({})` and `x => ({x})`.

### Methods

`value.name(args)` is resolved in this order:

1. if `value` is a record with a field `name` that holds a function, that function is called
   with `args`;
2. otherwise, if a variable `name` holding a function is in scope, it is called with `value` as
   the first argument;
3. otherwise the built-in function `name` is called with `value` as the first argument.

So every function, yours included, works in method position, and chains read left to right:
`read(path).lines().filter(...).map(...)`. A record is an object when you give it function
fields; nothing is passed implicitly, so a "method" that needs the record takes it as a parameter
or closes over it.

```balm
fn double(n) { n * 2 }
let account = {
    balance: 100,
    describe: () => "an account",
}
print(5.double(), [1, 2].map(double).reverse(), account.describe(), account.balance.double())
```

```output
10 [4, 2] an account 200
```

## Operators

From loosest to tightest binding:

| Operators                          | Meaning                                     | Notes                                   |
|------------------------------------|---------------------------------------------|-----------------------------------------|
| `??`                               | null fallback                               | right side evaluated only if left is null |
| `\|\|`                             | or                                          | short-circuit; both sides must be bool  |
| `&&`                               | and                                         | short-circuit; both sides must be bool  |
| `==` `!=` `<` `<=` `>` `>=` `in`   | comparison, membership                      | not chainable: `a < b < c` is an error  |
| `..` `..=`                         | range                                       | `1..4` is 1, 2, 3; `1..=4` includes 4   |
| `+` `-`                            | add, subtract; `+` also joins strings/lists |                                         |
| `*` `/` `//` `%`                   | multiply, divide, floor-divide, remainder   | `*` also repeats strings/lists          |
| `-x` `!x`                          | negate, not                                 |                                         |
| `**`                               | power                                       | right-associative                       |
| `x.f` `x?.f` `x[i]` `x?.[i]` `f()` | member, index, call                         |                                         |

- **Equality** (`==`, `!=`) works between any two values and never fails: values of different
  types are simply unequal (except int and float, which compare by value). Lists and records
  compare by content.
- **Ordering** (`<` etc.) works between two numbers, two strings, or two lists; anything else is
  a type error.
- **`in`**: item in list, substring in string, key in record. With a range written on the right
  it tests the bounds without building a list, so `3.5 in 2..10` is true, `10 in 2..10` is false,
  and `n in 0..1000000000` is instant.
- **`??`** returns its left side unless that is `null`, in which case it evaluates and returns the
  right side. Only `null` triggers it: `0 ?? 5` is `0` and `"" ?? "x"` is `""`.
- **`?.`** returns `null` when the left side is `null` or the field is missing, instead of failing.

```balm
print(null ?? "fallback", 0 ?? 5, false ?? true)
print(3 in [1, 2, 3], "ell" in "hello", "k" in {k: 1}, 5 in 1..10)
print(1 + 2 * 3 ** 2, (1 + 2) * 3, !true || 1 < 2 && "a" != "b")
print(1 == 1.0, "1" == 1, [1, [2]] == [1, [2]], {a: 1, b: 2} == {b: 2, a: 1})
```

```output
fallback 0 false
true true true true
19 9 true
true false true true
```

There are no bitwise operators and no ternary `?:` (use `if`/`else`, which is an expression).

## Control flow

### if

```balm
let n = 7
let size = if n > 100 { "large" } else if n > 10 { "medium" } else { "small" }
print(size, if n > 100 { "big" })
```

```output
small null
```

`if` is an expression whose value is that of the branch taken (the value of its last
expression). Without an `else`, a false condition gives `null`. Braces are always required. The
`else` must be on the same line as the closing `}`.

### while and for

```balm
let i = 0
while i < 3 { i += 1 }

let out = []
for x in [10, 20] { out.push(x) }                 # list items
for index, x in ["a", "b"] { out.push("{index}{x}") }   # with a second name: index and item
for key in {k: 1} { out.push(key) }               # record keys
for key, value in {k: 1} { out.push(value) }      # record keys and values
for ch in "hi" { out.push(ch) }                   # characters
for n in 0..3 { out.push(n) }                     # a range, end excluded
for n in range(10, 0, -5) { out.push(n) }         # range() for other steps
print(i, out)
```

```output
3 [10, 20, "0a", "1b", "k", 1, "h", "i", 0, 1, 2, 10, 5]
```

With two names, `for` gives the index and the item (or the key and the value): it does not
unpack pairs. To loop over a list of pairs, destructure: `for [name, score] in pairs { }`.

`break` leaves the innermost loop, `continue` starts its next iteration. Each iteration has its
own scope, so a closure created in a loop captures that iteration's variables. Loops are
statements: they do not produce a value. To build a list, use `map`/`filter` or `push` inside the
loop.

### match

```balm
fn kind(value) {
    match value {
        null => "nothing"
        0 | 1 => "tiny"                       # alternatives
        2..10 => "small"                      # a range: any number from 2 up to, not including, 10
        "yes" | "y" => "affirmative"          # any literal value
        [1, 2] => "exactly the list [1, 2]"   # compared with ==
        n if type(n) == "int" && n < 0 => "negative"   # a name binds the value; `if` adds a condition
        other => "something else: {other}"    # a bare name (or _) matches anything
    }
}
for value in [null, 1, 5, 9.5, "y", [1, 2], -4, true] { print(kind(value)) }
```

```output
nothing
tiny
small
small
affirmative
exactly the list [1, 2]
negative
something else: true
```

The arms are tried in order; the value of `match` is the value of the first arm that matches.
Arms are separated by newlines or commas, and an arm's body is an expression or a `{ }` block.
Patterns are *values* compared with `==` (or range membership), plus a final catch-all name;
`match` does not destructure. If no arm matches, that is an error, so add `_ => ...` when the
cases are not exhaustive.

### Blocks

A `{ }` block used as an expression runs its statements and yields the value of the last one
(or `null` if it ends with a statement that has no value, such as `let` or a loop).

```balm
let area = {
    let w = 3
    let h = 4
    w * h
}
print(area)
```

```output
12
```

## Functions

```balm
fn area(width, height = width) {       # parameters may have default values
    width * height                      # the last expression is the result
}
fn log(level, ...parts) {               # ...rest collects the remaining arguments in a list
    "[{level}] {parts.join(" ")}"
}
fn sign(n) {
    if n < 0 { return "negative" }      # return leaves early; `return` alone returns null
    if n == 0 { "zero" } else { "positive" }
}
print(area(3), area(3, 4), log("info", "a", "b"), sign(-1), sign(0))
print(log(...["warn", "spread", "args"]))       # ... also spreads a list into arguments
```

```output
9 12 [info] a b negative zero
[warn] spread args
```

- Calling a function with too few or too many arguments is an error that shows its signature.
- Defaults are evaluated at each call, left to right, and may use earlier parameters.
- A function must be defined (its `fn` statement executed) before it is *called*, not before it
  is mentioned: functions defined at the top level can call each other in any order.
- Recursion is limited to 1000 nested calls; exceeding it is an error, not a crash.

**Lambdas** are anonymous functions:

```balm
let next = x => x + 1                  # one parameter
let add = (a, b) => a + b              # several, or none: () => 42
let stats = (...xs) => {               # a block body; its last expression is the result
    let total = sum(xs)
    {count: len(xs), mean: total / len(xs)}
}
let also = fn(a, b = 1) { a + b }      # the long form, same thing
print(next(1), add(1, 2), stats(2, 4), also(1))
```

```output
2 3 {count: 2, mean: 3.0} 2
```

**Closures.** A function can use and assign the variables that were visible where it was
created, and keeps them alive.

```balm
fn make_accumulator(start) {
    let total = start
    amount => {
        total += amount
        total
    }
}
let acc = make_accumulator(100)
acc(10)
print(acc(5))
```

```output
115
```

**Callbacks.** Built-ins that take a function call it with the item. If your function
*requires* two parameters, list functions also pass the index (`map`, `filter`, `each`, `find`,
...); a second parameter that has a default keeps its default, so an ordinary function is safe
to pass. Record functions pass key and value.

```balm
fn pad(text, width = 3) { text.pad_left(width, ".") }
print(["a", "b"].map((item, i) => "{i}:{item}"), ["a", "b"].map(pad), {x: 1}.map((k, v) => k + str(v)))
```

```output
["0:a", "1:b"] ["..a", "..b"] ["x1"]
```

## Errors

Anything that goes wrong raises an error: a failed command, a missing file, a type mismatch, an
undefined name, or your own `throw`. An uncaught error stops the script, prints a message with the
source line, and sets the exit code (see [exit codes](#exit-codes)).

```balm
fn parse_port(text) {
    let port = try { int(text) } catch e { throw "not a number: {text}" }
    if !(port in 1..65536) {
        throw {msg: "port out of range: {port}", kind: "range", port: port}   # extra fields are kept
    }
    port
}

for candidate in ["8080", "http", "70000"] {
    let outcome = try {
        "ok {parse_port(candidate)}"
    } catch e {
        "{e.kind} error: {e.msg}"
    } finally {
        # runs whether or not there was an error (and even on return/break)
    }
    print(outcome)
}
```

```output
ok 8080
error error: not a number: http
range error: port out of range: 70000
```

- `throw value` raises an error. A string becomes its message. A record becomes the error
  itself: its `msg` is the message, `kind` its kind, and any other fields are carried along.
  `throw` is an expression, so `x ?? throw "missing"` works.
- `try { } catch e { }` evaluates to the value of the `try` block, or of the `catch` block if an
  error occurred. `e` is a record (you may omit the name: `catch { }`).
- `try { }` with neither `catch` nor `finally` evaluates to `null` on error, which pairs with
  `??`: `try { int(text) } ?? 0`.
- `finally { }` always runs, last. It does not change the value.

The **error record** has these fields:

| Field   | Meaning                                                                        |
|---------|--------------------------------------------------------------------------------|
| `msg`   | the message                                                                    |
| `kind`  | a category, see below                                                          |
| `file`, `line`, `col` | where it happened                                                |
| `hint`  | the suggestion shown with the message, or null                                 |
| others  | `code` for commands; `status`, `url`, `body` for HTTP; `path` for files; your own for `throw {...}` |

| `kind`      | Raised by                                                              |
|-------------|------------------------------------------------------------------------|
| `error`     | `throw "text"`, and general failures in built-ins                      |
| `type`      | wrong type of value: `"a" + 1`, non-bool condition, bad argument       |
| `name`      | undefined variable or function                                         |
| `key`, `index` | missing record field; list or string index out of range             |
| `math`      | integer overflow, division by zero                                     |
| `io`        | files and directories: not found, permission denied, ...               |
| `command`   | a command exited non-zero or was not found (`e.code` has the exit code) |
| `timeout`   | `timeout()`, `run(..., {timeout})`, `wait(p, seconds)` ran out of time |
| `http`, `net` | `fetch`/`download`: status 400+ (`e.status`); connection problems    |
| `json`, `format`, `glob` | invalid JSON; bad format spec; a command wildcard matching nothing |
| `assert`    | `assert()` / `assert_eq()` failed                                      |
| `usage`     | `parse_args()` rejected the command line                               |
| `syntax`    | reported before a script (or an `import`) starts running               |

### defer

`defer expression` schedules the expression to run when the enclosing function returns, or, at
the top level, when the script ends. It runs whether the function finishes normally, returns
early, or fails. Several defers run in reverse order.

```balm
fn work() {
    defer print("3. released")
    defer print("2. flushed")
    print("1. working")
    "result"
}
print(work())
```

```output
1. working
2. flushed
3. released
result
```

`defer` takes an expression; to defer an assignment or several statements, give it a block:
`defer { count -= 1 }`. The typical use is cleanup next to the thing it cleans up:
`let tmp = tempdir(); defer rm(tmp)`.
Top-level defers also run when the script stops because of an error or `exit()`.

### assert

`assert(condition, message?)` and `assert_eq(actual, expected, message?)` raise an `assert` error
when they do not hold. They are how the Balm test suite itself is written.

### Exit codes

| Situation                                   | Exit code                                |
|---------------------------------------------|------------------------------------------|
| the script ran to the end                   | 0                                        |
| `exit(n)`                                   | n                                        |
| an uncaught error from a failed command     | that command's exit code (127 if it was not found) |
| any other uncaught error                    | 1                                        |
| a syntax error, a script file that cannot be read, a `parse_args` usage error | 2      |

## Commands

A statement that begins with `$` and a space runs a program; `$( )` runs one and returns its
output. They are part of the expression grammar:

| Form           | Output              | If the command fails            | Value                         |
|----------------|---------------------|---------------------------------|-------------------------------|
| `$ cmd args`   | shown (streamed)    | error (kind `command`)          | `null`                        |
| `$(cmd args)`  | captured            | error (kind `command`)          | stdout as `str`, trailing newlines removed |
| `$? cmd args`  | shown (streamed)    | no error                        | `{ok, code, out: "", err: ""}` |
| `$?(cmd args)` | captured            | no error                        | `{ok, code, out, err}`        |

Inside a command, text is split into words at spaces; `{expression}` inserts a value as a single
argument (a list as several); `"..."` and `'...'` quote; `*` and `**` in bare words expand to
matching files; `|` pipes; `>`, `>>`, `<`, `<<<`, `2>`, `&>`, `2>&1` redirect; `NAME=value` before
the program sets an environment variable for it. The line form ends at the end of the line, at a
`;`, or at the `}` that closes the enclosing block. All of this is described in
[commands.md](commands.md).

## Modules

`import(path)` runs another Balm file and returns its top-level variables and functions as a
record. A relative path is resolved against the directory of the importing file. Names that start
with `_` are private to the module. A file is loaded once; importing it again returns the same
record.

```text
# lib/text.balm
let default_width = 72
fn banner(title) { "== {title} ==" }
fn _helper() { "not exported" }

# main.balm
let text = import("lib/text.balm")
print(text.banner("Report"), text.default_width)
let {banner} = import("lib/text.balm")      # or pick the names you want
```

## The program and its environment

| Name / function        | What it is                                                              |
|------------------------|-------------------------------------------------------------------------|
| `args`                 | list of the script's command-line arguments (strings)                   |
| `env`                  | environment variables: `env.HOME`, `env["Program Files"]`, `env.X = "v"`, `env.X = null` to unset, `keys(env)`, `"X" in env`. A variable that is not set reads as `null`. Values are strings; numbers and bools are converted when assigned. |
| `script_path()`, `script_dir()` | absolute path of the running script, and its directory        |
| `exe_path()`           | the Balm executable itself; a command named `balm` already runs it (`$ balm other.balm`) |
| `term_size()`          | `{cols, rows}` of the terminal that output goes to, or `null` when piped |
| `cwd()`, `cd(path)`    | the working directory; `cd(path, fn)` changes it only while `fn` runs   |
| `exit(code)`           | stop now with an exit code (top-level `defer`s still run)               |
| `parse_args(spec)`     | turn `args` into options, see [builtins.md](builtins.md#parse_args)     |
| `os()`, `arch()`       | `"windows"`, `"linux"` or `"macos"`; `"x86_64"`, `"aarch64"`, ...       |

`args` and `env` are ordinary names: `let args = ...` would shadow them (don't).

**Paths.** Every path Balm returns uses `/` as the separator, on Windows as well
(`C:/Users/me/file.txt`), and every function accepts both `/` and `\`. Use `native_path(p)` only
when an external program insists on backslashes.

**Output.** `print(a, b)` writes the values separated by spaces and a newline to stdout; strings
are written as they are, everything else in Balm notation. `printn` omits the newline; `eprint`
writes to stderr; `dbg(value)` writes the value with its source location to stderr and returns
it. In the interactive shell the value of each expression is echoed in Balm notation.

## Grammar summary

An informal grammar, for reference. `[x]` is optional, `{x}` is repetition, `|` is choice.

```text
program    = { statement }
statement  = "let" pattern "=" expr
           | target ( "=" | "+=" | "-=" | "*=" | "/=" ) expr
           | "fn" NAME "(" [params] ")" block
           | "while" expr block
           | "for" pattern ["," pattern] "in" expr block
           | "return" [expr] | "break" | "continue" | "throw" expr | "defer" expr
           | expr
target     = NAME | expr "." NAME | expr "[" expr "]"
pattern    = NAME | "_" | "[" {pattern ","} ["..." NAME] "]"
           | "{" { NAME [":" pattern] ["=" expr] "," } "}"
params     = { (NAME | pattern) ["=" expr] "," } ["..." NAME]
block      = "{" { statement } "}"

expr       = or ["??" expr]
or         = and { "||" and }
and        = compare { "&&" compare }
compare    = range [("==" | "!=" | "<" | "<=" | ">" | ">=" | "in") range]
range      = sum [(".." | "..=") sum]
sum        = product { ("+" | "-") product }
product    = unary { ("*" | "/" | "//" | "%") unary }
unary      = ("-" | "!") unary | power
power      = postfix ["**" unary]
postfix    = primary { "." NAME | "?." NAME | "[" expr "]" | "?.[" expr "]" | "(" [args] ")" }
args       = { ["..."] expr "," }

primary    = NUMBER | STRING | "true" | "false" | "null" | NAME
           | "(" expr ")" | "[" { ["..."] expr "," } "]"
           | "{" { (NAME | STRING | "[" expr "]") ":" expr | NAME | "..." expr "," } "}"
           | block
           | NAME "=>" body | "(" [params] ")" "=>" body | "fn" "(" [params] ")" block
           | "if" expr block { "else" "if" expr block } ["else" block]
           | "match" expr "{" { arm } "}"
           | "try" block ["catch" [NAME] block] ["finally" block]
           | "throw" expr | "return" [expr] | "break" | "continue"
           | "$" command | "$(" command ")" | "$?" command | "$?(" command ")"
body       = block | expr
arm        = matchpat { "|" matchpat } ["if" expr] "=>" body
matchpat   = "_" | NAME | range
command    = stage { "|" stage }
stage      = { NAME "=" word } word { word | redirect }
```
