//! dalvikvm library surface.
//!
//! Workspace crates `dalvikvm-ir`, `dalvikvm-dex`, and
//! `dalvikvm-smali` hold the IR, parsed dex model with its
//! frontend, and smali frontend; this crate is the runtime and
//! re-exports them, so the paths below are unchanged. The
//! command line binary is the separate `dalvikvm-cli` package.
//! All five crates version in lockstep and none is published
//! to crates.io. The supported embedding API is the narrow
//! facade re-exported at the crate root (`Vm::builder`,
//! `Vm::run_main`, `Vm::call_static` through the narrow
//! `Value` type, sandbox limits on the
//! builder), plus `dex` and `ir`:
//! parse a dex, build a `Vm`, execute methods, or construct an
//! `ir::Program` directly from its public structs (`ClassDef`,
//! `MethodDef`, `Insn`, `Op`, `Access`) and hand it to
//! `dex::DexFile::from_program`, which validates the whole program
//! centrally and rejects invalid definitions by name. Every other
//! module is an implementation detail whose types carry invariants
//! safe code must not forge (baked cache cells, register slices,
//! native dispatch);
//! they are `doc(hidden)` or crate-private and may change or break
//! without notice. Do not construct their types directly.
//!
//! Vm lifecycle: guest threads hold the `Vm` address, so keep the
//! `Vm` at a stable address (Box it) once guest threads have
//! started and do not move it while they live. Ending the lifecycle
//! is safe by default: `Vm::shutdown` stops executor pools, wakes
//! blocked guest threads, aborts busy ones at the next interpreter
//! checkpoint, and joins every guest thread, daemon included;
//! dropping the `Vm` runs shutdown. Shutdown is terminal. After a
//! guest thread panics, do not reuse the `Vm`.
//! - One parsed dex may be shared across `Vm` instances and
//!   inspected without one: `dex::DexFile` is the parsed model
//!   only, and runtime state holding Vm-local ids or slots lives
//!   in each `Vm`'s own `dex::DexRuntime`, never in the dex.
//!
//! Forged method references to tabled native methods (file and
//! stream I/O, thread and process control, reflection, zip and
//! datagram sockets, Object wait/notify) are rejected at resolve
//! time when the signature is not a real overload, and
//! `vm::validate_native_dispatch` checks the real static-ness for
//! guest-originated calls. Internal Vm state that carries
//! invariants (collection state, heap counters, profiler, class
//! initialization set, exception traces, frame registers) is
//! crate-private; embedders read it through accessors.
//!
//! The public execution boundary returns `vm::ExecuteError`:
//! `Guest` for a Java-visible failure (a thrown guest exception or
//! an unimplemented native, named in the `vm::VmError`) and `Trap`
//! for a host trap. The three traps are distinct types:
//! `vm::SandboxTrap` (policy), `vm::ExecutionBudgetExceeded`
//! (budget), and `vm::VmShutdown` (host ended the lifecycle),
//! carried as `vm::VmTrap` variants. Neither channel reaches the
//! embedder as a panic, and guest exceptions never travel the trap
//! channel.
//!
//! Untrusted dex can loop forever. `Vm::set_execution_budget` caps
//! guest execution at roughly a step limit (checked every 1024
//! backward branches or invokes); exceeding it returns
//! `ExecuteError::Trap(VmTrap::Budget(..))` from `execute_method`.
//! Call `Vm::reset_after_budget_abort` on the same thread before
//! reusing or dropping the `Vm`. The default
//! is unlimited. A native operation interrupted mid-update by the
//! abort may leave the object it was mutating inconsistent, so
//! dropping the `Vm` after an abort is the safest option.
//!
//! For untrusted dex that must not reach the host, install a
//! `vm::SandboxPolicy` with `Vm::set_sandbox`: file, network,
//! process, environment, and unclassified natives trap unless
//! scoped-allowed or allowlisted by exact identity,
//! and fuel, deadline, heap, stack, output, and host quotas bound
//! resource use. A trap returns as
//! `ExecuteError::Trap(VmTrap::Sandbox(..))`; guest try/catch
//! cannot catch it. This is in-process policy, not OS
//! isolation. The process sandbox (`sandbox_process`, CLI `--sandbox-isolate`)
//! runs the guest in a disposable worker process under a broker
//! with OS limits, a scrubbed environment, an empty working
//! directory, and the in-process policy still enforced inside
//! the worker. On
//! Linux the worker adds Landlock path/TCP rules, a seccomp
//! syscall allowlist, and best-effort namespaces, each named
//! in the `--sandbox-stats` isolation line; macOS is
//! Unix-basic, and Windows gets a Job Object worker (one
//! process, CPU and memory limits, kill on broker death)
//! with file and network deny in-process only and
//! per-file-size and open-file OS limits unavailable-windows.
//! The sandbox is beta, not guaranteed secure, and has had
//! no security audit; do not rely on it alone for hostile code.

#![warn(clippy::undocumented_unsafe_blocks)]

pub use dalvikvm_dex as dex;
#[doc(hidden)]
pub mod opcode {
    pub use dalvikvm_dex::describe_insn;
    pub use dalvikvm_ir::opcode::*;
}

mod facade;
pub use facade::{CallStaticError, Value, ValueError, VmBuilder};
pub use vm::{ExecuteError, ExecutionBudgetExceeded, SandboxPolicy, SandboxStats, SandboxTrap, SandboxTrapKind, Vm, VmError, VmShutdown, VmTrap};
#[doc(hidden)]
pub mod sandbox_process;
#[doc(hidden)]
pub mod vm;
#[doc(hidden)]
pub mod interp;
#[doc(hidden)]
pub mod native;

pub(crate) mod crypto;
pub mod ir {
    pub use dalvikvm_dex::frontend as dex;
    pub use dalvikvm_ir::*;
}
#[cfg(feature = "smali")]
pub(crate) use dalvikvm_smali as smali;

/// Parse one smali class into the runtime tables, through the
/// canonical IR. Minimal frontend slice; unsupported directives
/// and mnemonics fail visibly by name.
#[cfg(feature = "smali")]
pub fn parse_smali(source: &str) -> Result<dex::DexFile, String> {
    dex::DexFile::from_program(&smali::parse_to_ir(source)?)
}

/// Embed smali source and parse it through [`parse_smali`], so the
/// macro adds no second parser or validation path. Errors keep the
/// central `smali line N:` shape.
///
/// ```
/// let dex = dalvikvm::smali!(".class public LHello;\n.super Ljava/lang/Object;\n").unwrap();
/// assert!(dex.find_class("LHello;").is_some());
/// ```
#[cfg(feature = "smali")]
#[macro_export]
macro_rules! smali { ($source:literal) => { $crate::parse_smali($source) }; }

/// Amplification budget for smali classes, same shape as dex:
/// 32x loaded bytes plus 16 MiB.
#[cfg(feature = "smali")]
pub fn smali_amplification_budget(loaded_bytes: u64) -> u64 { smali::parser::amplification_budget(loaded_bytes) }

/// Like [`parse_smali`], but class charges accumulate in
/// `charged` across every unit the caller loads, so splitting
/// classes across files cannot dodge the budget.
#[cfg(feature = "smali")]
pub fn parse_smali_charged(source: &str, charged: &mut u64, budget: u64) -> Result<dex::DexFile, String> {
    dex::DexFile::from_program(&smali::parse_to_ir_charged(source, charged, budget)?)
}
#[doc(hidden)]
pub use dalvikvm_ir::hash;
#[doc(hidden)]
pub mod threading;
