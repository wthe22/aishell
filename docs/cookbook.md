# Balm cookbook

Short recipes for jobs that come up all the time. Copy, adapt, run. Recipes that show output
are executed by the test suite in an empty directory (lines marked *sample data* only set the
scene); the others need programs or network access that a test cannot assume, and are
syntax-checked.

- **Scripts**: [options](#a-script-with-options) · [prerequisites](#check-prerequisites-up-front) ·
  [confirm](#ask-before-doing-something-destructive) · [temporary files](#work-in-a-temporary-directory) ·
  [progress and timing](#show-progress-and-timing) · [colors](#colored-status-lines)
- **Files**: [count lines](#count-lines-by-file-type) · [search and replace](#search-and-replace-across-files) ·
  [bulk rename](#rename-files-in-bulk) · [duplicates](#find-duplicate-files) ·
  [old files](#delete-files-older-than-30-days) · [JSON config](#update-a-json-file) ·
  [layered settings](#settings-defaults-then-file-then-environment) · [.env files](#read-a-env-file)
- **Data**: [CSV](#summarize-a-csv-file) · [logs](#summarize-a-log-file) ·
  [templates](#generate-a-file-from-a-template) · [Markdown report](#write-a-markdown-report) ·
  [versions](#compare-and-bump-versions) · [dates](#date-arithmetic)
- **Commands**: [git](#git-helpers) · [every repository](#run-something-in-every-repository) ·
  [parallel jobs](#run-jobs-in-parallel) · [wait for a service](#wait-for-a-service-to-come-up) ·
  [collect failures](#keep-going-and-report-failures-at-the-end) ·
  [other languages](#borrow-another-language-for-one-step) · [per-OS commands](#scripts-that-run-everywhere)
- **Network**: [JSON APIs](#call-a-json-api) · [paging](#page-through-results) ·
  [status codes](#react-to-http-status-codes) · [verified downloads](#download-and-verify-a-checksum)
- **Robustness**: [expected errors only](#handle-only-the-error-you-expect) ·
  [retries and time limits](#retry-with-a-time-limit) · [tests](#test-your-own-functions)

## Scripts

### A script with options

`parse_args` takes a record of option names and defaults. The type of each default decides how
the option is parsed, and `--help` is generated.

```balm
let opts = parse_args({
    env: "staging",       # --env production     text, because the default is text
    jobs: 4,              # --jobs 8             a number, because the default is a number
    dry_run: false,       # --dry-run            a flag
    tag: [],              # --tag a --tag b      may be repeated
    config: null,         # --config file.json   optional; null when absent
}, ["--jobs", "8", "--dry-run", "--tag", "v1", "--tag", "latest", "web", "api"])

print("deploying {opts._.join(" and ")} to {opts.env} with {opts.jobs} jobs")
print(opts.dry_run, opts.tag, opts.config)
```

```output
deploying web and api to staging with 8 jobs
true ["v1", "latest"] null
```

The second argument is only there to make the example self-contained: leave it out and
`parse_args` reads the real command line. Arguments that are not options end up in `opts._`.
A mistyped option stops the script with exit code 2 and a suggestion, and `--help` prints:

```text
usage: balm deploy.balm [options] [arguments]

options:
  --env <str>  (default: staging)
  --jobs <int>  (default: 4)
  --dry-run
  --tag <value>  (repeatable)
  --config <value>
  --help
```

### Check prerequisites up front

Fail in the first second with a clear message, not in minute five with a confusing one.

```balm
for tool in ["git", "docker", "jq"] {
    if which(tool) == null { throw "{tool} is required but is not installed" }
}
let token = env.API_TOKEN ?? throw "set API_TOKEN before running this script"
let target = args.get(0) ?? throw "usage: balm release.balm <target>"
```

### Ask before doing something destructive

```balm
let targets = glob("build/**/*.tmp")
if targets.is_empty() {
    print("nothing to clean")
    exit(0)
}
print("about to delete {len(targets)} files ({human_size(sum(targets.map(f => stat(f).size)))})")
if !confirm("Continue?") { exit(1) }
targets.each(rm)
```

`confirm` returns `false` when there is nobody to answer (no terminal, end of input), so an
unattended run takes the safe branch.

### Work in a temporary directory

```balm
let work = tempdir()
defer rm(work)                       # runs when the script ends, also after an error

write("{work}/input.txt", "3\n1\n2\n")
cd(work, () => {                     # the two-argument cd changes back when the function ends
    write("sorted.txt", read_lines("input.txt").sort().join("\n") + "\n")
})
print(read_lines("{work}/sorted.txt"))
```

```output
["1", "2", "3"]
```

Prefer `cd(dir, fn)` over a plain `cd(dir)` here: `rm` refuses to delete the directory the
script is currently standing in.

### Show progress and timing

```balm
let started = clock()
let items = glob("data/*.json")
for i, item in items {
    printn("\r[{i + 1}/{len(items)}] {basename(item):<40}")
    $ node process.js {item}
}
print("\ndone in {human_duration(clock() - started)}")
```

### Colored status lines

`style()` adds color only when the output is a terminal, so logs and pipes stay clean.

```balm
fn status(ok, text) {
    let mark = if ok { style("ok  ", "green") } else { style("FAIL", "red bold") }
    print("{mark} {text}")
}
status(true, "unit tests")
status(false, "integration tests")
```

```output
ok   unit tests
FAIL integration tests
```

## Files

### Count lines by file type

```balm
# sample data
write("src/main.rs", "fn main() \{\n    run()\n}\n")
write("src/lib.rs", "pub fn run() \{}\n")
write("README.md", "# Demo\n\nSome text.\n")

let rows = walk(".")
    .group_by(ext)
    .map((kind, files) => {type: kind, files: len(files), lines: sum(files.map(f => len(read_lines(f))))})
    .sort(row => -row.lines)
print(table(rows))
```

```output
type  files  lines
----  -----  -----
rs        2      4
md        1      3
```

### Search and replace across files

`grep()` finds the files, `edit()` changes them. `edit` fails if the text is not there, so a
replacement can never silently do nothing.

```balm
# sample data
write("docs/intro.md", "See http://example.com and http://example.com/start\n")
write("docs/other.md", "Nothing to change here.\n")

for file in grep('http://example\.com', "docs").map(hit => hit.file).unique() {
    let count = edit(file, "http://example.com", "https://example.com", {all: true})
    print("{file}: {count} replaced")
}
print(read("docs/intro.md").trim())
```

```output
docs/intro.md: 2 replaced
See https://example.com and https://example.com/start
```

For a pattern rather than fixed text:
`write(file, re_replace(read(file), 'v\d+\.\d+', "v2.0"))`.

### Rename files in bulk

```balm
# sample data
for name in ["Holiday Photo 1.JPG", "Holiday Photo 2.JPG", "notes.txt"] { touch("photos/{name}") }

for path in ls("photos").filter(p => ext(p).lower() == "jpg") {
    let tidy = stem(path).lower().replace(" ", "-") + ".jpg"
    mv(path, join_path(dirname(path), tidy))
}
print(ls("photos").map(basename))
```

```output
["holiday-photo-1.jpg", "holiday-photo-2.jpg", "notes.txt"]
```

A more careful version with a preview and a collision check is in
[examples/bulk-rename.balm](../examples/bulk-rename.balm).

### Find duplicate files

```balm
# sample data
write("a.txt", "same content")
write("backup/a-copy.txt", "same content")
write("b.txt", "something else")

let groups = walk(".").group_by(hash_file).filter((hash, files) => len(files) > 1)
for hash, files in groups {
    print("{hash[..8]}  {files.join("  =  ")}")
}
```

```output
a636bd7c  a.txt  =  backup/a-copy.txt
```

### Delete files older than 30 days

```balm
let cutoff = now() - 30 * 86400
let stale = walk("cache").filter(f => stat(f).modified < cutoff)
print("removing {len(stale)} files, {human_size(sum(stale.map(f => stat(f).size)))}")
stale.each(rm)
```

### Update a JSON file

```balm
# sample data
write_json("package.json", {name: "demo", version: "1.4.9", scripts: {test: "jest"}})

let pkg = read_json("package.json")
let [major, minor, _] = pkg.version.split(".").map(int)
pkg.version = "{major}.{minor + 1}.0"
pkg.scripts.lint = "eslint ."
write_json("package.json", pkg)
printn(read("package.json"))
```

```output
{
  "name": "demo",
  "version": "1.5.0",
  "scripts": {
    "test": "jest",
    "lint": "eslint ."
  }
}
```

Fields keep their order, so the diff of a rewritten file stays small.

### Settings: defaults, then file, then environment

```balm
# sample data
write_json("settings.json", {port: 9000, debug: true})

let defaults = {host: "localhost", port: 8080, debug: false}
let from_file = if exists("settings.json") { read_json("settings.json") } else { {} }
let settings = {...defaults, ...from_file}
if env.APP_HOST != null { settings.host = env.APP_HOST }
print(settings)
```

```output
{host: "localhost", port: 9000, debug: true}
```

### Read a .env file

```balm
# sample data
write(".env", "# local settings\nAPI_URL=https://example.com/api?v=2\nRETRIES=3\n\nAPP_NAME=\"Balm App\"\n")

let vars = from_items(
    read_lines(".env")
        .map(trim)
        .filter(line => line != "" && !line.starts_with("#"))
        .map(line => line.split("=", 2))
        .map(([key, value]) => [key.trim(), value.trim().trim('"')])
)
print(vars)
for key, value in vars { env[key] = value }      # make them visible to commands started later
```

```output
{API_URL: "https://example.com/api?v=2", RETRIES: "3", APP_NAME: "Balm App"}
```

## Data

### Summarize a CSV file

```balm
# sample data
write("sales.csv", "region,product,units,price\nnorth,widget,10,2.50\nsouth,widget,4,2.50\nnorth,gadget,3,10.00\n")

let sales = from_csv(read("sales.csv"))
    .map(row => {...row, revenue: int(row.units) * float(row.price)})

let summary = sales.group_by(row => row.region).map((region, rows) => {
    region: region,
    orders: len(rows),
    revenue: "{sum(rows.map(r => r.revenue)):.2f}",
})
print(table(summary))
write("summary.csv", to_csv(summary))
```

```output
region  orders  revenue
------  ------  -------
north        2    55.00
south        1    10.00
```

CSV fields are always text; convert with `int()` and `float()` where you calculate.

### Count and collect in one pass

`count_by()` and `group_by()` answer one question each. When one loop over the data has to answer
several, `inc()` adds under a key and `push_to()` appends under a key, and neither needs the key
to be there yet.

```balm
# sample data
write("events.log", "open ana\nread bo 120\nread ana 80\nrestarting\nwrite ana 300\n")

let count = {}                          # events per kind
let bytes = {}                          # bytes per user
let kinds = {}                          # the kinds each user used
for line in read_lines("events.log") {
    let parts = line.split()
    if len(parts) < 2 { continue }
    let [kind, user] = parts[..2]
    count.inc(kind)
    bytes.inc(user, int(parts.get(2, "0")))
    kinds.push_to(user, kind)
}
print(count)
print(bytes)
print(kinds.map_values(unique))
```

```output
{open: 1, read: 2, write: 1}
{ana: 380, bo: 120}
{ana: ["open", "read", "write"], bo: ["read"]}
```

### Read an Excel workbook

`read_xlsx()` gives every sheet as rows of cells, typed as the sheet shows them: text, numbers,
dates as `"2026-03-01"`, an empty cell as null.

```balm
let book = read_xlsx("orders.xlsx")              # {sheet name: rows}
for name, rows in book {
    print("{name}: {len(rows)} rows, {len(rows.get(0, []))} columns")
}
let [head, ...rows] = values(book)[0]            # the first sheet; its row 1 holds the column names
let orders = rows.map(r => from_items(zip(head, r)))
print(table(orders.filter(o => o.qty != null && o.qty > 5)))
```

Two versions of a workbook compare cell by cell, because row i of the list is row i + 1 of the
sheet in both:

```balm
let [old, new] = [read_xlsx("old.xlsx"), read_xlsx("new.xlsx")]
for name, rows in new {
    let before = old.get(name, [])
    for i, row in rows {
        for c, cell in row {
            let was = before.get(i, []).get(c)
            if cell != was { print("{name} row {i + 1} column {c + 1}: {was} -> {cell}") }
        }
    }
}
```

### Look inside a zip archive

```balm
let f = "report.docx"                            # .docx, .xlsx, .jar and .epub are zip archives
for name in zip_names(f).filter(n => n.ends_with(".xml")) {
    print(name, len(re_find_all(read_zip(f, name), '<w:p[ >]')))
}
let dir = tempdir()
defer rm(dir)
let files = unzip("photos.zip", dir)             # for what is not text: unpack, then look
print(files.map(p => "{basename(p)} {human_size(stat(p).size)}").join("\n"))
```

### Summarize a log file

```balm
# sample data
write("app.log", """
    2026-03-01 10:00:01 INFO  started
    2026-03-01 10:00:07 ERROR db: connection refused
    2026-03-01 10:01:12 WARN  slow request (2300 ms)
    2026-03-01 10:02:40 ERROR db: connection refused
    2026-03-01 10:03:00 ERROR cache: timeout
    """)

let pattern = '^(?P<day>\S+) (?P<time>\S+) (?P<level>\w+)\s+(?P<text>.*)$'
let entries = read_lines("app.log").map(line => re_groups(line, pattern))

print(entries.count_by(e => e.level))
let errors = entries.filter(e => e.level == "ERROR").count_by(e => e.text)
for text, count in errors { print("{count:>3} x {text}") }
let slow = entries.flat_map(e => re_find_all(e.text, '\((\d+) ms\)').map(m => int(m[1])))
print("slowest request: {max(slow)} ms")
```

```output
{INFO: 1, ERROR: 3, WARN: 1}
  2 x db: connection refused
  1 x cache: timeout
slowest request: 2300 ms
```

### Generate a file from a template

A triple-quoted string is the template; the code's indentation is stripped.

```balm
let service = {name: "api", port: 8080, replicas: 3}
let hosts = range(service.replicas).map(i => "  - {service.name}-{i}.internal").join("\n")
write("deploy.yaml", """
    service: {service.name}
    port: {service.port}
    hosts:
    {hosts}
    """)
printn(read("deploy.yaml"))
```

```output
service: api
port: 8080
hosts:
  - api-0.internal
  - api-1.internal
  - api-2.internal
```

### Write a Markdown report

```balm
let steps = [
    {name: "build", seconds: 12.5, ok: true},
    {name: "test", seconds: 148.0, ok: false},
]
let lines = ["| step | time | result |", "|------|-----:|--------|"]
    + steps.map(s => "| {s.name} | {human_duration(s.seconds)} | {if s.ok { "pass" } else { "**fail**" }} |")
print(lines.join("\n"))
```

```output
| step | time | result |
|------|-----:|--------|
| build | 12.5s | pass |
| test | 2m 28s | **fail** |
```

### Compare and bump versions

```balm
let tags = ["v1.9.0", "v1.10.0", "v1.2.3"]
let latest = tags.sort_by(version_cmp).last()        # plain sort() would put v1.9.0 last
let [major, minor, patch] = latest.strip_prefix("v").split(".").map(int)
print(latest, "->", "v{major}.{minor}.{patch + 1}")
print(version_cmp("2.0", "10.0"), version_cmp("1.2.0", "1.2"))
```

```output
v1.10.0 -> v1.10.1
-1 0
```

### Date arithmetic

Times are plain numbers (seconds since 1970), so arithmetic is arithmetic.

```balm
let released = parse_date("2026-01-15")
let support_ends = released + 30 * 86400
print(date("%Y-%m-%d", support_ends), date("%A", released))
print("{(support_ends - released) / 86400:.0f} days of support")

let stamp = date("%Y%m%d-%H%M%S")          # for file names: 20260115-093000
let age_hours = (now() - released) / 3600   # hours since the release
```

```output
2026-02-14 Thursday
30 days of support
```

## Commands

### Git helpers

```balm
let branch = $(git branch --show-current)
let dirty = $(git status --porcelain) != ""
let changed = $(git diff --name-only HEAD).lines()
let last_tag = $?(git describe --tags --abbrev=0).out       # "" when there are no tags yet
let root = $(git rev-parse --show-toplevel)

if dirty { throw "commit or stash your changes first" }
if branch != "main" { throw "releases are cut from main, not {branch}" }

let version = "1.5.0"
$ git tag -a v{version} -m "Release {version}"
$ git push origin v{version}
```

### Run something in every repository

```balm
for repo in ls(".").filter(dir => is_dir("{dir}/.git")) {
    let status = cd(repo, () => $(git status --short))
    if status != "" {
        print("{repo}:\n{status.indent(4)}")
    }
}
```

### Run jobs in parallel

Start a batch, wait for it, start the next. `chunk()` sets how many run at once.

```balm
let videos = glob("videos/*.mp4")
let failed = []
for batch in videos.chunk(cpu_count()) {
    let jobs = batch.map(v => spawn(["ffmpeg", "-loglevel", "error", "-i", v, with_ext(v, "webm")], {capture: true}))
    for [video, result] in zip(batch, jobs.map(wait)) {
        print("{if result.ok { "ok  " } else { "FAIL" }} {video}")
        if !result.ok { failed.push({video: video, why: result.err.lines().last()}) }
    }
}
if !failed.is_empty() {
    eprint(table(failed))
    exit(1)
}
```

### Wait for a service to come up

```balm
fn wait_until(seconds, is_ready) {
    let deadline = clock() + seconds
    while !is_ready() {
        if clock() > deadline { throw "not ready after {seconds}s" }
        sleep(0.2)
    }
}

let server = spawn(["python", "-m", "http.server", "8000"])
defer kill(server)
wait_until(15, () => try { fetch("http://localhost:8000/", {timeout: 1}).ok } catch { false })
$ npm run integration-tests
```

### Keep going, and report failures at the end

```balm
let failed = []
for target in ["lint", "test", "docs"] {
    let result = $? make {target}
    if !result.ok { failed.push("{target} (exit code {result.code})") }
}
if !failed.is_empty() {
    eprint("failed: {failed.join(", ")}")
    exit(1)
}
```

### Borrow another language for one step

Pass code and data as arguments or on standard input; nothing needs escaping.

```balm
let code = '''
    import sys, statistics
    print(statistics.median(map(float, sys.argv[1:])))
    '''
let median = float($(python -c {code} {[3, 1, 4, 1, 5]}))

let people = [{name: "ada", age: 36}, {name: "bo", age: 28}]
let adults = from_json($(jq "map(select(.age > 30))" <<< {to_json(people)}))
```

### Scripts that run everywhere

```balm
let opener = match os() {
    "windows" => ["cmd", "/c", "start", ""]
    "macos" => ["open"]
    _ => ["xdg-open"]
}
$ {opener} report.html

let binary = "target/release/tool" + if os() == "windows" { ".exe" } else { "" }
let config_dir = env.APPDATA ?? env.XDG_CONFIG_HOME ?? "{home()}/.config"
$ legacy-tool --input {native_path("data/input.csv")}     # only for programs that insist on backslashes
```

## Network

### Call a JSON API

```balm
let found = fetch("https://api.github.com/search/repositories", {
    query: {q: "language:rust stars:>50000", per_page: 5},
    headers: {"User-Agent": "balm-script"},
}).json
for repo in found.items {
    print("{repo.stargazers_count:>7,}  {repo.full_name}")
}

let created = fetch("https://example.com/api/issues", {
    json: {title: "Disk almost full", labels: ["ops"]},              # a body makes it a POST
    headers: {Authorization: "Bearer {env.API_TOKEN ?? throw "API_TOKEN is not set"}"},
}).json
print("created issue {created.id}")
```

### Page through results

```balm
fn all_pages(url) {
    let results = []
    let page = 1
    while true {
        let batch = fetch(url, {query: {page: page, per_page: 100}}).json
        if batch.is_empty() { break }
        results += batch
        page += 1
    }
    results
}
let issues = all_pages("https://example.com/api/issues")
print("{len(issues)} issues, {issues.count(i => i.state == "open")} open")
```

### React to HTTP status codes

By default a status of 400 or above is an error (kind `http`, with `e.status`). Pass
`{check: false}` to look at the status yourself.

```balm
let response = fetch("https://example.com/api/users/42", {check: false})
let user = match response.status {
    200 => response.json
    404 => null
    code => throw "unexpected status {code}: {response.body.truncate(200)}"
}
print(user?.name ?? "no such user")
```

### Download and verify a checksum

```balm
let url = "https://example.com/releases/tool-1.2.tar.gz"
let expected = "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08"

let file = download(url, "vendor/{basename(url)}")
if hash_file(file) != expected {
    rm(file)
    throw "checksum mismatch for {file}"
}
$ tar xzf {file} -C vendor
```

## Robustness

### Handle only the error you expect

Catch the case you planned for and re-throw everything else, so a different problem is not
swallowed.

```balm
write("config.json", '{ this is not JSON')        # sample data: a broken file

fn load(path) {
    try {
        read_json(path)
    } catch e {
        if e.kind != "io" { throw e }             # a file that exists but is broken must not pass
        {}
    }
}
print(load("missing.json"))
print(try { load("config.json") } catch e { "stopped: {e.kind} error" })
```

```output
{}
stopped: json error
```

### Retry with a time limit

```balm
let health = retry(5, () => timeout(10, () => fetch("https://example.com/health").json), 1)

retry(3, () => {
    $ rsync -a build/ deploy@example.com:/srv/app/
}, 5)
```

`retry` waits 1, 2, 4, ... seconds between attempts and re-throws the last error if every attempt
fails. `timeout` kills the command it is waiting for when the limit is reached.

### Test your own functions

`assert_eq` shows both values when they differ. Keep tests next to the code, or in a file that
imports it and runs in CI.

```balm
fn slugify(title) {
    re_replace(title.lower().trim(), '[^a-z0-9]+', "-").trim("-")
}

assert_eq(slugify("Hello, World!"), "hello-world")
assert_eq(slugify("  Balm 0.1 released "), "balm-0-1-released")
assert(slugify("") == "", "an empty title stays empty")
print("all tests passed")
```

```output
all tests passed
```

`balm --check script.balm` finds syntax errors without running anything; it is a cheap first
step in CI or a pre-commit hook.
