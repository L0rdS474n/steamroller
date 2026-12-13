//! # cargo-steamroller
//!
//! The skeleton of the `cargo steamroller` build tool. It is not implemented
//! yet: however it is invoked, it prints one honest refusal and exits non-zero.
//! Like the rest of steamroller, it is a joke and it is not for production.
#![forbid(unsafe_code)]

use std::io::Write;
use std::process::ExitCode;

/// The fixed refusal printed to stderr on every invocation. It depends on
/// nothing -- not the arguments, the environment, the working directory, the
/// executable path or the clock -- so every run prints these exact bytes. It is
/// plain ASCII (no colour, no carriage return, no bell) and it never claims a
/// success that did not happen.
const REFUSAL: &str = "\
cargo steamroller: you have reached the workspace skeleton.

The build tool is not implemented yet, so it did not steamroll anything. It did
not touch, modify or change a single one of your files -- there is nothing here
that could, only this note owning up to it.

steamroller is a joke, and it is not for production. When it grows up it will
flatten the errors the Rust runtime actually lets it catch and brag about none
it cannot. For now, see the README.";

/// Exit status 69 is `EX_UNAVAILABLE` from sysexits.h ("service unavailable"),
/// which fits a tool that is not built yet. It is deliberately not 0 (that would
/// report a silent success), not 101 (that is what a Rust panic produces), and
/// not a signal.
const EXIT_UNAVAILABLE: u8 = 69;

fn main() -> ExitCode {
    // Read argv the safe way. args_os() yields OsString values and never panics
    // on an argument that is not valid UTF-8; std::env::args() would panic the
    // moment it reached one. A skeleton must survive any input, so we look at
    // every argument and, just as deliberately, act on none of them.
    std::env::args_os().for_each(drop);

    // Write the refusal to a locked stderr handle. We must NOT use eprintln!: it
    // panics (exit 101, indistinguishable from a real bug) when stderr cannot be
    // written, for instance against /dev/full. writeln! hands back an io::Result
    // instead; if the write fails there is nothing useful left to say, so we
    // drop the error on purpose and still exit deliberately below.
    let mut stderr = std::io::stderr().lock();
    let _ = writeln!(stderr, "{REFUSAL}");

    ExitCode::from(EXIT_UNAVAILABLE)
}
