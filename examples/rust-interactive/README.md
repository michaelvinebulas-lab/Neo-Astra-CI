# Rust target example — interactive factorial

This program reads a number from **stdin** and prints its factorial. It is the
input-driven counterpart to the static conformance corpus.

```ns
foreign module io {
    fn read_int() -> i32 ! ParseIntError
}
```

The Rust backend maps the `io` host module to `astra_rt::read_line` /
`astra_rt::read_int`, so the generated binary needs no external runtime.

## Try it

```sh
astra check . --target rust --mode system
astra build . --target rust
echo 6 | ./target/release/interactive
```

Expected output:

```
Enter a number:
720
```

Invalid input exits with code `1` and prints `invalid input`.

The test `crates/astra-codegen-rust/tests/interactive.rs` performs exactly this
flow through the compiler API: compile the `.ns` source to `rust-source` and
`rust-manifest` artifacts, write a standalone crate, run `cargo build
--release --offline`, then drive the resulting binary with piped input.
