//! Shared compiler core for Neo Astra.
//!
//! This crate is the single source of truth for source spans, diagnostics, the
//! AST, HIR, IR, and the lexer, parser, formatter, and resolver. Type checking
//! and lowering land in later milestones.

pub mod ast;
pub mod canonical;
pub mod checker;
pub mod diagnostic;
pub mod edition;
pub mod formatter;
pub mod free_names;
pub mod hir;
pub mod ir;
pub mod lexer;
pub mod literal;
pub mod migrate;
pub mod mode;
pub mod parser;
pub mod resolver;
pub mod span;
pub mod target_capabilities;
pub mod type_surface;
pub mod types;

/// Compiler crate version.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
