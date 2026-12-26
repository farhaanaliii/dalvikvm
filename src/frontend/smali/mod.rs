//! Smali frontend, input only. No writer, no printer.
//!
//! Pipeline: text -> lexer -> parser -> AST here -> canonical
//! `crate::ir::Program` (Sentry spec 739a1db, feat/ir-core).
//! This branch is cut from dev 532ec84 where `crate::ir` does not
//! exist yet and scope forbids touching `src/lib.rs`, so the AST
//! is the stop point and nothing here is wired into the build.
//! Wiring is one line in lib.rs plus an AST-to-IR lowering pass
//! once feat/ir-core lands on dev; inventing a parallel IR here
//! would be exactly the repetition the design forbids.
//!
//! Exact gaps in the spec that block lowering, do not guess:
//! - `Insn::aux` numbering is named as predecode numbering but
//!   no table maps smali mnemonic + variant to aux value, nor
//!   which register/literal rides in aux per Op family.
//! - Wide literals (const-wide, 64-bit) have no operand shape;
//!   `src: u32` cannot carry them, no payload kind defined.
//! - Access flag values and direct-vs-virtual method split rule
//!   are not stated in the IR spec.
//! - `Code::ins`/`outs` derivation from .registers/.locals and
//!   invoke register lists is not stated.
//! - Try/catch, annotation, .param, .line, .local lowering to
//!   side tables is shaped but directive grammar is unpinned.
//! Minimal slice parsed today: .class, .super, .source,
//! .implements, .field, .method/.end method, .registers,
//! .locals, labels, and instructions kept as mnemonic plus
//! raw operands with spans. Operand decoding waits for aux table.

pub mod lexer;
pub mod parser;
