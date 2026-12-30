//! The `balm` command: its arguments, running and checking scripts, exit codes.

use crate::error::{add_source, BalmError, Ctl};
use crate::interp::Interp;
use crate::{builtins, dry, help, journal, parser, value};
use std::io::{IsTerminal, Read, Write};

/// The evaluator is recursive, so it runs on a thread with a generous stack.
const STACK_SIZE: usize = 512 * 1024 * 1024;

/// The interactive shell needs a terminal to read lines from; a browser has none (the
/// playground page does the reading there, see web/).
#[cfg(not(target_family = "wasm"))]
fn interactive_shell() -> i32 {
    if dry::on() {
        dry::say("this session changes nothing and starts no program; each such step is only listed");
    }
    crate::repl::run()
}

#[cfg(target_family = "wasm")]
fn interactive_shell() -> i32 {
    eprintln!("balm: the interactive shell needs a terminal");
    1
}

pub fn main() {
    let code = std::thread::Builder::new()
        .stack_size(STACK_SIZE)
        .spawn(real_main)
        .map(|h| h.join().unwrap_or(101))
        .unwrap_or_else(|_| real_main());
    let _ = std::io::stdout().flush();
    std::process::exit(code);
}

#[cfg(windows)]
fn enable_ansi() {
    extern "system" {
        fn GetStdHandle(n: u32) -> *mut std::ffi::c_void;
        fn GetConsoleMode(h: *mut std::ffi::c_void, mode: *mut u32) -> i32;
        fn SetConsoleMode(h: *mut std::ffi::c_void, mode: u32) -> i32;
    }
    // STD_OUTPUT_HANDLE = -11, STD_ERROR_HANDLE = -12; 0x4 = ENABLE_VIRTUAL_TERMINAL_PROCESSING
    for id in [0xFFFF_FFF5u32, 0xFFFF_FFF4u32] {
        unsafe {
            let h = GetStdHandle(id);
            let mut mode = 0u32;
            if GetConsoleMode(h, &mut mode) != 0 {
                SetConsoleMode(h, mode | 0x0004);
            }
        }
    }
}

#[cfg(not(windows))]
fn enable_ansi() {}

fn report(e: &BalmError) {
    let _ = std::io::stdout().flush();
    journal::error(e);
    if e.kind == "usage" {
        // A wrong command line is the mistake of whoever ran the script, not of the script:
        // show the problem and the usage text, without a source excerpt.
        eprintln!("error: {}", e.msg);
        if let Some(usage) = &e.hint {
            eprintln!("\n{}", usage);
        }
        return;
    }
    eprint!("{}", e.render(builtins::core::use_color(std::io::stderr().is_terminal())));
    if let Some(note) = dry::error_note() {
        eprintln!("{}", note);
    }
}

fn real_main() -> i32 {
    enable_ansi();
    builtins::sys::init_clock();
    let mut argv: Vec<String> = std::env::args().skip(1).collect();
    // The options of a dry run (src/dry.rs) come before everything else on the command line.
    dry::init();
    let mut allowed = false;
    loop {
        match argv.first().map(|s| s.as_str()) {
            Some("--dry-run") | Some("-n") => {
                dry::enable();
                argv.remove(0);
            }
            Some("--allow") => {
                if !argv.get(1).map(|command| dry::allow(command)).unwrap_or(false) {
                    eprintln!("balm: --allow needs the first words of a command that may really run, e.g. --allow \"git status\"");
                    return 2;
                }
                allowed = true;
                argv.drain(..2);
            }
            _ => break,
        }
    }
    if allowed && !dry::on() {
        eprintln!("balm: --allow only means something in a dry run: add --dry-run");
        return 2;
    }
    // `balm run script.balm`, as cargo, npm and deno have it (unless a file is really called `run`)
    if argv.len() > 1 && argv[0] == "run" && !std::path::Path::new("run").exists() {
        argv.remove(0);
    }
    journal::begin(&argv);
    let code = dispatch(&argv);
    if dry::on() && !dry::nested() && runs_a_program(&argv) {
        dry::say(&dry::summary());
    }
    journal::finish(code);
    code
}

/// Does this command line run Balm code (and not show help, check syntax or keep a note)?
fn runs_a_program(argv: &[String]) -> bool {
    match argv.first().map(|s| s.as_str()) {
        None | Some("-c") | Some("-") | Some("-i") | Some("--interactive") => true,
        Some("help") | Some("cheatsheet") | Some("tutorial") | Some("feedback") | Some("issues") => false,
        Some(first) => !first.starts_with('-'),
    }
}

