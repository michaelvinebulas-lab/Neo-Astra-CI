#![allow(dead_code)]
#![allow(clippy::all)]
//! Lua backend for Neo Astra.
//!
//! This crate is an isolated language surface: it turns the same checked
//! typed-IR boundary used by the Rust and C backends into a single, self
//! contained Lua source file plus a small manifest. The emitted file embeds a
//! dependency-free runtime prelude (`Astra`) so it can run on a stock Lua 5.3+
//! interpreter with no packages installed.
//!
//! The slice is deliberately bounded. Requests that cannot be represented
//! faithfully in Lua are rejected with stable `NS80xx` diagnostics rather than
//! lowered into incorrect code.

mod emit;
mod runtime;

/// Backend identifier used by manifests, the compiler API, and diagnostics.
pub const TARGET: &str = "lua";

/// Integer arithmetic policy selected by the manifest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum IntegerPolicy {
    /// Fixed-width operations wrap modulo 2^N (the project default). Lua 5.3+
    /// integer arithmetic provides this behavior for integer operands.
    #[default]
    Wrapping,
    /// Overflow traps at runtime.
    SafeChecked,
    /// Arbitrary-precision behavior where the target supports it.
    Arbitrary,
}

/// The checked module payload the Lua backend consumes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LuaModule {
    /// Canonical module name (dotted) used in the emitted header comment.
    pub name: String,
    /// Parsed source declaration tree.
    pub ast: astra_core::ast::Module,
    /// Resolved HIR with imports, exports, and symbol tables.
    pub hir: astra_core::hir::Module,
    /// Checked expression types, in source order.
    pub annotations: Vec<astra_core::checker::TypeAnnotation>,
    /// Spans of `@memory:manual` scopes. Lua owns its tables, so manual memory
    /// scopes are rejected rather than silently changed.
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
        Self::new("NS8001", "The Lua backend does not support this request.")
    }
}

/// Output of a successful Lua backend run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedLua {
    /// Self-contained Lua source with the embedded runtime prelude.
    pub source: String,
    /// Small manifest describing the generated module and target.
    pub manifest: String,
    /// The backend target identifier (`"lua"`).
    pub target: String,
}

/// Emits Lua source for a checked module.
pub fn generate(module: &LuaModule) -> Result<GeneratedLua, BackendError> {
    match module.integer_policy {
        IntegerPolicy::Wrapping => {}
        IntegerPolicy::SafeChecked => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'safe-checked' is not supported by the Lua backend first slice; use 'wrapping'",
            ));
        }
        IntegerPolicy::Arbitrary => {
            return Err(BackendError::new(
                "NS8001",
                "integer policy 'arbitrary' is not supported by the Lua backend first slice; use 'wrapping'",
            ));
        }
    }
    if !module.manual_memory_scopes.is_empty() {
        return Err(BackendError::new(
            "NS8001",
            "@memory(manual) is not supported by the Lua backend; Lua owns its tables",
        ));
    }
    emit::emit(module)
}
