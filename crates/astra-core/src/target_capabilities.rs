//! Portable target/mode compatibility matrix.
//!
//! SUITE-01 requires every mode/target pair to be either supported or rejected
//! with a stable diagnostic. This module is the single source of truth shared
//! by the compiler API, CLI, LSP, doctor, and conformance drivers. The table
//! includes the 1.4 target names so the gate keeps working when that branch is
//! merged back into master.

use crate::mode::Mode;

/// Declared mode support for one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TargetCapabilities {
    /// Canonical target name used in manifests and protocol requests.
    pub target: &'static str,
    /// Modes this target genuinely supports.
    pub modes: &'static [Mode],
    /// Capability families this target can host. These are declared support
    /// claims; enforcement is mode-level today and will be checked per tag in
    /// SUITE-02.
    pub capabilities: &'static [&'static str],
}

const CORE_APP_SYSTEM: &[Mode] = &[Mode::Core, Mode::App, Mode::System];
const CORE_APP_WEB: &[Mode] = &[Mode::Core, Mode::App, Mode::Web];
const CORE_APP: &[Mode] = &[Mode::Core, Mode::App];
const ALL: &[Mode] = &[Mode::Core, Mode::App, Mode::Web, Mode::System];

/// Every target known to the compatibility matrix.
pub const TARGETS: &[TargetCapabilities] = &[
    TargetCapabilities {
        target: "native",
        modes: ALL,
        capabilities: &[
            "core",
            "app",
            "web",
            "system",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
            "fs",
            "net",
            "process",
            "ffi",
            "thread",
            "ptr",
            "memory",
            "os",
        ],
    },
    TargetCapabilities {
        target: "c",
        modes: ALL,
        capabilities: &[
            "core",
            "app",
            "web",
            "system",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
            "fs",
            "net",
            "process",
            "ffi",
            "thread",
            "ptr",
            "memory",
            "os",
        ],
    },
    // JS/TS emit host calls (Node built-ins or package bridges), so system
    // mode is supported; the browser playground enforces its own sandbox.
    TargetCapabilities {
        target: "js",
        modes: ALL,
        capabilities: &[
            "core",
            "app",
            "web",
            "system",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
            "fs",
            "net",
            "process",
            "ffi",
            "thread",
            "ptr",
            "memory",
            "os",
        ],
    },
    TargetCapabilities {
        target: "ts",
        modes: ALL,
        capabilities: &[
            "core",
            "app",
            "web",
            "system",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
            "fs",
            "net",
            "process",
            "ffi",
            "thread",
            "ptr",
            "memory",
            "os",
        ],
    },
    TargetCapabilities {
        target: "rust",
        modes: CORE_APP_SYSTEM,
        capabilities: &[
            "core", "app", "system", "console", "args", "time", "env", "fs", "net", "process",
            "ffi", "thread", "ptr", "memory", "os",
        ],
    },
    TargetCapabilities {
        target: "go",
        modes: CORE_APP_SYSTEM,
        capabilities: &[
            "core", "app", "system", "console", "args", "time", "env", "fs", "net", "process",
            "ffi", "thread", "ptr", "memory", "os",
        ],
    },
    TargetCapabilities {
        target: "lua",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "ruby",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "java",
        modes: CORE_APP_SYSTEM,
        capabilities: &[
            "core", "app", "system", "console", "args", "time", "env", "fs", "net", "process",
            "ffi", "thread", "ptr", "memory", "os",
        ],
    },
    TargetCapabilities {
        target: "wasm",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "wasm-web",
        modes: CORE_APP_WEB,
        capabilities: &[
            "core",
            "app",
            "web",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
        ],
    },
    TargetCapabilities {
        target: "wasm-wasi",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "mc",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "mc-x86_64",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "mc-aarch64",
        modes: CORE_APP,
        capabilities: &["core", "app", "console", "args", "time", "env"],
    },
    TargetCapabilities {
        target: "nova",
        modes: ALL,
        capabilities: &[
            "core",
            "app",
            "web",
            "system",
            "console",
            "args",
            "time",
            "env",
            "dom",
            "fetch",
            "worker",
            "storage",
            "websocket",
            "fs",
            "net",
            "process",
            "ffi",
            "thread",
            "ptr",
            "memory",
            "os",
        ],
    },
];

/// Returns the declared capabilities for a target, if the target is known.
#[must_use]
pub fn target_capabilities(target: &str) -> Option<&'static TargetCapabilities> {
    TARGETS.iter().find(|entry| entry.target == target)
}

/// True when `mode` is genuinely supported by `target`.
#[must_use]
pub fn target_supports_mode(target: &str, mode: Mode) -> bool {
    canonical_target(target)
        .and_then(target_capabilities)
        .is_some_and(|entry| entry.modes.contains(&mode))
}

/// Canonicalizes a target name for matrix lookup. Case variants and surrounding
/// ASCII whitespace are accepted; path-like, fullwidth, NUL, and otherwise
/// malformed target strings are rejected.
#[must_use]
pub fn canonical_target(target: &str) -> Option<&'static str> {
    let trimmed = target.trim();
    if trimmed.is_empty() || trimmed.contains(char::is_whitespace) || trimmed.contains('\0') {
        return None;
    }
    TARGETS
        .iter()
        .find(|entry| entry.target.eq_ignore_ascii_case(trimmed))
        .map(|entry| entry.target)
}

/// Every known target name, for capability discovery.
pub fn target_names() -> impl Iterator<Item = &'static str> {
    TARGETS.iter().map(|entry| entry.target)
}

#[cfg(test)]
mod tests {
    use super::{target_capabilities, target_supports_mode};
    use crate::mode::Mode;

    #[test]
    fn every_declared_target_has_at_least_one_mode() {
        assert!(super::TARGETS.iter().all(|entry| !entry.modes.is_empty()));
    }

    #[test]
    fn system_is_rejected_on_web_and_managed_targets() {
        for target in ["wasm-web", "lua", "ruby", "mc"] {
            assert!(
                !target_supports_mode(target, Mode::System),
                "{target} must not claim system mode"
            );
        }
    }

    #[test]
    fn web_is_rejected_on_wasi_and_machine_code() {
        for target in ["wasm-wasi", "mc", "mc-x86_64", "mc-aarch64", "rust", "go"] {
            assert!(
                !target_supports_mode(target, Mode::Web),
                "{target} must not claim web mode"
            );
        }
    }

    #[test]
    fn native_and_c_support_all_modes() {
        for target in ["native", "c"] {
            for mode in [Mode::Core, Mode::App, Mode::Web, Mode::System] {
                assert!(
                    target_supports_mode(target, mode),
                    "{target}/{}",
                    mode.as_str()
                );
            }
        }
    }

    #[test]
    fn unknown_targets_have_no_capabilities() {
        assert!(target_capabilities("totally-made-up").is_none());
    }
}
