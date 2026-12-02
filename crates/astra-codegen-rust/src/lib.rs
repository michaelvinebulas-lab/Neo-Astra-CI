#![allow(dead_code)]
#![allow(clippy::all)]
//! Rust backend for Neo Astra.
//!
//! Emits a self-contained Rust source file (plus a minimal `Cargo.toml`) from
//! the same checked typed-IR boundary the C and Nova backends consume. This is
//! the first 1.4 language surface: a bounded, honest slice that covers the
//! portable managed subset and rejects everything else with stable `NS80xx`
//! diagnostics instead of producing incorrect Rust.
//!
//! Boundaries are recorded in `Docs/Report/LanguageSurfaces-1.4-Rust.md`.

mod emit;
pub mod runtime;

/// Backend identifier used by manifests, the compiler API, and diagnostics.
pub const TARGET: &str = "rust";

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

/// The checked module payload the Rust backend consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RustModule {
    /// Canonical module name (dotted) used in the emitted header comment.
    pub name: String,
    /// Parsed source declaration tree.
    pub ast: astra_core::ast::Module,
    /// Resolved HIR with imports, exports, and symbol tables.
    pub hir: astra_core::hir::Module,
    /// Checked expression types, in source order.
    pub annotations: Vec<astra_core::checker::TypeAnnotation>,
    /// Spans of `@memory:manual` scopes. Rust owns its allocations, so manual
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
        Self::new("NS8001", "The Rust backend does not support this request.")
    }
}

/// Output of a successful Rust backend run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedRust {
    /// Self-contained Rust source (`lib.rs` plus a `main` wrapper).
    pub source: String,
    /// Minimal Cargo manifest that builds the generated source.
    pub manifest: String,
    /// The backend target identifier (`"rust"`).
    pub target: String,
}

/// Emits Rust source for a checked module.
pub fn generate(module: &RustModule) -> Result<GeneratedRust, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'safe-checked' is not supported by the Rust backend first slice; use 'wrapping'",
            ));
        }
        IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'arbitrary' is not supported by the Rust backend first slice; use 'wrapping'",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "@memory(manual) is not supported by the Rust backend; Rust owns its allocations",
        ));
    }
    emit::emit(module)
}
