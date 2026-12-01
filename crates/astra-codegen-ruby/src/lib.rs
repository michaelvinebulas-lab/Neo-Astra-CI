#![allow(dead_code)]
#![allow(clippy::all)]
//! Ruby backend for Neo Astra.
//!
//! Emits a self-contained Ruby source file (plus a tiny gem-style manifest)
//! from the same checked AST/HIR boundary the other language surfaces consume.
//! This is a bounded, honest slice: it covers the portable managed subset and
//! rejects everything else with stable `NS80xx` diagnostics instead of
//! producing Ruby that would silently change program meaning.
//!
//! The backend is isolated: it does not change the workspace manifests, the
//! compiler API, or any other crate.

mod emit;
pub mod runtime;

/// Backend identifier used by manifests and diagnostics.
pub const TARGET: &str = "ruby";

/// Integer arithmetic policy selected by the manifest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IntegerPolicy {
    /// Fixed-width operations wrap modulo 2^N (the project default).
    #[default]
    Wrapping,
    /// Overflow traps at runtime.
    SafeChecked,
    /// Arbitrary-precision behavior where the target supports it.
    Arbitrary,
}

/// The checked module payload the Ruby backend consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RubyModule {
    /// Canonical module name (dotted) used in the emitted header comment.
    pub name: String,
    /// Parsed source declaration tree.
    pub ast: astra_core::ast::Module,
    /// Resolved HIR with imports, exports, and symbol tables.
    pub hir: astra_core::hir::Module,
    /// Checked expression types, in source order.
    pub annotations: Vec<astra_core::checker::TypeAnnotation>,
    /// Spans of `@memory:manual` scopes. Ruby owns its allocations, so manual
    /// memory scopes are rejected rather than silently changed.
    pub manual_memory_scopes: Vec<astra_core::span::Span>,
    /// Selected integer arithmetic policy.
    pub integer_policy: IntegerPolicy,
}

/// A backend failure with a stable diagnostic code.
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
        Self::new("NS8001", "The Ruby backend does not support this request.")
    }
}

/// Output of a successful Ruby backend run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedRuby {
    /// Self-contained Ruby source (prelude plus emitted module body).
    pub source: String,
    /// Minimal gem-style manifest describing the generated program.
    pub manifest: String,
    /// The backend target identifier (`"ruby"`).
    pub target: String,
}

/// Emits Ruby source for a checked module.
pub fn generate(module: &RubyModule) -> Result<GeneratedRuby, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'safe-checked' is not supported by the Ruby backend first slice; use 'wrapping'",
            ));
        }
        IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'arbitrary' is not supported by the Ruby backend first slice; use 'wrapping'",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "@memory(manual) is not supported by the Ruby backend; Ruby owns its allocations",
        ));
    }
    emit::emit(module)
}
