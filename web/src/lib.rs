//! Balm for the browser.
//!
//! The playground page loads this module in a Web Worker (worker.js), gives it a small in-memory
//! file system, a clock and an output stream through the WASI interface (wasi.js), and calls the
//! functions below. Text goes in as (pointer, length) into memory obtained from `balm_alloc`;
//! everything Balm prints comes out through the WASI stdout and stderr, colors included.
//!
//! Build:  cargo build --release -p balm-web --target wasm32-wasip1

use balm::shell::{self, Shell, Step};
use balm::term;
use std::cell::RefCell;
use std::io::Write;

thread_local! {
    /// The session behind the page's prompt: its variables live until `balm_reset`.
    static SHELL: RefCell<Option<Shell>> = const { RefCell::new(None) };
}

/// The text the page passed in.
///
/// # Safety
/// `ptr` and `len` must describe memory obtained from `balm_alloc` and filled by the caller.
unsafe fn text(ptr: *const u8, len: usize) -> String {
    if len == 0 {
        return String::new();
    }
    String::from_utf8_lossy(std::slice::from_raw_parts(ptr, len)).into_owned()
}

fn flush() {
    let _ = std::io::stdout().flush();
    let _ = std::io::stderr().flush();
}

/// Memory for the page to write a text into.
#[no_mangle]
pub extern "C" fn balm_alloc(len: usize) -> *mut u8 {
    let mut bytes = Vec::<u8>::with_capacity(len.max(1));
    let ptr = bytes.as_mut_ptr();
    std::mem::forget(bytes);
    ptr
}

/// Give memory from `balm_alloc` back.
///
/// # Safety
/// `ptr` must come from `balm_alloc(len)` and must not be used afterwards.
#[no_mangle]
pub unsafe extern "C" fn balm_free(ptr: *mut u8, len: usize) {
    drop(Vec::from_raw_parts(ptr, 0, len.max(1)));
}

/// Run a program in a fresh interpreter, as `balm main.balm arguments...` does. `args` holds one
/// argument per line. Returns the exit code.
///
/// # Safety
/// Both texts must come from `balm_alloc`.
#[no_mangle]
pub unsafe extern "C" fn balm_run(code: *const u8, code_len: usize, args: *const u8, args_len: usize) -> i32 {
    balm::help::set_interactive(true); // on the page, `help split` is typed without `balm` in front
    let args: Vec<String> = text(args, args_len).lines().map(str::to_string).collect();
    let exit_code = balm::cli::run_source("main.balm", &text(code, code_len), args, None);
    flush();
    exit_code
}

/// Check a program's syntax without running it. Returns 0 if it is fine; otherwise 1, with the
/// error message on stderr.
///
/// # Safety
/// The text must come from `balm_alloc`.
#[no_mangle]
pub unsafe extern "C" fn balm_check(code: *const u8, code_len: usize) -> i32 {
    let (id, source) = balm::error::add_source("main.balm", &text(code, code_len));
    let result = match balm::parser::parse_program(&source, id) {
        Ok(_) => 0,
        Err(e) => {
            eprint!("{}", e.render(shell::color()));
            1
        }
    };
    flush();
    result
}

/// An entry typed at the page's prompt. `flags`: 1 = this entry was entered before and came back
/// unfinished, 2 = its newest line is blank. `columns` is the width to wrap help texts to (0 =
/// do not wrap). Returns 0 = dealt with, 1 = unfinished (read another line and enter all of it
/// again), 2 = the session ended (`exit`; the next entry starts a new one), 3 = dealt with, and
/// what it printed is a text to read from its beginning (`help`, `tutorial`, `cheatsheet`).
///
/// # Safety
/// The text must come from `balm_alloc`.
#[no_mangle]
pub unsafe extern "C" fn balm_enter(entry: *const u8, entry_len: usize, flags: u32, columns: usize) -> i32 {
    let entry = text(entry, entry_len);
    let result = SHELL.with(|cell| {
        let mut slot = cell.borrow_mut();
        let session = slot.get_or_insert_with(Shell::new);
        match session.enter(&entry, flags & 1 != 0, flags & 2 != 0) {
            Step::Done => 0,
            Step::More => 1,
            Step::Show(doc) => {
                let width = (columns >= 20).then_some(columns.min(100));
                let page = doc.render(shell::color(), width);
                print!("{}", page);
                if !page.ends_with('\n') {
                    println!();
                }
                3
            }
            Step::Exit(_) => {
                session.finish();
                *slot = None;
                2
            }
        }
    });
    flush();
    result
}

/// Forget the session's variables and functions.
#[no_mangle]
pub extern "C" fn balm_reset() {
    SHELL.with(|cell| {
        if let Some(mut session) = cell.borrow_mut().take() {
            session.finish();
        }
    });
    flush();
}

/// Print the greeting shown above the first prompt.
#[no_mangle]
pub extern "C" fn balm_banner() {
    println!("{}", Shell::banner());
    flush();
}

/// Print a text with syntax colors, for the page's editor (`kind` 0: a program) and for the line
/// being typed at its prompt (`kind` 1: shell words such as `help` stand out).
///
/// # Safety
/// The text must come from `balm_alloc`.
#[no_mangle]
pub unsafe extern "C" fn balm_highlight(code: *const u8, code_len: usize, kind: u32) {
    let code = text(code, code_len);
    let colored = if kind == 1 { shell::highlight_input(&code) } else { term::highlight(&code) };
    print!("{}", colored);
    flush();
}
