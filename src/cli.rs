//! The `balm` command: its arguments, running and checking scripts, exit codes.

use crate::error::{add_source, BalmError, Ctl};
use crate::interp::Interp;
use crate::{builtins, help, parser, value};
use std::io::{IsTerminal, Read, Write};

/// The evaluator is recursive, so it runs on a thread with a generous stack.
const STACK_SIZE: usize = 512 * 1024 * 1024;

/// The interactive shell needs a terminal to read lines from; a browser has none (the
/// playground page does the reading there, see web/).
#[cfg(not(target_family = "wasm"))]
fn interactive_shell() -> i32 {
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
}

fn real_main() -> i32 {
    enable_ansi();
    builtins::sys::init_clock();
    let argv: Vec<String> = std::env::args().skip(1).collect();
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
                    0
                }
                Err(not_found) => {
                    eprintln!("{}", not_found);
                    1
                }
            }
        }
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
                eprintln!("balm: {}", e.msg);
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
    run_source("<stdin>", &text, args, None)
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
