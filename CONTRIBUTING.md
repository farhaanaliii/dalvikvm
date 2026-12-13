# Contributing

dalvikvm is a Dalvik VM in Rust. It runs `classes.dex` directly, and
the Java library it supports is native Rust code. No host JVM.

## Prerequisites

- Stable Rust. That is all you need to build and test.
- JDK 17 and Android build-tools 34.0.0, only if you regenerate test
  fixtures. Normal work never needs them; see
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

Day-to-day edit loop, use `fast-release`. The `release` profile is
`opt-level = 3`, thin LTO, `codegen-units = 1`, no incremental, so any
source change recompiles the whole crate on one thread and relinks every
test binary. That is for shipped binaries and benchmarks, not iteration.

```sh
cargo test --profile fast-release --tests
```

Final gate before merging, and all performance numbers, use release:

```sh
cargo test --release --tests
```

Three tiers, described in `tests/README.md`:

- `tests/behavior.rs` - real programs, output diffed byte-for-byte
  against a JDK. New behavior coverage belongs here.
- `tests/native_test.rs` / `tests/native_fixes.rs` - unit tests that
  pin one native method at a time.
- `tests/vm_test.rs` / `tests/unimplemented_native_test.rs` - small
  pins for VM-level decisions.

### Adding behavior coverage

1. Write a `.java` program in `tests/fixtures/` that prints the behavior you
   care about.
2. Regenerate with `scripts/regenerate_fixtures.py` (needs `JDK_HOME` and
   `ANDROID_BUILD_TOOLS` set in the environment) to produce the `.dex` and
   `.expected` files.
3. Add the test to `tests/behavior.rs`.

Never hand-edit a `.dex` or `.expected` file. `.expected` is captured
JDK output. If the VM disagrees with it, fix the VM.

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

The full rules live in `.rules` (`AGENTS.md` and `GEMINI.md` link to
it). The short version: match the file you are editing, keep changes
to one concern per commit, and fail fast instead of papering over
missing data with defaults.

## Scope

This repo is the VM only. It runs dex files made by other tools; it
is not a Java compiler or a dexer, and it contains no other project's
code.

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
