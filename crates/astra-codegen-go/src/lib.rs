#![allow(dead_code)]
#![allow(clippy::all)]
//! Go backend for Neo Astra (1.4 language surface).
//!
//! Emits a self-contained Go source file (plus a `go.mod` manifest) from the
//! same checked typed-IR boundary the C and Rust backends consume. This is a
//! deliberately bounded first slice: it covers the portable managed subset and
//! rejects everything else with stable `NS80xx` diagnostics instead of
//! producing incorrect Go.
//!
//! The crate is isolated on purpose: it does not depend on the compiler API,
//! the CLI, or any other backend.

mod emit;

/// Backend identifier used by manifests, the compiler API, and diagnostics.
pub const TARGET: &str = "go";

/// Integer arithmetic policy selected by the manifest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IntegerPolicy {
    /// Fixed-width operations wrap modulo 2^N (the project default). Go's
    /// fixed-width integers wrap naturally, so this is the supported policy.
    #[default]
    Wrapping,
    /// Overflow traps at runtime.
    SafeChecked,
    /// Arbitrary-precision behavior where the target supports it.
    Arbitrary,
}

/// The checked module payload the Go backend consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GoModule {
    /// Canonical module name (dotted) used in the emitted header and manifest.
    pub name: String,
    /// Parsed source declaration tree.
    pub ast: astra_core::ast::Module,
    /// Resolved HIR with imports, exports, and symbol tables.
    pub hir: astra_core::hir::Module,
    /// Checked expression types, in source order.
    pub annotations: Vec<astra_core::checker::TypeAnnotation>,
    /// Spans of `@memory:manual` scopes. Go owns its allocations, so manual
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
        Self::new("NS8001", "The Go backend does not support this request.")
    }
}

/// Output of a successful Go backend run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedGo {
    /// Self-contained Go source (package + embedded runtime helpers).
    pub source: String,
    /// Minimal `go.mod` manifest that builds the generated source.
    pub manifest: String,
    /// The backend target identifier (`"go"`).
    pub target: String,
}

/// Emits Go source for a checked module.
///
/// Returns a [`BackendError`] carrying an `NS80xx` code for anything the first
/// slice cannot represent faithfully.
pub fn generate(module: &GoModule) -> Result<GeneratedGo, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'safe-checked' is not supported by the Go backend first slice; use 'wrapping'",
            ));
        }
        IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'arbitrary' is not supported by the Go backend first slice; use 'wrapping'",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "@memory(manual) is not supported by the Go backend; Go owns its allocations",
        ));
    }
    emit::emit(module)
}
