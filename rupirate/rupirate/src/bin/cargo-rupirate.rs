//! `cargo-rupirate`: the rupirate dependency manager binary.
//!
//! Cargo runs any `cargo-<name>` binary on PATH as `cargo <name>`,
//! passing `<name>` as the first argument; `rupirate::cli::run`
//! strips it. The binary is deliberately thin: all behavior lives in
//! the library's `cli` modules, where tests can reach it.

use std::io::Write;
use std::process::ExitCode;

fn main() -> ExitCode {
    let cwd = std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("."));
    let mut out = std::io::stdout().lock();
    let mut err = std::io::stderr().lock();
    let code = rupirate::cli::run(std::env::args().skip(1), cwd, &mut out, &mut err);
    let _ = out.flush();
    let _ = err.flush();
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
