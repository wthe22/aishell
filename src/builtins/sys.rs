//! Processes, system information, time, and script helpers.

use super::{Args, Builtin};
use crate::error::{BalmError, Ctl, Res};
use crate::exec::{self, ErrDest, OutDest, Pipeline, Stage, StdinSrc};
use crate::interp::{result_record, Interp};
use crate::reg;
use crate::value::{ProcHandle, Value};
use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone, Utc};
use indexmap::IndexMap;
use std::cell::RefCell;
use std::io::{Read, Write};
use std::process::Stdio;
use std::rc::Rc;
use std::sync::OnceLock;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

static START: OnceLock<Instant> = OnceLock::new();

pub fn init_clock() {
    START.get_or_init(Instant::now);
}

fn argv_arg(a: &Args, i: usize) -> Res<Vec<String>> {
    match a.get(i) {
        Value::List(l) => {
            let mut out = Vec::new();
            for x in l.borrow().iter() {
                match x {
                    Value::Str(s) => out.push(s.to_string()),
                    Value::Int(_) | Value::Float(_) | Value::Bool(_) => out.push(x.display()),
                    other => {
                        return a.fail(format!("command arguments must be strings or numbers, found {}", other.type_name()))
                    }
                }
            }
            if out.is_empty() || out[0].is_empty() {
                return a.fail("the command list is empty");
            }
            Ok(out)
        }
        Value::Str(_) => Err(BalmError::new(format!("{}(): the command must be a list of arguments, not one string", a.name))
            .kind("type")
            .hint(format!(
                "write {}([\"git\", \"status\"]) so every argument is explicit, or use the command syntax: $ git status",
                a.name
            ))
            .into()),
        _ => a.bad(i, "a list like [\"program\", \"arg\"]"),
    }
}

fn env_opt(o: &super::Opts) -> Res<Vec<(String, Option<String>)>> {
    let mut env = Vec::new();
    if let Some(r) = o.record("env")? {
        for (k, v) in r.borrow().iter() {
            env.push((k.clone(), if v.is_null() { None } else { Some(v.display()) }));
        }
    }
    Ok(env)
}

/// Where a time is shown: this machine's zone, UTC, or a fixed distance from UTC.
#[derive(Clone, Copy)]
enum Zone {
    Local,
    Utc,
    Offset(chrono::FixedOffset),
}

