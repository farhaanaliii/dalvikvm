//! One integration-test binary for the CLI package. Every former
//! tests/*.rs suite is a module here, unchanged in body.

mod behavior;
mod cli_test;
mod ir_fixtures;
#[cfg(any(unix, windows))]
mod sandbox_isolate;
mod smali_ir_fuzz;
