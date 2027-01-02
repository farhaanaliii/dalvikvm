# dalvikvm test suite

Run everything with one command:

```sh
cargo test --release --tests
```

No JDK, no Android toolchain, and no network are needed. If a test needs
something outside the repo and this machine's Rust toolchain, it is in the
wrong tier.

Shape: each package has one integration-test binary (`tests/it/main.rs`
here, `crates/dalvikvm-cli/tests/it/main.rs` for the CLI), with every
suite a module inside it, so the runtime links once per package instead
of once per suite. Test names carry the module prefix; filter one suite
with `cargo test --test it native_fixes::`. Shared helpers live in
`tests/common/mod.rs`, including the one serial lock for suites that
need the process-global GIL to themselves.

## The tiers

### 1. `crates/dalvikvm-cli/tests/it/behavior.rs` - end-to-end behavior fixtures (the gold standard)

Each test runs the real dalvikvm binary on a checked-in `.dex` program and
diffs its stdout byte-for-byte against output captured from a real JDK.
See `tests/fixtures/README.md` for the fixture format and how to add one.

**Rule: new behavioral coverage goes here first.** If a change alters what
a Java program prints, returns, or throws, the proof is a behavior fixture
(or new lines in an existing one), not a direct-call test. These are the
only tests that exercise the whole pipeline - dex parsing, dispatch,
interpreter, and natives together - which is why they are the tests that
keep finding real bugs.

A green run means "matches the JDK on everything the fixtures cover",
nothing more. A divergence between the VM and the JDK is a bug to fix,
not a state to document: fix it, restore the fixture lines that expose
it, and let the suite prove the fix.

### 2. `tests/it/native_test.rs` and `tests/it/native_fixes.rs` - direct-call unit tests

These build heap objects by hand and call `invoke_native` directly. They
are fast and narrow, and they are the right tool for pinning one native
method's contract (argument handling, exception type, stored state) without
writing a whole program.

They are also brittle by construction: they depend on internal storage
layouts and calling conventions, so internal refactors can break them
without any behavior changing, and a passing one proves nothing about the
interpreter path. That trade is acceptable for regression pins on specific
natives - it is not where new behavioral coverage belongs, and a test that
duplicates a behavior fixture should be deleted, not kept alongside it.

### 3. Security regression suites

`tests/it/*_security.rs`, `tests/it/*sec_*.rs`, and `tests/it/esec_locks.rs`
pin hostile-input behavior: forged method references, receiver and
overload spoofing, malformed dex and archives, and resource limits.
They are direct-call and VM-level tests like tiers 2 and 4, grouped
by the attack surface they cover.

### 4. `tests/it/vm_test.rs` and `tests/it/unimplemented_native_test.rs` - VM pins

Small tests that pin VM-level decisions and bookkeeping: static-field name
canonicalization, classpath splitting, exception formatting, the rule that
`MessageFormat.format` resolves to the native implementation rather than
dex bytecode, and the tracking/dedup contract for unimplemented natives.

## Fixture tooling

`scripts/regenerate_fixtures.py` regenerates `.dex` / `.expected` pairs
from the `.java` sources in `tests/fixtures/`. It is for fixture authors
only; the test suite never invokes it.

`scripts/differential_fuzz.py` is the seeded differential harness for
authors: generated Java programs run on a JDK and on dalvikvm and diffed,
plus a hostile mutated dex/XML mode. It needs `JDK_HOME`,
`ANDROID_BUILD_TOOLS`, and `DALVIKVM_BIN` in the environment, so it is
not part of `cargo test` or CI.
