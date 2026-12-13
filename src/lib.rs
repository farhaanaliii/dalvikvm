#![warn(clippy::undocumented_unsafe_blocks)]

pub mod embedded_texts;
pub mod dex;
pub mod opcode;

pub mod vm;
pub mod interp;
pub mod native;

pub mod crypto;
pub mod fast_hash;
pub mod threading;
