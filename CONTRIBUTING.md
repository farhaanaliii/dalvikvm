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
`opt-level = 3`, thin LTO, `codegen-units = 1`, `strip = true`, no incremental, so any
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

Runnable examples live in `examples/`. The README library
section is the one list of what each shows and how to run it;
keep that list current in the same commit as any example
change instead of restating it here. Examples must keep
compiling: `cargo check --release --examples`.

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
- `README.md` badge, version-output example, archive names
- `docs/*.md` banners, archive names, prerelease shorthand
  (for example `beta.3`), pinned git `rev` values
- `website/` files (the generator reads `Cargo.toml` for the
  header and footer version, so those need no repeat)
- `CHANGELOG.md` latest release heading

Scripts:

- `python3 scripts/bump-version.py [--dry-run] [--rev <commit>] X.Y.Z`
  sets the version in `Cargo.toml` and syncs all of the above,
  adding the changelog heading under `[Unreleased]`. `--rev` also
  moves the pinned git revision and its short form in docs; without
  it the pin is reported unchanged. It does not commit, tag, or
  release. A stable version while docs still say `beta.N` is refused
  until that wording is rewritten by hand.
- `python3 scripts/check-version.py [--list]` verifies every repeat,
  shorthand and rev pin agrees. CI runs it on code commits, and the
  release workflow separately verifies the pushed tag matches
  `Cargo.toml` and derives archive names, checksums and the
  prerelease flag from the tag.

Still manual at release time: the new
`.github/release-notes/vX.Y.Z.md` file and its compare link, the
changelog body, docs wording contrasting the downloadable release
with dev, test counts, binary sizes, and `Built:` example lines.

Release flow: bump, review the diff, commit, merge to `main`, then tag
`vX.Y.Z` and push the tag. The release workflow builds the platform
archives with checksums and creates a draft release for review. No
separate release script is needed; the tag is the trigger.
