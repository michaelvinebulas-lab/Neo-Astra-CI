# Install and upgrade

Neo Astra `1.3.0` is available as a native package for supported platforms. Once installed, `astra`, `nopm`, and `nova` run without Node.js, npm, or Cargo. No background service is installed.

## Supported platforms

| Platform | Release archive | npm package |
| --- | --- | --- |
| Windows x64 | Yes | `neo-astra-windows-x64` |
| Linux x64 | Yes | `neo-astra-linux-x64` |
| macOS arm64 | Yes | `neo-astra-darwin-arm64` |

You can build from source on other platforms, but they are not official release targets for version 1.3.0.

## Install with npm

You need Node.js 22 or later for installation:

```sh
npm install --global neo-astra
astra --version
nopm --version
nova version
```

Do not use `--ignore-scripts`; the install script places the native binaries. After installation, the commands run without Node.js or npm.

## Install from a release archive

Download the archive for your platform from the GitHub releases page, along with its matching `.sha256` file.

```sh
sha256sum -c neo-astra-*.sha256
tar -xf neo-astra-*.tar.gz
./neo-astra-*/bin/astra --version
```

On Windows, check the checksum with `Get-FileHash -Algorithm SHA256` and extract the `.zip` archive with `Expand-Archive`.

The archive contains:

- `bin/astra` (`.exe` on Windows): the CLI, including `astra nopm`.
- `bin/nopm` (`.exe` on Windows): a launcher for `astra nopm`.
- `bin/astra-compiler`: the native compiler.
- `bin/nova`: the Nova development runtime.
- `typescript/tsc`: the pinned native TypeScript compiler used by `@script:ts`.

The binaries are compiled and stripped. The package does not include TypeScript source files, source maps, comments, or debug symbols.

The `.sha256` file can detect a corrupted download, but it does not verify who published the archive. Release archives also include provenance attestations. If an attestation is available, verify it with the GitHub CLI:

```sh
gh attestation verify neo-astra-*.tar.gz --repo luminousvalentine-cell/Neo-Astra
```

## Requirements

- **Node.js 22 or later with npm** for npm installation and source builds. Installed packages do not need Node.js at runtime.
- **Rust stable** for source builds. If Rust is missing, the bootstrap installs it through `rustup`.
- **A C compiler** for `native` and `c` builds: `clang`, `gcc`, or `cc`. On Windows, you also need a linker, such as MSVC build tools or a complete MinGW toolchain.
- **Git** for Git package sources. NoPM may also use npm, Cargo, or system package managers when a project depends on them.

## First run

```sh
astra --help
astra check path/to/project
astra fmt path/to/project --check
astra build path/to/project --target native
astra doctor
```

`astra check` validates the project manifests and source code. `astra build` uses the target configured in `build.json` or `build.toml`, unless you specify `--target`. Run `astra build --help` to see the targets available in your release. `astra doctor` shows how Astra finds the C toolchain.

A project needs exactly one core manifest (`core.json` or `core.toml`). A build manifest (`build.json` or `build.toml`) is optional. See [`examples/hello`](examples/hello) for a working project.

## C toolchain

`astra doctor` searches for a C compiler in this order:

1. `ASTRA_CC`, if set.
2. A pinned local cache under `<project>/.tools/toolchain/<id>/`.
3. `clang`, `gcc`, or `cc` on your `PATH`, preferring a compiler that passes the hosted probe.

Set the toolchain policy in your build manifest:

```json
{
  "toolchain": { "c": "auto" }
}
```

`auto` selects a hosted compiler from `PATH`. A family pin such as `clang` or `gcc` uses the cache if an entry is available and may fall back to `PATH`. A versioned pin, such as `zig@0.13.0` or `clang@18`, uses the specified version instead of a compiler found on `PATH`.

For a versioned pin, Astra downloads the official archive for your operating system and architecture, checks its size and SHA-256 hash, extracts it with the system `tar` command, and installs it in the project. Use `--no-download` to skip the download. If installation fails, the error identifies the archive and explains how to install it manually.

## Upgrade

With npm:

```sh
npm update --global neo-astra
astra --version
```

For an archive install, download the new version, verify its checksum, and replace the old unpacked directory. Published tags are immutable; release changes are published under a new version.

All package versions are kept in sync. If `astra --version` does not match the package metadata, reinstall the package rather than changing one version by hand.

## Uninstall

With npm:

```sh
npm uninstall --global neo-astra
```

For an archive install, delete the unpacked directory. Each project stores its data in `.astra/` and `.tools/`. Remove those directories only if you no longer need the project’s package store or toolchain cache.

## Troubleshooting

| Error | Meaning |
| --- | --- |
| `NS9001` | The project is missing a core manifest or has both `core.json` and `core.toml`. Exactly one is required. |
| `NS9003` | Astra could not find the `astra-compiler` binary. Reinstall the package. |
| `NS9101` | The `toolchain.c` setting is malformed. |
| `NS9102` | A pinned toolchain cache entry is missing, does not match, or is incomplete. |
| `NS9103` | `ASTRA_CC` does not point to a usable C compiler. |
| `NS4019` | A task handle would be copied across a task boundary. |

In version 1.3.0, `app` mode is partial, and `web` and `system` are previews. Unsupported modes and library features should produce an error. If Astra silently falls back or accepts a build it should reject, report it as a bug.