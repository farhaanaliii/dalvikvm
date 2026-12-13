# Contributing to dalvikvm

dalvikvm is a standalone Dalvik Virtual Machine written in Rust. It executes
Android `classes.dex` files directly, with the Java standard library surface
implemented as native Rust code - there is no host JVM involved at runtime.

## Prerequisites

- A Rust toolchain (stable). That is all you need to build and test.
- Only for regenerating test fixtures: JDK 17 and Android build-tools 34.0.0
  (for `d8`). Normal development never needs them; see
  `tests/fixtures/README.md`.

## Build

```sh
cargo build --release
```

The binary lands in `target/release/dalvikvm` and runs a dex file like this:

```sh
dalvikvm -cp classes.dex com.example.Main
```

## Test

```sh
cargo test --release --tests
```

The suite has three tiers; `tests/README.md` describes them in full.

- `tests/behavior.rs` - end-to-end fixtures: real programs whose output is
  diffed byte-for-byte against a real JDK. This is the gold standard and
  where new behavioral coverage belongs.
- `tests/native_test.rs` / `tests/native_fixes.rs` - direct-call unit tests
  that pin one native method's contract.
- `tests/vm_test.rs` / `tests/unimplemented_native_test.rs` - small pins for
  VM-level decisions and bookkeeping.

### Adding behavior coverage

1. Write a `.java` program in `tests/fixtures/` that prints the behavior you
   care about.
2. Regenerate with `scripts/regenerate_fixtures.py` (needs `JDK_HOME` and
   `ANDROID_BUILD_TOOLS` set in the environment) to produce the `.dex` and
   `.expected` files.
3. Add the test to `tests/behavior.rs`.

Never hand-edit a `.dex` or `.expected` file - `.expected` is captured JDK
output, and a divergence between the VM and the JDK is a bug to fix in the
VM, not something to paper over in the fixture.

## Examples

Four runnable examples live in `examples/`:

```sh
cargo run --release --example inspect_dex -- <file.dex>
cargo run --release --example run_dex -- <file.dex> <ClassName> [args...]
cargo run --release --example embed_dex
cargo run --release --example invoke_method
```

- `inspect_dex` parses a dex file and prints its header statistics and
  defined classes.
- `run_dex` executes a class's `main` method through the VM.
- `embed_dex` embeds the VM in a Rust program: it assembles a tiny dex in
  code (see `examples/shared/dexbuild.rs`), loads it from memory, and runs
  its `main` - no dex file, no arguments.
- `invoke_method` calls individual methods of that same hand-built dex from
  Rust and reads the results back: an int return, a String return, and a
  thrown exception surfacing as an `Err`.

## Coding conventions

- Code is self-documenting; comments are reserved for logic that cannot
  explain itself.
- `PascalCase` for types, `snake_case` for functions and variables.
- Strict contracts: values guaranteed by a schema or signature are accessed
  directly. No fallback defaults, no dual-key fallback chains, and no
  swallowed errors - if required data is missing, fail fast and visibly.
- Configuration comes from the environment as-is; code carries no default
  values for ports, hosts, paths, or credentials.
- Match the conventions of the file you are editing before introducing new
  ones, and keep changes focused: one concern per commit.

## A note on scope

This repository is the VM only. It consumes dex files produced by external
toolchains; it does not contain a Java compiler, a dexer, or any other
project's code.

## Versioning and releases

The single source of truth for the version is `[package] version` in
`Cargo.toml`. Every other place that repeats it is synced by script,
never edited by hand:

- `Cargo.lock` (the dalvikvm package entry)
- `README.md` version badge
- `CHANGELOG.md` release heading

Scripts:

- `python3 scripts/bump-version.py X.Y.Z` sets the version in
  `Cargo.toml` and syncs `Cargo.lock`, the README badge, and the
  changelog. It does not commit, tag, or release.
- `python3 scripts/check-version.py` verifies all four places agree.
  CI runs it on code commits, and the release workflow separately
  verifies the pushed tag matches `Cargo.toml`.

Release flow: bump, review the diff, commit, merge to `main`, then tag
`vX.Y.Z` and push the tag. The release workflow builds the platform
archives with checksums and creates a draft release for review. No
separate release script is needed; the tag is the trigger.
