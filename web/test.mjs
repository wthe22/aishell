// Checks the browser build without a browser: loads the WebAssembly module with the same
// wasi.js the page uses and runs Balm programs in it.
//
//   cargo build --release -p balm-web --target wasm32-wasip1
//   node web/test.mjs [path/to/balm_web.wasm]

import { readFileSync, readdirSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { Exit, MemoryFS, Wasi } from "./wasi.js";

const here = dirname(fileURLToPath(import.meta.url));
const wasmPath = process.argv[2] ?? join(here, "../target/wasm32-wasip1/release/balm_web.wasm");
const module = new WebAssembly.Module(readFileSync(wasmPath));
const encoder = new TextEncoder();

/** A fresh interpreter with an empty file system (plus /work, where programs start). `input`
 *  answers when a program reads its standard input, as the page does with what is typed. */
function boot(env = {}, input = undefined) {
  const fs = new MemoryFS();
  fs.mkdirs("/tmp");
  fs.mkdirs("/work");
  const out = { 1: "", 2: "" };
  const wasi = new Wasi({ fs, env: { HOME: "/home/me", ...env }, output: (fd, bytes) => (out[fd] += new TextDecoder().decode(bytes)), input });
  const api = new WebAssembly.Instance(module, wasi.imports).exports;
  wasi.memory = api.memory;
  const give = (text) => {
    const bytes = encoder.encode(text);
    const ptr = api.balm_alloc(bytes.length);
    new Uint8Array(api.memory.buffer, ptr, bytes.length).set(bytes);
    return [ptr, bytes.length];
  };
  const take = () => {
    const result = { out: out[1], err: out[2] };
    out[1] = out[2] = "";
    return result;
  };
  const guarded = (f) => {
    try {
      return f();
    } catch (error) {
      if (error instanceof Exit) return error.code;
      throw error;
    }
  };
  const balm = {
    fs,
    run(code, args = "") {
      const code_ = give(code), args_ = give(args);
      const exit = guarded(() => api.balm_run(...code_, ...args_));
      return { exit, ...take() };
    },
    enter(text, flags = 0, columns = 0) {
      const step = guarded(() => api.balm_enter(...give(text), flags, columns));
      return { step, ...take() };
    },
    check(code) {
      const result = api.balm_check(...give(code));
      return { result, ...take() };
    },
    highlight(code, kind = 0) {
      api.balm_highlight(...give(code), kind);
      return take().out;
    },
  };
  balm.run('cd("/work")');
  return balm;
}

let failures = 0;
function expect(what, actual, expected) {
  const same = JSON.stringify(actual) === JSON.stringify(expected);
  if (!same) {
    failures++;
    console.error(`FAILED: ${what}\n  expected ${JSON.stringify(expected)}\n  actual   ${JSON.stringify(actual)}`);
  }
}
function expectMatch(what, actual, pattern) {
  if (!pattern.test(actual)) {
    failures++;
    console.error(`FAILED: ${what}\n  expected to match ${pattern}\n  actual   ${JSON.stringify(actual)}`);
  }
}

// ---- programs
let balm = boot();
expect("a program prints", balm.run('print("hi", 1 + 1)'), { exit: 0, out: "hi 2\n", err: "" });
expect("arguments, one per line", balm.run("print(args)", "a\nb c").out, '["a", "b c"]\n');
expect("exit code", balm.run("exit(7)").exit, 7);
let r = balm.run("let = 3");
expect("a syntax error exits with 2", r.exit, 2);
expectMatch("...and says where", r.err, /syntax error.*\n --> main\.balm:1:5/);
r = balm.run("print(nope)");
expect("a runtime error exits with 1", r.exit, 1);
expectMatch("...with the usual message", r.err, /name error: undefined variable `nope`/);

// ---- the file system lives in memory and outlasts a program
r = balm.run(`
    assert_eq(cwd(), "/work")
    write("data/notes.txt", "one\\ntwo\\n")
    append("data/notes.txt", "three\\n")
    assert_eq(read_lines("data/notes.txt"), ["one", "two", "three"])
    assert(is_dir("data") && is_file("data/notes.txt") && !exists("data/nope"))
    assert_eq(ls("data"), ["data/notes.txt"])
    assert_eq(stat("data/notes.txt").size, 14)
    cp("data", "copy")
    mv("copy/notes.txt", "copy/renamed.txt")
    assert_eq(glob("**/*.txt").sort(), ["copy/renamed.txt", "data/notes.txt"])
    assert_eq(walk(".").filter(is_file).len(), 2)
    rm("copy")
    assert(!exists("copy"))
    let tmp = tempdir()
    write_json(join_path(tmp, "x.json"), {a: [1, 2, {b: null}]})
    assert_eq(read_json(join_path(tmp, "x.json")).a[2], {b: null})
    write(join_path(tmp, "digits.txt"), "0123456789")
    assert_eq(hash_file(join_path(tmp, "digits.txt"), {offset: 4, length: 3}), sha256("456"))
    assert_eq(hash_file(join_path(tmp, "digits.txt"), {algo: "md5", offset: -3}), hash("789", "md5"))
    write(join_path(tmp, "c.toml"), "[a]\\nn = 1\\n")
    assert_eq(read_toml(join_path(tmp, "c.toml")).a.n, 1)
    cd("data", () => { assert_eq(cwd(), "/work/data") })
    assert_eq(abspath("data/../x"), "/work/x")
    touch("data/empty")
    assert_eq(read("data/empty"), "")
    print("files ok")
`);
expect("file functions", r, { exit: 0, out: "files ok\n", err: "" });
expect("the next program sees the files", balm.run('print(read("data/notes.txt").lines().len())').out, "3\n");
expect("...and so does the page", new TextDecoder().decode(balm.fs.readFile("/work/data/notes.txt")), "one\ntwo\nthree\n");
expect("the page can list them", balm.fs.list("/work").map((f) => f.path), ["/work/data/empty", "/work/data/notes.txt"]);

// ---- everything that is not a file or a program
r = balm.run(`
    assert_eq("a,b".split(",").map(upper), ["A", "B"])
    assert_eq(re_find("v1.20.3", '(\\d+)\\.(\\d+)'), ["1.20", "1", "20"])
    assert_eq(from_json('{"a": [1, 2.5, "x"]}').a, [1, 2.5, "x"])
    assert_eq(from_csv("n,v\\na,1\\n")[0].v, "1")
    assert(now() > 1700000000 && len(date("%Y-%m-%d")) == 10)
    assert(random() < 1.0 && len(uuid()) == 36)
    let t = clock()
    sleep(0.05)
    assert(clock() - t >= 0.04)
    assert_eq(try { timeout(0.05, () => { while true { } }) } catch e { e.kind }, "timeout")
    assert_eq(input("? "), null)        # a host that gives no input: always at its end
    assert_eq(env.HOME, home())
    fn depth(n) { if n == 0 { 0 } else { 1 + depth(n - 1) } }
    assert_eq(depth(150), 150)
    print(os(), arch(), "ok")
`);
expect("strings, data, time, recursion", r, { exit: 0, out: "wasi wasm32 ok\n", err: "? " });

// ---- standard input: one answer at a time, as typed on the page
{
  const answers = ["Ann\n", "\n", "two\nlines\n", null, "y\n", "rest of\n", "the input\n", null, "late\n"];
  let asks = 0;
  const typed = boot({}, () => {
    asks++;
    const next = answers.shift();
    return next === null || next === undefined ? null : encoder.encode(next);
  });
  r = typed.run(`
    assert_eq(input("Your name: "), "Ann")
    assert_eq(input(), "")
    assert_eq([input(), input()], ["two", "lines"])
    assert_eq(input("more? "), null)
    assert(confirm("sure?"))
    assert_eq(read_stdin(), "rest of\\nthe input\\n")
    assert_eq(input(), "late")          # the end of input is not forever, as in a terminal
    print("stdin ok")
  `);
  expect("input(), read_stdin() and confirm() read what the host gives", r, { exit: 0, out: "stdin ok\n", err: "Your name: more? sure? [y/N] " });
  expect("...asking once per answer, and again after the end of input", asks, 9);
  expect("the prompt's session reads it too", typed.enter('print(input("again? "))\n'), { step: 0, out: "null\n", err: "again? " });
}

// ---- there are no programs to run in a browser, and no network: both say so
r = balm.run("$ git status");
expect("a command fails...", r.exit, 127);
expectMatch("...and explains", r.err, /cannot run `git`: there are no programs to run in a browser/);
expect("it can be asked about", balm.run("print($?(git status).code, which(\"git\"))").out, "127 null\n");
expectMatch("no network", balm.run('fetch("https://example.com")').err, /error/);

// ---- runaway recursion is an error, not a crash
r = balm.run("fn f(n) { f(n + 1) }\nf(0)");
expect("runaway recursion exits with 1", r.exit, 1);
expectMatch("...as a Balm error", r.err, /maximum call depth/);
expect("...and the interpreter still works", balm.run("print(1)").out, "1\n");

// ---- the prompt: one session, entry after entry
balm = boot();
expect("an expression echoes its value", balm.enter("let x = 21\n").step === 0 && balm.enter("x * 2\n"), { step: 0, out: "42\n", err: "" });
expect("an open block wants more", balm.enter("fn double(n) {\n").step, 1);
expect("...and is entered again, whole", balm.enter("fn double(n) {\n    n * 2\n}\n", 1), { step: 0, out: "", err: "" });
expect("the function is kept", balm.enter("double(x)\n").out, "42\n");
expectMatch("an error does not end the session", balm.enter("nope\n").err, /undefined variable `nope`/);
r = balm.enter("help upper\n");
expect("help words answer with a text to read", r.step, 3);
expectMatch("...the same text as everywhere", r.out, /^upper\(text\) -> str/);
expectMatch("the tutorial", balm.enter("tutorial 2\n").out, /^2\. Values and variables\n-+\n/);
expectMatch("wrapped to the page", balm.enter("cheatsheet rules\n", 0, 40).out.split("\n").slice(0, 6).join("|"), /^Rules\|-----\|\|1\. `\$ cmd arg` runs a program \(in a\|/);
expect("no line is wider than asked", Math.max(...balm.enter("tutorial 3\n", 0, 60).out.split("\n").filter((l) => !l.startsWith("    ")).map((l) => l.length)) <= 60, true);
expect("a bare function name shows its help", /^starts_with\(text, prefix\)/.test(balm.enter("starts_with\n").out), true);
expect("cd without parentheses", balm.enter("cd /tmp\n").step === 0 && balm.enter("cwd\n").out, '"/tmp"\n');
r = balm.run("fn f(n) { try { for x in [n].map(y => y + 1) { if x > 0 { return f(x) } } } catch e { throw e } }\nf(0)");
expectMatch("deep calls through blocks and callbacks stay inside the stack", r.err, /maximum call depth/);
expect("exit ends the session", balm.enter("exit\n").step, 2);
expectMatch("...and the next one starts empty", balm.enter("x\n").err, /undefined variable `x`/);

// ---- colors, for the page to turn into HTML
balm = boot({ FORCE_COLOR: "1" });
expect("code is highlighted", balm.highlight('let n = "a" # c'), '\x1b[95mlet\x1b[0m n = \x1b[32m"a"\x1b[0m \x1b[90m# c\x1b[0m');
expect("shell words stand out", balm.highlight("help for", 1), "\x1b[36mhelp\x1b[0m for");
expect("values are colored", balm.enter("[1, \"a\"]\n").out, '[\x1b[36m1\x1b[0m, \x1b[32m"a"\x1b[0m]\n');
expectMatch("errors are colored", balm.run("nope").err, /\x1b\[/);
expect("a syntax check passes", balm.check("let x = 1"), { result: 0, out: "", err: "" });
expectMatch("...or says what is wrong", balm.check("let x = ").err, /syntax error/);

// ---- the page offers every example
const offered = [...readFileSync(join(here, "playground.js"), "utf8").matchAll(/^  \["([\w-]+)", "[^"]+"\],$/gm)].map((m) => `${m[1]}.balm`);
expect("playground.js lists the files in examples/", offered, readdirSync(join(here, "examples")).sort());

// ---- the page puts every sample file where the examples look for it
const samples = readdirSync(join(here, "samples")).sort();
const listed = /const SAMPLES = (\[[^\]]*\])/.exec(readFileSync(join(here, "worker.js"), "utf8"));
expect("worker.js lists the files in samples/", listed && JSON.parse(listed[1]), samples);

// ---- the published page gets every file it is made of
const workflow = readFileSync(join(here, "../.github/workflows/pages.yml"), "utf8");
for (const name of readdirSync(here).filter((n) => /\.(html|css|js)$/.test(n))) {
  if (!workflow.includes(`web/${name} `)) {
    failures++;
    console.error(`FAILED: .github/workflows/pages.yml does not publish web/${name}`);
  }
}

// ---- ...and writes the commit into each script that shows it (Info)
const stamped = readdirSync(here).filter((n) => n.endsWith(".js") && readFileSync(join(here, n), "utf8").includes('const BUILD = "dev";'));
const stamping = /for f in ([\w. ]+); do/.exec(workflow);
expect("pages.yml writes the build into every script that has one", stamping && stamping[1].split(" ").sort(), stamped.sort());

// ---- every example offered on the page runs
for (const name of readdirSync(join(here, "examples")).filter((n) => n.endsWith(".balm")).sort()) {
  const fresh = boot();
  for (const sample of readdirSync(join(here, "samples"))) {
    fresh.fs.writeFile(`/work/${sample}`, readFileSync(join(here, "samples", sample)));
  }
  const result = fresh.run(readFileSync(join(here, "examples", name), "utf8"));
  expect(`examples/${name} runs`, { exit: result.exit, err: result.err }, { exit: 0, err: "" });
  if (result.out.trim() === "") {
    failures++;
    console.error(`FAILED: examples/${name} printed nothing`);
  }
}

if (failures > 0) {
  console.error(`\n${failures} check(s) failed`);
  process.exit(1);
}
console.log("browser build: all checks passed");