/// `"utc"`, `"local"`, or an offset: `"+07:00"`, `"-0330"`, `"+7"`.
fn parse_zone(text: &str) -> Result<Zone, String> {
    let t = text.trim();
    match t.to_ascii_lowercase().as_str() {
        "utc" | "z" | "gmt" => return Ok(Zone::Utc),
        "local" => return Ok(Zone::Local),
        _ => {}
    }
    let offset = || -> Option<chrono::FixedOffset> {
        let sign = match t.chars().next()? {
            '+' => 1,
            '-' => -1,
            _ => return None,
        };
        let digits = &t[1..];
        let (h, m) = match digits.split_once(':') {
            Some((h, m)) => (h, m),
            None if digits.len() > 2 => digits.split_at(digits.len() - 2),
            None => (digits, "0"),
        };
        if h.is_empty() || !h.bytes().chain(m.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let (h, m): (i32, i32) = (h.parse().ok()?, m.parse().ok()?);
        if h > 14 || m > 59 {
            return None;
        }
        chrono::FixedOffset::east_opt(sign * (h * 3600 + m * 60))
    };
    offset().map(Zone::Offset).ok_or_else(|| {
        format!(
            "the zone {} is not known: give \"utc\", \"local\" or a distance from UTC such as \"+07:00\" (zone names are not understood)",
            crate::value::quote_str(text)
        )
    })
}

fn fmt_time(ts: f64, fmt: &str, zone: Zone) -> Result<String, String> {
    use std::fmt::Write as _;
    if !ts.is_finite() {
        return Err("the timestamp is not a finite number".to_string());
    }
    let secs = ts.floor() as i64;
    let nanos = ((ts - ts.floor()) * 1e9) as u32;
    let mut out = String::new();
    let range = || "the timestamp is out of range".to_string();
    let r = match zone {
        Zone::Utc => {
            let dt = Utc.timestamp_opt(secs, nanos).single().ok_or_else(range)?;
            write!(out, "{}", dt.format(fmt))
        }
        Zone::Local => {
            let dt = Local.timestamp_opt(secs, nanos).single().ok_or_else(range)?;
            write!(out, "{}", dt.format(fmt))
        }
        Zone::Offset(offset) => {
            let dt = offset.timestamp_opt(secs, nanos).single().ok_or_else(range)?;
            write!(out, "{}", dt.format(fmt))
        }
    };
    r.map_err(|_| format!("invalid date format `{}` (uses strftime codes such as %Y-%m-%d %H:%M:%S)", fmt))?;
    Ok(out)
}

fn local_ts(n: NaiveDateTime) -> Option<f64> {
    Local.from_local_datetime(&n).earliest().map(|d| d.timestamp() as f64 + d.timestamp_subsec_nanos() as f64 / 1e9)
}

fn parse_time(text: &str, fmt: Option<&str>) -> Option<f64> {
    let with_tz = |d: DateTime<chrono::FixedOffset>| d.timestamp() as f64 + d.timestamp_subsec_nanos() as f64 / 1e9;
    let text = text.trim();
    if let Some(fmt) = fmt {
        if let Ok(d) = DateTime::parse_from_str(text, fmt) {
            return Some(with_tz(d));
        }
        if let Ok(n) = NaiveDateTime::parse_from_str(text, fmt) {
            return local_ts(n);
        }
        if let Ok(d) = NaiveDate::parse_from_str(text, fmt) {
            return local_ts(d.and_hms_opt(0, 0, 0)?);
        }
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some(with_tz(d));
    }
    for f in ["%Y-%m-%d %H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%d %H:%M", "%Y-%m-%dT%H:%M", "%Y/%m/%d %H:%M:%S"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(text, f) {
            return local_ts(n);
        }
    }
    for f in ["%Y-%m-%d", "%Y/%m/%d"] {
        if let Ok(d) = NaiveDate::parse_from_str(text, f) {
            return local_ts(d.and_hms_opt(0, 0, 0)?);
        }
    }
    None
}

fn now_ts() -> f64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

pub fn human_size(bytes: f64) -> String {
    let units = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut v = bytes.abs();
    let mut u = 0;
    while v >= 1024.0 && u < units.len() - 1 {
        v /= 1024.0;
        u += 1;
    }
    let sign = if bytes < 0.0 { "-" } else { "" };
    if u == 0 {
        format!("{}{} B", sign, v as u64)
    } else if v >= 100.0 {
        format!("{}{:.0} {}", sign, v, units[u])
    } else {
        format!("{}{:.1} {}", sign, v, units[u])
    }
}

pub fn human_duration(secs: f64) -> String {
    let s = secs.abs();
    if s < 1.0 {
        return format!("{}ms", (s * 1000.0).round() as u64);
    }
    if s < 60.0 {
        return format!("{:.1}s", s);
    }
    let total = s.round() as u64;
    let (d, h, m, sec) = (total / 86400, (total % 86400) / 3600, (total % 3600) / 60, total % 60);
    if d > 0 {
        format!("{}d {}h", d, h)
    } else if h > 0 {
        format!("{}h {}m", h, m)
    } else {
        format!("{}m {}s", m, sec)
    }
}

fn proc_arg(a: &Args, i: usize) -> Res<Rc<RefCell<ProcHandle>>> {
    match a.get(i) {
        Value::Proc(p) => Ok(p.clone()),
        _ => a.bad(i, "a process (from spawn())"),
    }
}

fn finish_proc(p: &mut ProcHandle, status: std::process::ExitStatus) -> Value {
    let code = status.code().unwrap_or(-1);
    let out = p.out.take().map(|t| t.join().unwrap_or_default()).unwrap_or_default();
    let err = p.err.take().map(|t| t.join().unwrap_or_default()).unwrap_or_default();
    let r = result_record(code == 0, Value::Int(code as i64), &exec::decode_output(&out), &exec::decode_output(&err));
    p.child = None;
    p.result = Some(r.clone());
    r
}

fn usage_text(it: &Interp, spec: &IndexMap<String, Value>) -> String {
    let script = it
        .script_path
        .as_ref()
        .map(|s| std::path::Path::new(s).file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default())
        .unwrap_or_else(|| "script".to_string());
    let mut out = format!("usage: balm {} [options] [arguments]\n\noptions:\n", script);
    for (k, v) in spec {
        let flag = format!("--{}", k.replace('_', "-"));
        let line = match v {
            Value::Bool(false) => format!("  {}", flag),
            Value::Bool(true) => format!("  --no-{}", k.replace('_', "-")),
            Value::Null => format!("  {} <value>", flag),
            Value::List(_) => format!("  {} <value>  (repeatable)", flag),
            other => format!("  {} <{}>  (default: {})", flag, other.type_name(), other.display()),
        };
        out.push_str(&line);
        out.push('\n');
    }
    out.push_str("  --help");
    out
}

pub fn register(v: &mut Vec<Builtin>) {
    reg!(v, "process", "run", "run(argv, options?) -> {ok, code, out, err}",
        "Run a program from a list of arguments and return a result record; it does not fail on a non-zero exit\n(unless {check: true}). The function form of `$?(...)`, for when you need options.\nOptions: cwd, env (record; null removes a variable), stdin (text), timeout (seconds),\ncheck (fail on non-zero exit), capture (false = stream output to the terminal instead).\n  let r = run([\"git\", \"status\", \"--short\"], {cwd: repo})\n  if !r.ok { print(r.err) }\n  run([\"npm\", \"test\"], {timeout: 120, check: true, capture: false})",
        |it, a| {
            a.arity(1, 2)?;
            let argv = argv_arg(a, 0)?;
            let o = a.opts(1, &["cwd", "env", "stdin", "timeout", "check", "capture"])?;
            let capture = o.bool("capture", true)?;
            let check = o.bool("check", false)?;
            let stdin = match o.get("stdin") {
                None => StdinSrc::Inherit,
                Some(Value::Str(s)) => StdinSrc::Text(s.as_bytes().to_vec()),
                Some(other) => return a.fail(format!("option `stdin` must be a str, got {}", other.type_name())),
            };
            let own_timeout = o.num("timeout")?;
            let mut deadline = it.deadline();
            if let Some(t) = own_timeout {
                let d = Instant::now() + Duration::from_secs_f64(t.max(0.0));
                deadline = Some(deadline.map_or(d, |x| x.min(d)));
            }
            let display = exec::display_argv(&argv);
            let cwd = o.str("cwd")?;
            if crate::dry::on() {
                let no_place = if crate::dry::may_run(&argv) { crate::dry::no_place_to_run(cwd.as_deref()) } else { None };
                if crate::dry::may_run(&argv) && no_place.is_none() {
                    crate::dry::count_run();
                } else {
                    // the program is looked up as in a real run, so a name that does not exist still fails
                    match exec::resolve(&argv[0]) {
                        Ok(_) => {}
                        Err(e) if !check => {
                            let code = e.extra.iter().find(|(k, _)| k == "code").map(|(_, v)| v.clone()).unwrap_or(Value::Int(127));
                            return Ok(result_record(false, code, "", &e.msg));
                        }
                        Err(e) => return Err(e.into()),
                    }
                    crate::dry::skip(|| match &cwd {
                        Some(dir) => format!("run {} (in {}){}", display, crate::dry::path(dir), no_place.unwrap_or_default()),
                        None => format!("run {}{}", display, no_place.unwrap_or_default()),
                    });
                    return Ok(result_record(true, Value::Int(0), "", ""));
                }
            }
            let pipeline = Pipeline {
                stages: vec![Stage { argv, env: env_opt(&o)?, stderr: ErrDest::Default }],
                stdin,
                stdout: if capture { OutDest::Capture } else { OutDest::Inherit },
                capture_stderr: capture,
                cwd,
                deadline,
            };
            let _ = std::io::stdout().flush();
            match exec::run_pipeline(pipeline) {
                Ok(outcome) => {
                    let code = outcome.code();
                    if check && code != 0 {
                        return Err(BalmError::new(format!("command failed with exit code {}: {}", code, display))
                            .kind("command")
                            .with("code", Value::Int(code as i64))
                            .with("cmd", Value::str(&display))
                            .with("out", Value::str(exec::decode_output(&outcome.out)))
                            .with("err", Value::str(exec::decode_output(&outcome.err)))
                            .into());
                    }
                    Ok(result_record(
                        code == 0,
                        Value::Int(code as i64),
                        &exec::decode_output(&outcome.out),
                        &exec::decode_output(&outcome.err),
                    ))
                }
                Err(e) if e.kind == "timeout" => {
                    it.check_deadline()?;
                    Err(BalmError::new(format!(
                        "timed out after {}s: {}",
                        crate::value::fmt_float(own_timeout.unwrap_or(0.0)).trim_end_matches(".0"),
                        display
                    ))
                    .kind("timeout")
                    .with("cmd", Value::str(&display))
                    .into())
                }
                Err(e) if e.kind == "command" && !check => {
                    let code = e.extra.iter().find(|(k, _)| k == "code").map(|(_, v)| v.clone()).unwrap_or(Value::Int(127));
                    Ok(result_record(false, code, "", &e.msg))
                }
                Err(e) => Err(e.into()),
            }
        });
    reg!(v, "process", "spawn", "spawn(argv, options?) -> process",
        "Start a program in the background and return a process handle immediately.\nUse wait(p) for its result, is_running(p) to poll, kill(p) to stop it. Its stdin is closed.\nOptions: cwd, env, capture (true = collect out/err for wait() instead of printing them).\n  let server = spawn([\"python\", \"-m\", \"http.server\", \"8000\"])\n  defer kill(server)",
        |_it, a| {
            a.arity(1, 2)?;
            let argv = argv_arg(a, 0)?;
            let o = a.opts(1, &["cwd", "env", "capture"])?;
            let capture = o.bool("capture", false)?;
            let program = exec::resolve(&argv[0])?;
            if crate::dry::on() {
                let no_place = if crate::dry::may_run(&argv) { crate::dry::no_place_to_run(o.str("cwd")?.as_deref()) } else { None };
                if crate::dry::may_run(&argv) && no_place.is_none() {
                    crate::dry::count_run();
                } else {
                    // a handle of a process that already ended well: wait() answers at once
                    crate::dry::skip(|| format!("start {} (in the background){}", exec::display_argv(&argv), no_place.unwrap_or_default()));
                    return Ok(Value::Proc(Rc::new(RefCell::new(ProcHandle {
                        child: None,
                        pid: 0,
                        cmd: exec::display_argv(&argv),
                        out: None,
                        err: None,
                        result: Some(result_record(true, Value::Int(0), "", "")),
                    }))));
                }
            }
            let mut cmd = exec::make_command(&program, &argv[1..]);
            if let Some(cwd) = o.str("cwd")? {
                cmd.current_dir(cwd);
            }
            for (k, val) in env_opt(&o)? {
                match val {
                    Some(val) => cmd.env(k, val),
                    None => cmd.env_remove(k),
                };
            }
            cmd.stdin(Stdio::null());
            if capture {
                cmd.stdout(Stdio::piped());
                cmd.stderr(Stdio::piped());
            }
            let _ = std::io::stdout().flush();
            let mut child = cmd.spawn().map_err(|e| {
                Ctl::from(BalmError::new(format!("cannot run '{}': {}", argv[0], e)).kind("command").with("code", Value::Int(126)))
            })?;
            fn reader<R: Read + Send + 'static>(r: Option<R>) -> Option<std::thread::JoinHandle<Vec<u8>>> {
                r.map(|mut r| {
                    std::thread::spawn(move || {
                        let mut buf = Vec::new();
                        let _ = r.read_to_end(&mut buf);
                        buf
                    })
                })
            }
            let out = reader(child.stdout.take());
            let err = reader(child.stderr.take());
            let pid = child.id();
            Ok(Value::Proc(Rc::new(RefCell::new(ProcHandle {
                child: Some(child),
                pid,
                cmd: exec::display_argv(&argv),
                out,
                err,
                result: None,
            }))))
        });
    reg!(v, "process", "wait", "wait(process, timeout?) -> {ok, code, out, err}",
        "Wait for a spawned process to finish and return its result (out/err are filled when spawned with {capture: true}).\nWith a timeout in seconds, fails with a timeout error if the process is still running (it keeps running).\n  let jobs = urls.map(u => spawn([\"curl\", \"-sO\", u]))\n  let results = jobs.map(wait)",
        |it, a| {
            a.arity(1, 2)?;
            let p = proc_arg(a, 0)?;
            if let Some(r) = &p.borrow().result {
                return Ok(r.clone());
            }
            let mut deadline = it.deadline();
            if let Some(t) = a.opt_num(1)? {
                let d = Instant::now() + Duration::from_secs_f64(t.max(0.0));
                deadline = Some(deadline.map_or(d, |x| x.min(d)));
            }
            let mut h = p.borrow_mut();
            let Some(child) = h.child.as_mut() else { return a.fail("the process has no result") };
            let status = match deadline {
                None => child.wait().map_err(|e| Ctl::from(BalmError::new(format!("wait(): {}", e))))?,
                Some(d) => loop {
                    match child.try_wait() {
                        Ok(Some(st)) => break st,
                        Ok(None) => {
                            if Instant::now() >= d {
                                let cmd = h.cmd.clone();
                                drop(h);
                                it.check_deadline()?;
                                return Err(BalmError::new(format!("timed out waiting for: {}", cmd)).kind("timeout").into());
                            }
                            std::thread::sleep(Duration::from_millis(10));
                        }
                        Err(e) => return a.fail(e.to_string()),
                    }
                },
            };
            Ok(finish_proc(&mut h, status))
        });
    reg!(v, "process", "kill", "kill(process) -> bool",
        "Stop a spawned process. Returns true if it was still running.",
        |_it, a| {
            a.arity(1, 1)?;
            let p = proc_arg(a, 0)?;
            let mut h = p.borrow_mut();
            let Some(child) = h.child.as_mut() else { return Ok(Value::Bool(false)) };
            if let Ok(Some(st)) = child.try_wait() {
                finish_proc(&mut h, st);
                return Ok(Value::Bool(false));
            }
            let _ = child.kill();
            if let Ok(st) = child.wait() {
                finish_proc(&mut h, st);
            }
            Ok(Value::Bool(true))
        });
    reg!(v, "process", "is_running", "is_running(process) -> bool", "True while a spawned process has not exited.", |_it, a| {
        a.arity(1, 1)?;
        let p = proc_arg(a, 0)?;
        let mut h = p.borrow_mut();
        let Some(child) = h.child.as_mut() else { return Ok(Value::Bool(false)) };
        match child.try_wait() {
            Ok(Some(st)) => {
                finish_proc(&mut h, st);
                Ok(Value::Bool(false))
            }
            Ok(None) => Ok(Value::Bool(true)),
            Err(_) => Ok(Value::Bool(false)),
        }
    });
    reg!(v, "process", "pid", "pid(process?) -> int", "The process id of a spawned process, or of Balm itself when called without arguments.", |_it, a| {
        a.arity(0, 1)?;
        if a.has(0) {
            Ok(Value::Int(proc_arg(a, 0)?.borrow().pid as i64))
        } else {
            Ok(Value::Int(exec::process_id() as i64))
        }
    });
    reg!(v, "process", "which", "which(name) -> str | null",
        "The full path of a program found on PATH (honoring PATHEXT on Windows), or null if it is not installed.\nThis is the program a command would run; `balm` is always the running interpreter itself.\n  if which(\"docker\") == null { throw \"docker is required\" }",
        |_it, a| {
            a.arity(1, 1)?;
            Ok(match exec::which(&a.str(0)?) {
                Some(p) => Value::str(super::fs::slash(&p.to_string_lossy())),
                None => Value::Null,
            })
        });

    // ----------------------------------------------------------- system
    reg!(v, "system", "os", "os() -> str", "The operating system: \"windows\", \"linux\" or \"macos\" (and \"wasi\" in the browser playground).\n  let exe = if os() == \"windows\" { \"app.exe\" } else { \"app\" }", |_it, a| {
        a.arity(0, 0)?;
        Ok(Value::str(if cfg!(target_family = "wasm") { "wasi" } else { std::env::consts::OS }))
    });
    reg!(v, "system", "arch", "arch() -> str", "The CPU architecture, e.g. \"x86_64\" or \"aarch64\".", |_it, a| {
        a.arity(0, 0)?;
        Ok(Value::str(std::env::consts::ARCH))
    });
    reg!(v, "system", "cpu_count", "cpu_count() -> int", "Number of available CPU cores.\n  $ make -j{cpu_count()}", |_it, a| {
        a.arity(0, 0)?;
        Ok(Value::Int(std::thread::available_parallelism().map(|n| n.get() as i64).unwrap_or(1)))
    });
    reg!(v, "system", "term_size", "term_size() -> {cols, rows} | null",
        "Size of the terminal that output goes to, or null when stdout is a file or a pipe\n(so `term_size() != null` asks: is a person reading this in a terminal?).\n  let width = term_size()?.cols ?? 80\n  print(\"-\".repeat(width))",
        |_it, a| {
            a.arity(0, 0)?;
            Ok(match crate::term::size() {
                Some((cols, rows)) => {
                    let mut m = indexmap::IndexMap::new();
                    m.insert("cols".to_string(), Value::Int(cols as i64));
                    m.insert("rows".to_string(), Value::Int(rows as i64));
                    Value::record(m)
                }
                None => Value::Null,
            })
        });
    reg!(v, "system", "exe_path", "exe_path() -> str",
        "Path of the running balm executable. A command named `balm` already runs it, so this is for passing the path on.\n  $ balm other.balm --flag            # the same interpreter that runs this script\n  let argv = [exe_path(), \"-c\", code]",
        |_it, a| {
            a.arity(0, 0)?;
            let p = std::env::current_exe().map_err(|e| Ctl::from(BalmError::new(format!("exe_path(): {}", e))))?;
            Ok(Value::str(super::fs::slash(&p.to_string_lossy())))
        });
    reg!(v, "system", "script_path", "script_path() -> str | null", "Absolute path of the running script file (null in the REPL or with -c).", |it, a| {
        a.arity(0, 0)?;
        Ok(it.script_path.as_ref().map(|s| Value::str(super::fs::abs_path(s))).unwrap_or(Value::Null))
    });
    reg!(v, "system", "script_dir", "script_dir() -> str",
        "Directory containing the running script (the current directory in the REPL or with -c).\nUse it to find files that live next to the script.\n  let cfg = read_json(join_path(script_dir(), \"config.json\"))",
        |it, a| {
            a.arity(0, 0)?;
            Ok(match &it.script_path {
                Some(s) => {
                    let abs = super::fs::abs_path(s);
                    Value::str(match abs.rfind('/') {
                        Some(0) => "/",
                        Some(i) => &abs[..i],
                        None => ".",
                    })
                }
                None => Value::str(super::fs::abs_path(".")),
            })
        });
    reg!(v, "system", "parse_args", "parse_args(spec, argv?) -> record",
        "Parse command-line options (from `args` by default) according to a record of names and default values.\nThe default's type decides how the option is parsed: false = flag, int/float/str = typed value,\n[] = repeatable, null = optional text. Underscores in names become dashes on the command line.\nPositional arguments are returned under `_`. `--help` prints usage and exits. Unknown options are errors\n(exit code 2, with the usage text). Also accepted: `--name=value`, `--no-flag`, `--` to end the options,\nand a single-letter form like `-j 8` when only one option starts with that letter.\n  let opts = parse_args({verbose: false, jobs: 4, out: \"dist\", tag: []})\n  # balm build.balm --verbose --jobs 8 --tag a --tag b src\n  # opts == {verbose: true, jobs: 8, out: \"dist\", tag: [\"a\", \"b\"], _: [\"src\"]}",
        |it, a| {
            a.arity(1, 2)?;
            let spec: IndexMap<String, Value> = a.record(0)?.borrow().clone();
            let argv: Vec<String> = if a.has(1) {
                a.items(1)?.iter().map(|x| x.display()).collect()
            } else {
                match crate::interp::Scope::lookup(&it.globals, "args") {
                    Some(Value::List(l)) => l.borrow().iter().map(|x| x.display()).collect(),
                    _ => vec![],
                }
            };
            let mut out: IndexMap<String, Value> = spec.iter().map(|(k, d)| (k.clone(), super::core::deep_clone(d))).collect();
            let mut rest = Vec::new();
            let bad = |msg: String| -> Ctl {
                BalmError::new(msg).kind("usage").hint(usage_text(it, &spec)).into()
            };
            let mut i = 0;
            while i < argv.len() {
                let arg = &argv[i];
                i += 1;
                if arg == "--" {
                    rest.extend(argv[i..].iter().map(Value::str));
                    break;
                }
                if arg == "--help" || arg == "-h" {
                    println!("{}", usage_text(it, &spec));
                    return Err(Ctl::Exit(0));
                }
                let is_long = arg.starts_with("--") && arg.len() > 2;
                let is_short = !is_long && arg.starts_with('-') && arg.len() == 2 && !arg.as_bytes()[1].is_ascii_digit();
                if !is_long && !is_short {
                    rest.push(Value::str(arg));
                    continue;
                }
                let (raw, inline) = match arg.split_once('=') {
                    Some((n, val)) if is_long => (n.to_string(), Some(val.to_string())),
                    _ => (arg.clone(), None),
                };
                let mut negated = false;
                let key = if is_long {
                    let name = raw[2..].replace('-', "_");
                    if spec.contains_key(&name) {
                        name
                    } else if let Some(n) = name.strip_prefix("no_").filter(|n| matches!(spec.get(*n), Some(Value::Bool(_)))) {
                        negated = true;
                        n.to_string()
                    } else {
                        // a near miss by spelling, or else the one option this is the beginning of
                        let starting: Vec<&String> = spec.keys().filter(|k| !name.is_empty() && k.starts_with(&name)).collect();
                        let near = crate::error::closest(&name, spec.keys().map(|k| k.as_str()))
                            .or(if starting.len() == 1 { Some(starting[0].clone()) } else { None });
                        return Err(bad(match near {
                            Some(n) => format!("unknown option {} (did you mean --{}?)", raw, n.replace('_', "-")),
                            None => format!("unknown option {}", raw),
                        }));
                    }
                } else {
                    let c = &raw[1..];
                    let matches: Vec<&String> = spec.keys().filter(|k| k.starts_with(c)).collect();
                    if matches.len() != 1 {
                        return Err(bad(format!("unknown option {}", raw)));
                    }
                    matches[0].clone()
                };
                let default = spec.get(&key).cloned().unwrap_or(Value::Null);
                if let Value::Bool(_) = default {
                    let val = match inline.as_deref() {
                        None => true,
                        Some("true") | Some("1") | Some("yes") => true,
                        Some("false") | Some("0") | Some("no") => false,
                        Some(other) => return Err(bad(format!("option --{} expects true or false, got '{}'", key.replace('_', "-"), other))),
                    };
                    out.insert(key, Value::Bool(val != negated));
                    continue;
                }
                let text = match inline {
                    Some(t) => t,
                    None => {
                        if i >= argv.len() {
                            return Err(bad(format!("option {} needs a value", raw)));
                        }
                        i += 1;
                        argv[i - 1].clone()
                    }
                };
                let parsed = match &default {
                    Value::Int(_) => match super::core::parse_int(&text) {
                        Some(n) => Value::Int(n),
                        None => return Err(bad(format!("option {} expects an integer, got '{}'", raw, text))),
                    },
                    Value::Float(_) => match text.parse::<f64>() {
                        Ok(f) => Value::Float(f),
                        Err(_) => return Err(bad(format!("option {} expects a number, got '{}'", raw, text))),
                    },
                    _ => Value::str(&text),
                };
                match out.get(&key) {
                    Some(Value::List(l)) if matches!(default, Value::List(_)) => l.borrow_mut().push(parsed),
                    _ => {
                        out.insert(key, parsed);
                    }
                }
            }
            out.insert("_".to_string(), Value::list(rest));
            Ok(Value::record(out))
        });
    reg!(v, "control", "timeout", "timeout(seconds, fn) -> value",
        "Run a function with a time limit. If it is still running when the time is up, the command it is\nwaiting on is killed and a `timeout` error is raised. Returns the function's result otherwise.\n  timeout(60, () => { $ cargo test })\n  let page = timeout(5, () => fetch(url).body)",
        |it, a| {
            a.arity(2, 2)?;
            let secs = a.num(0)?;
            let f = a.func(1)?;
            if !(secs >= 0.0) || !secs.is_finite() {
                return a.fail("the time limit must be a non-negative number of seconds");
            }
            it.deadlines.push((Instant::now() + Duration::from_secs_f64(secs), secs));
            let r = it.call_value(&f, vec![], a.span);
            it.deadlines.pop();
            r
        });
    reg!(v, "control", "retry", "retry(times, fn, delay?) -> value",
        "Call a function until it succeeds, at most `times` times, sleeping `delay` seconds between attempts\n(the delay doubles after each failure, up to one minute). Returns the function's result, or re-raises the last error.\n  let body = retry(5, () => fetch(url).body, 1)",
        |it, a| {
            a.arity(2, 3)?;
            let times = a.int(0)?;
            let f = a.func(1)?;
            let mut delay = a.opt_num(2)?.unwrap_or(0.0).max(0.0);
            let longest = delay.max(60.0);
            if times < 1 {
                return a.fail("times must be at least 1");
            }
            let mut attempt = 1;
            loop {
                match it.call_value(&f, vec![], a.span) {
                    Err(Ctl::Err(e)) if attempt < times && it.check_deadline().is_ok() => {
                        let _ = e;
                        if delay > 0.0 {
                            sleep_checked(it, delay)?;
                            delay = (delay * 2.0).min(longest);
                        }
                        attempt += 1;
                    }
                    other => return other,
                }
            }
        });

    // ------------------------------------------------------------- time
    reg!(v, "time", "sleep", "sleep(seconds)", "Pause for a number of seconds (fractions allowed).\n  sleep(0.5)", |it, a| {
        a.arity(1, 1)?;
        let secs = a.num(0)?;
        if !(secs >= 0.0) || !secs.is_finite() {
            return a.fail("the duration must be a non-negative number of seconds");
        }
        sleep_checked(it, secs)?;
        Ok(Value::Null)
    });
    reg!(v, "time", "now", "now() -> float", "Current time as seconds since the Unix epoch (with fractions). Format it with date().", |_it, a| {
        a.arity(0, 0)?;
        Ok(Value::Float(now_ts()))
    });
    reg!(v, "time", "clock", "clock() -> float",
        "Seconds since Balm started, from a steady clock: use it to measure elapsed time.\n  let t = clock()\n  $ cargo build\n  print(\"took {human_duration(clock() - t)}\")",
        |_it, a| {
            a.arity(0, 0)?;
            Ok(Value::Float(START.get_or_init(Instant::now).elapsed().as_secs_f64()))
        });
    reg!(v, "time", "date", "date(format?, timestamp?, zone?) -> str",
        "Format a time in the local time zone (default: now, as \"%Y-%m-%d %H:%M:%S\"). Uses strftime codes.\nA third argument shows it in another time zone: \"utc\", or an offset from UTC written \"+07:00\",\n\"-03:30\" or \"+7\" (zone names such as Asia/Tokyo are not understood).\n  date()                    # \"2026-03-01 14:05:09\"\n  date(\"%Y%m%d-%H%M%S\")     # for file names\n  date(\"%H:%M\", stat(f).modified)\n  date(\"%Y-%m-%d %H:%M\", parse_date(\"2026-03-01T23:30:00Z\"), \"+07:00\")   # \"2026-03-02 06:30\"",
        |_it, a| {
            a.arity(0, 3)?;
            let fmt = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_else(|| "%Y-%m-%d %H:%M:%S".to_string());
            let ts = a.opt_num(1)?.unwrap_or_else(now_ts);
            let zone = match a.opt_str(2)? {
                Some(z) => parse_zone(&z).map_err(|m| Ctl::from(BalmError::new(format!("date(): {}", m))))?,
                None => Zone::Local,
            };
            fmt_time(ts, &fmt, zone).map(Value::str).map_err(|m| BalmError::new(format!("date(): {}", m)).into())
        });
    reg!(v, "time", "date_utc", "date_utc(format?, timestamp?) -> str",
        "Like date(), but in UTC (default format is ISO 8601: \"%Y-%m-%dT%H:%M:%SZ\").",
        |_it, a| {
            a.arity(0, 2)?;
            let fmt = a.opt_str(0)?.map(|s| s.to_string()).unwrap_or_else(|| "%Y-%m-%dT%H:%M:%SZ".to_string());
            let ts = a.opt_num(1)?.unwrap_or_else(now_ts);
            fmt_time(ts, &fmt, Zone::Utc).map(Value::str).map_err(|m| BalmError::new(format!("date_utc(): {}", m)).into())
        });
    reg!(v, "time", "parse_date", "parse_date(text, format?) -> float",
        "Parse a date/time into seconds since the epoch. Without a format, accepts ISO 8601 / RFC 3339 and\ncommon forms like \"2026-03-01\" or \"2026-03-01 14:05:09\" (local time unless an offset is given).\nSo a text cut out of a UTC time must keep its Z, or get it back: parse_date(text + \"Z\").\nWith a format the text must have exactly that form: parse_date(\"2026/03/01\", \"%Y/%m/%d\").\n  let age_days = (now() - parse_date(\"2026-01-01\")) / 86400",
        |_it, a| {
            a.arity(1, 2)?;
            let text = a.str(0)?;
            let fmt = a.opt_str(1)?;
            match parse_time(&text, fmt.as_deref()) {
                Some(ts) => Ok(Value::Float(ts)),
                None => a.fail(format!("cannot parse {} as a date", crate::value::quote_str(&text))),
            }
        });
    reg!(v, "strings", "human_size", "human_size(bytes) -> str", "A byte count as readable text.\n  human_size(1536)  # \"1.5 KB\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(human_size(a.num(0)?)))
    });
    reg!(v, "strings", "human_duration", "human_duration(seconds) -> str", "A duration as readable text.\n  human_duration(75)  # \"1m 15s\"", |_it, a| {
        a.arity(1, 1)?;
        Ok(Value::str(human_duration(a.num(0)?)))
    });
}

/// Sleep, but wake up and fail if an enclosing `timeout()` expires.
pub fn sleep_checked(it: &mut Interp, secs: f64) -> Res<()> {
    let end = Instant::now() + Duration::from_secs_f64(secs);
    match it.deadline() {
        None => std::thread::sleep(Duration::from_secs_f64(secs)),
        Some(d) => {
            let until = end.min(d);
            let now = Instant::now();
            if until > now {
                std::thread::sleep(until - now);
            }
            it.check_deadline()?;
        }
    }
    Ok(())
}
