//! Toolchain resolution for the 1.4 Rust backend.
//!
//! The C toolchain ladder in [`crate::doctor`] pins a C compiler download.
//! Rust is resolved locally instead: an explicit `ASTRA_RUSTC` override, an
//! optional pinned `rustup` toolchain, then `rustc` on PATH. There is no
//! automatic download rung, so the offline path is the normal path.

use serde::Serialize;

use crate::doctor::Probe;

#[derive(Debug, Clone, Serialize)]
pub struct Attempt {
    pub rung: String,
    pub detail: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Winner {
    pub rung: String,
    pub path: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct RustDoctorResult {
    pub attempts: Vec<Attempt>,
    pub winner: Option<Winner>,
    pub error: Option<String>,
}

/// Resolves a usable `rustc` binary without downloading anything.
pub fn doctor_rust<P: Probe>(
    probe: &P,
    override_path: Option<&str>,
    pinned_toolchain: Option<&str>,
) -> RustDoctorResult {
    let mut attempts = Vec::new();

    let mut candidates: Vec<(&str, String)> = Vec::new();
    if let Some(path) = override_path {
        candidates.push(("env:ASTRA_RUSTC", path.to_owned()));
    }
    if let Some(pinned) = pinned_toolchain
        && !pinned.is_empty()
    {
        candidates.push(("pin:rustup", format!("rustc +{pinned}")));
    }
    candidates.push(("path:rustc", "rustc".to_owned()));

    for (rung, command) in candidates {
        let parts: Vec<&str> = command.split_whitespace().collect();
        let binary = parts.first().copied().unwrap_or("rustc");
        let args: Vec<&str> = parts.iter().skip(1).copied().collect();
        let mut version_args = args.clone();
        version_args.push("--version");
        let output = probe.run(binary, &version_args, None);
        if output.ok() && output.stdout.starts_with("rustc ") {
            let version = output
                .stdout
                .lines()
                .next()
                .unwrap_or_default()
                .trim()
                .to_owned();
            attempts.push(Attempt {
                rung: rung.to_owned(),
                detail: format!("{command} -> {version}"),
            });
            return RustDoctorResult {
                attempts,
                winner: Some(Winner {
                    rung: rung.to_owned(),
                    path: command,
                    version,
                }),
                error: None,
            };
        }
        let detail = if output.stdout.is_empty() && output.stderr.is_empty() {
            format!("{command} not available")
        } else {
            let reason = if output.stdout.is_empty() {
                output.stderr
            } else {
                output.stdout
            };
            format!(
                "{command} rejected: {}",
                reason.lines().next().unwrap_or_default()
            )
        };
        attempts.push(Attempt {
            rung: rung.to_owned(),
            detail,
        });
    }

    RustDoctorResult {
        attempts,
        winner: None,
        error: Some("NS8006: no usable rustc found; set ASTRA_RUSTC or install rustc".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::{Probe, doctor_rust};
    use crate::doctor::ProbeOutput;

    struct TestProbe;

    impl Probe for TestProbe {
        fn exists(&self, path: &str) -> bool {
            path == "custom-rustc" || path == "rustc"
        }

        fn run(&self, bin: &str, _args: &[&str], _input: Option<&str>) -> ProbeOutput {
            if bin == "custom-rustc" {
                ProbeOutput {
                    status: Some(0),
                    stdout: "rustc 1.90.0 (test)\n".to_owned(),
                    stderr: String::new(),
                }
            } else if bin == "rustc" {
                ProbeOutput {
                    status: Some(0),
                    stdout: "rustc 1.100.0 (default)\n".to_owned(),
                    stderr: String::new(),
                }
            } else {
                ProbeOutput {
                    status: Some(1),
                    stdout: String::new(),
                    stderr: format!("{bin}: not found"),
                }
            }
        }

        fn read_file(&self, _path: &str) -> Option<String> {
            None
        }
    }

    #[test]
    fn override_wins_over_path() {
        let result = doctor_rust(&TestProbe, Some("custom-rustc"), None);
        let winner = result.winner.expect("override should win");
        assert_eq!(winner.rung, "env:ASTRA_RUSTC");
        assert!(winner.version.contains("1.90.0"));
        assert_eq!(result.attempts.len(), 1);
    }

    #[test]
    fn falls_back_to_path_when_override_fails() {
        let result = doctor_rust(&TestProbe, Some("missing-rustc"), None);
        let winner = result.winner.expect("path rustc should win");
        assert_eq!(winner.rung, "path:rustc");
        assert!(winner.version.contains("1.100.0"));
        assert_eq!(result.attempts.len(), 2);
    }
}
