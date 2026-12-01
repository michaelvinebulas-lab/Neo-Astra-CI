#![allow(dead_code)]
#![allow(clippy::all)]
//! Java 21 backend for Neo Astra.
//!
//! Emits a single self-contained Java source file from the same checked typed
//! IR boundary the C and Rust backends consume. The generated file contains a
//! public final class with a dependency-free embedded runtime, so it compiles
//! with plain `javac` (Java 21 or newer).
//!
//! This crate is intentionally isolated: it is not a member of the root
//! workspace and does not change any shared manifest, source, or lockfile.

mod emit;
pub mod runtime;

use astra_core::ast;
use astra_core::checker;
use astra_core::hir;
use astra_core::span::Span;

/// Backend identifier used by manifests and diagnostics.
pub const TARGET: &str = "java";

/// Integer arithmetic policy selected by the manifest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IntegerPolicy {
    /// Fixed-width operations wrap modulo 2^N (the project default). Java's
    /// primitive arithmetic overflow wraps, so this is the supported policy.
    #[default]
    Wrapping,
    /// Overflow traps at runtime.
    SafeChecked,
    /// Arbitrary-precision behavior where the target supports it.
    Arbitrary,
}

/// The checked module payload the Java backend consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JavaModule {
    /// Canonical module name (dotted) used in the emitted header comment.
    pub name: String,
    /// Parsed source declaration tree.
    pub ast: ast::Module,
    /// Resolved HIR with imports, exports, and symbol tables.
    pub hir: hir::Module,
    /// Checked expression types, in source order.
    pub annotations: Vec<checker::TypeAnnotation>,
    /// Spans of `@memory:manual` scopes. Java owns its allocations, so these
    /// are rejected instead of silently changing memory semantics.
    pub manual_memory_scopes: Vec<Span>,
    /// Selected integer arithmetic policy.
    pub integer_policy: IntegerPolicy,
}

/// A backend failure with a stable `NS80xx` diagnostic code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BackendError {
    /// Stable `NS80xx` diagnostic code.
    pub code: String,
    /// Human-readable explanation.
    pub message: String,
}

impl BackendError {
    /// Creates a backend error.
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    /// Creates an unsupported-request error.
    #[must_use]
    pub fn unsupported() -> Self {
        Self::new("NS8001", "The Java backend does not support this request.")
    }
}

/// Output of a successful Java backend run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedJava {
    /// Self-contained Java 21 source for `<module-stem>.java`.
    pub source: String,
    /// Minimal build manifest describing the emitted artifact.
    pub manifest: String,
    /// The backend target identifier (`"java"`).
    pub target: String,
}

/// Emits Java 21 source for a checked module.
///
/// Unsupported requests fail with a stable `NS80xx` diagnostic before any
/// source is produced, instead of silently emitting incorrect Java.
pub fn generate(module: &JavaModule) -> Result<GeneratedJava, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'safe-checked' is not supported by the Java backend first slice; use 'wrapping'",
            ));
        }
        IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'arbitrary' is not supported by the Java backend first slice; use 'wrapping'",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "@memory(manual) is not supported by the Java backend; Java owns its allocations",
        ));
    }
    emit::emit(module)
}
