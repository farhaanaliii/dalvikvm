//! Smali frontend, input only. No writer, no printer.
//!
//! Pipeline: text -> lexer -> parser -> AST -> canonical
//! `crate::ir::Program` via [`lower`], the same IR the dex
//! frontend emits. Minimal slice: class, super, source,
//! implements, field, method, registers/locals, labels, and
//! the mnemonic families in `lower`; anything else fails
//! visibly by name. Annotations, try/catch, param, line, and
//! local directives are not parsed yet.

pub mod lexer;
pub mod lower;
pub mod parser;

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub fn parse_to_ir(source: &str) -> Result<crate::ir::Program, String> {
    let classes = parser::parse_all(source).map_err(|e| format!("smali line {}: {}", e.line, e.message))?;
    lower::lower(&classes)
}

#[cold]
#[cfg_attr(target_os = "linux", unsafe(link_section = "dalvikvm_cold"))]
pub fn parse_to_ir_charged(source: &str, charged: &mut u64, budget: u64) -> Result<crate::ir::Program, String> {
    let classes = parser::parse_all_charged(source, charged, budget).map_err(|e| format!("smali line {}: {}", e.line, e.message))?;
    lower::lower(&classes)
}
