//! dalvikvm library surface.
//!
//! The supported embedding API is `dex`, `vm`, and `interp`: parse a
//! dex, build a `Vm`, execute methods. Every other module is an
//! implementation detail whose types carry invariants safe code must
//! not forge (baked cache cells, register slices, native dispatch);
//! they are `doc(hidden)` or crate-private and may change or break
//! without notice. Do not construct their types directly.
//!
//! Two lifetime rules embedders must keep:
//! - Guest threads hold a raw pointer to their `Vm`. Join them with
//!   `threading::join_all_threads` before dropping the `Vm`; dropping
//!   it while a guest thread runs is a use-after-free. After a guest
//!   thread panics, do not reuse the `Vm`.
//! - One parsed dex may be shared across `Vm` instances: per-dex
//!   caches that hold Vm-local ids or slots are owner-keyed and
//!   re-resolve when a different `Vm` reads them.

#![warn(clippy::undocumented_unsafe_blocks)]

pub(crate) mod embedded_texts;
pub mod dex;
#[doc(hidden)]
pub mod opcode;

pub mod vm;
pub mod interp;
#[doc(hidden)]
pub mod native;

#[allow(dead_code)]
pub(crate) mod crypto;
#[doc(hidden)]
pub mod fast_hash;
#[doc(hidden)]
pub mod threading;
