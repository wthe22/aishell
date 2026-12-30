//! Balm: a scripting shell with real data, strict errors, and commands without quoting pain.
//!
//! This is the interpreter as a library. Two programs are built on it: the `balm` command
//! (src/main.rs, which only calls `cli::main`) and the browser playground (web/).

pub mod ast;
pub mod builtins;
pub mod cli;
pub mod dry;
pub mod error;
pub mod exec;
pub mod fmt;
pub mod glob;
pub mod help;
pub mod interp;
pub mod issues;
pub mod journal;
pub mod json;
pub mod lexer;
pub mod parser;
#[cfg(not(target_family = "wasm"))]
pub mod repl;
pub mod shell;
pub mod term;
pub mod toml;
pub mod value;
pub mod vfs;
pub mod xlsx;
pub mod zip;