fn dispatch(argv: &[String]) -> i32 {
    match argv.first().map(|s| s.as_str()) {
        None => {
            if std::io::stdin().is_terminal() {
                interactive_shell()
            } else {
                run_stdin(vec![])
            }
        }
        Some("-h") | Some("--help") => {
            println!("{}", help::usage());
            0
        }
        Some("-V") | Some("--version") => {
            println!("balm {}", env!("CARGO_PKG_VERSION"));
            0
        }
        // The help words. Their text is plain when piped (for programs and AIs) and styled in a terminal.
        Some(word @ ("help" | "cheatsheet" | "tutorial")) => {
            let topic = argv[1..].join(" ");
            let found = match word {
                "help" => help::find(Some(topic.as_str())),
                "cheatsheet" => help::cheatsheet(Some(topic.as_str())),
                _ => help::tutorial(Some(topic.as_str())),
            };
            match found {
                Ok(doc) => {
                    doc.print();
                    // Whoever reads the cheat sheet is about to write Balm: tell them (on stderr,
                    // so that the text itself stays the same) what is not fixed in this balm.
                    if word == "cheatsheet" {
                        if let Some(note) = crate::issues::note() {
                            eprintln!("\n{}", note);
                        }
                    }
                    0
                }
                Err(not_found) => {
                    journal::problem("help", &not_found);
                    eprintln!("{}", not_found);
                    1
                }
            }
        }
        // A note for whoever improves Balm (src/journal.rs).
        Some("feedback") => journal::feedback(&argv[1..]),
        // Known problems that agent sessions tell each other about (src/issues.rs).
        Some("issues") => crate::issues::main(&argv[1..]),
        Some("-c") => match argv.get(1) {
            Some(code) => run_source("<command>", code, argv[2..].to_vec(), None),
            None => {
                eprintln!("balm: -c needs the code to run, e.g. balm -c 'print(1 + 1)'");
                2
            }
        },
        Some("--check") => check(&argv[1..]),
        Some("-i") | Some("--interactive") => interactive_shell(),
        Some("-") => run_stdin(argv[1..].to_vec()),
        Some(flag) if flag.starts_with('-') => {
            eprintln!("balm: unknown option {}\n\n{}", flag, help::usage());
            2
        }
        Some(path) => match builtins::fs::read_text(path, false) {
            Ok(text) => run_source(path, &text, argv[1..].to_vec(), Some(path.to_string())),
            Err(Ctl::Err(e)) => {
                journal::error(&e);
                eprintln!("balm: {}", e.msg);
                if path == "run" {
                    eprintln!("  to run a script, name its file: balm script.balm");
                }
                2
            }
            Err(_) => 2,
        },
    }
}

fn run_stdin(args: Vec<String>) -> i32 {
    let mut text = String::new();
    if let Err(e) = std::io::stdin().read_to_string(&mut text) {
        eprintln!("balm: cannot read the script from stdin: {}", e);
        return 2;
    }
    run_source("<stdin>", builtins::core::without_bom(&text), args, None)
}

fn check(files: &[String]) -> i32 {
    if files.is_empty() {
        eprintln!("balm: --check needs at least one file");
        return 2;
    }
    let mut code = 0;
    for f in files {
        match builtins::fs::read_text(f, false) {
            Ok(text) => {
                let (id, src) = add_source(f, &text);
                match parser::parse_program(&src, id) {
                    Ok(_) => println!("{}: ok", f),
                    Err(e) => {
                        report(&e);
                        code = 2;
                    }
                }
            }
            Err(Ctl::Err(e)) => {
                eprintln!("balm: {}", e.msg);
                code = 2;
            }
            Err(_) => code = 2,
        }
    }
    code
}

/// Parse and run a program. Returns the process exit code.
pub fn run_source(name: &str, text: &str, args: Vec<String>, script_path: Option<String>) -> i32 {
    journal::source(text);
    let (id, src) = add_source(name, text);
    let stmts = match parser::parse_program(&src, id) {
        Ok(s) => s,
        Err(e) => {
            report(&e);
            return 2;
        }
    };
    let mut it = Interp::new(args);
    it.script_path = script_path;
    let result = it.run(&stmts);
    let finished = it.finish();
    let mut code = match result {
        Ok(_) | Err(Ctl::Return(_)) => 0,
        Err(Ctl::Exit(c)) => c,
        Err(Ctl::Break) | Err(Ctl::Continue) => {
            eprintln!("error: `break` and `continue` can only be used inside a loop");
            1
        }
        Err(Ctl::Err(e)) => {
            report(&e);
            // A failed command passes its exit code through, like `set -e` would.
            match e.extra.iter().find(|(k, _)| k == "code") {
                Some((_, value::Value::Int(c))) if e.kind == "command" && (1..=255).contains(c) => *c as i32,
                // wrong command-line arguments (parse_args) use the conventional usage-error code
                _ if e.kind == "usage" => 2,
                _ => 1,
            }
        }
    };
    match finished {
        Err(Ctl::Err(e)) => {
            report(&e);
            if code == 0 {
                code = 1;
            }
        }
        Err(Ctl::Exit(c)) if code == 0 => code = c,
        _ => {}
    }
    code
}
