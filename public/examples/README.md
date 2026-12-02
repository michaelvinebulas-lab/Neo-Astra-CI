# Examples

Each directory contains a standalone Neo Astra project. Run commands from that
directory so Astra uses the project's manifests and local caches.

## hello

```sh
cd hello
astra check .
astra build . --target native
```

`check` validates the manifests and source code. `build` requires a C compiler
on `PATH` or a pinned toolchain in `build.json`.

Set `build.defaultTarget` to `js` or `ts` to try the source backends instead.

The public source mirror removes comments from `.ns` files. Add explanations
to this README instead.
