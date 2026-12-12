# AGENTS.md

Guidance for coding agents and contributors working in this repository.
Human-facing docs live in `README.md`, `CONTRIBUTING.md`, `COMPATIBILITY.md`,
and `tests/README.md`. This file covers what an agent needs before editing:
exact commands, where things live, the invariants that are easy to break,
and the boundaries that need maintainer approval first.

## What this project is

dalvikvm is a standalone Dalvik bytecode runtime written in Rust
(edition 2024, `rust-version = "1.85"` in `Cargo.toml`). It parses DEX
files (versions 035, 037, 038, 039), executes 16-bit register bytecode in
an interpreter, and implements the Java class-library surface it supports
as native Rust code. There is no host JVM, no Android runtime, and no JNI
at runtime. Inputs are `.dex` files directly, or `classes.dex` extracted
from `.jar` / `.apk` archives on the classpath.

Scope, stated plainly:

- This repository is the VM only. It consumes dex produced by external
  toolchains. It is not a Java compiler, not a dexer, not an Android GUI
  emulator, and not a display server.
- It is a general bytecode runtime. Correctness is defined by Dalvik /
  Java semantics and by matching a real JDK on observable behavior, not
  by making one particular program pass.
- Interpreter only. There is no JIT (see Boundaries).

## Commands

All commands run from the repository root. No JDK, Android toolchain, or
network is needed to build or test; the test suite is self-contained.

```sh
cargo build --release            # binary: target/release/dalvikvm
cargo test --release --tests     # full suite
cargo test --release --test behavior        # one suite
cargo test --release --test behavior <name> # one fixture test
cargo check --release --lib --bins
cargo clippy --release --all-targets
cargo fmt --check                # only if the change touches formatting
```

Run the binary the way the Android `dalvikvm` command is invoked:

```sh
target/release/dalvikvm -cp classes.dex com.example.Main arg1 arg2
target/release/dalvikvm -cp app.jar com.example.Main
target/release/dalvikvm -cp app.apk com.example.Main
target/release/dalvikvm -Dcustom.property=value -cp classes.dex com.example.Main
target/release/dalvikvm -verbose:class,jni -cp classes.dex com.example.Main
```

CLI surface (`src/main.rs`): `-classpath` / `-cp`, `-Dproperty=value`,
`-verbose:gc,jit,jni,class`, `-showversion`, `-help`,
`-Xbootclasspath:<path>`, `-XmsN`, `-XmxN`, `-XssN`, plus a set of
accepted-for-compatibility `-X` / `-XX` flags that are parsed and mostly
ignored so Android-style launch scripts do not break. Do not remove an
accepted flag just because it does nothing; scripts in the wild pass them.

Profiles in `Cargo.toml`: `release` is `opt-level = 3`, thin LTO,
`codegen-units = 1` and is the only profile performance numbers may come
from. `fast-release` (opt-level 2, no LTO, incremental) exists for faster
edit-compile cycles during development; never benchmark it, and never
compare a `fast-release` number against a `release` number.

Examples must keep compiling: `cargo check --release --examples` is part of
the gate for changes to the public library API. A signature change that
breaks an example updates the example in the same commit.

## Repository map

```text
src/main.rs          CLI: argument parsing, classpath loading, entry point
src/lib.rs           library surface; also sets
                     #![warn(clippy::undocumented_unsafe_blocks)]
src/dex.rs           DEX parser: header, string/type/proto/field/method
                     tables, class defs, code items, annotations, MUTF-8
src/opcode.rs        opcode table, instruction decoding, predecoding,
                     callsite/type/alloc caches, tiny-method plans
src/interp.rs        register interpreter: dispatch, invoke resolution,
                     exception handling, class initialization
src/vm.rs            heap, objects, field storage, class registry, GC,
                     monitors, ZIP directory cache, inline caches, Vm
src/native.rs        native dispatch routing by class-name prefix
src/native/          class-library natives, split by Java package:
  common.rs          shared helpers, object equality/hashing
  context.rs         NativeContext: argument access, return helpers
  fast.rs            FastNative: hot natives dispatched without a frame
  lang/              java.lang: string, primitives, reflect, annotation
  util/              java.util: collections, concurrent, zip, base64
  io/  nio/  net/  math/  text/  security/
src/threading.rs     guest threads: the GIL, register arenas, spawn/join
src/crypto.rs        hash/cipher primitives behind java.security/javax.crypto
src/embedded_texts.rs  embedded resource texts (timezone/locale data)
src/fast_hash.rs     the hash map type used on hot paths
tests/behavior.rs    end-to-end fixtures diffed against JDK output
tests/fixtures/      <Name>Behavior.java + .dex + .expected triples
tests/native_test.rs         direct-call native tests
tests/native_fixes.rs        direct-call regression pins
tests/vm_test.rs             VM-level pins
tests/unimplemented_native_test.rs  unimplemented-native bookkeeping
scripts/regenerate_fixtures.py      fixture regeneration, authors only
examples/            library-API examples; keep them compiling
COMPATIBILITY.md     implemented class-library surface, by package
```

The big files are big for a reason: `src/vm.rs`, `src/interp.rs`,
`src/opcode.rs`, and `src/native/util/mod.rs` are single compilation
units because splitting them has repeatedly cost measurable performance
or created circular-import churn. Do not split or reorganize them as a
drive-by refactor. A split needs its own justification and its own A/B.

## Architecture

Execution pipeline: DEX bytes -> parsed tables (`DexFile`) -> predecoded
instruction stream with baked caches (`PredecodedCode`) -> register
interpreter -> either dex bytecode, a native Rust implementation, or a
FastNative shortcut for hot calls.

### DEX parsing (`src/dex.rs`)

- Magic must be `dex\n035\0`, `037`, `038`, or `039`; anything else is
  rejected. The Adler-32 checksum over `bytes[12..]` is verified.
- Strings are MUTF-8, not UTF-8: NUL is encoded as `0xC0 0x80` and
  supplementary characters arrive as surrogate pairs. Use the existing
  `read_mutf8`; do not substitute `String::from_utf8` anywhere near dex
  string data.
- All table indices (string, type, proto, field, method) are untrusted
  input. Bounds-check before indexing; a malformed dex must produce an
  error, never a panic or an out-of-bounds read.
- `CodeItem` carries registers size, ins/outs, try/catch tables, and the
  raw `u16` instruction stream. Payload pseudo-instructions (packed
  switch, sparse switch, fill-array-data) live inside that stream; see
  the predecoding invariant below.

### Predecoding and caches (`src/opcode.rs`)

- Each method is predecoded once into `PredecodedCode`: decoded
  instructions plus cache cells (`BakedCell`, `CallsiteCache`,
  `TypeCache`, `AllocEntry`, `FieldSlotCell`) that later executions
  reuse. First execution resolves and bakes; later executions hit the
  baked target. Any change to resolution semantics must invalidate or
  re-derive what is baked, or stale targets will silently win.
- Predecoding walks payload words too. Switch and fill-array payloads
  decode as fake instructions with huge register operands. Any size
  derived from decoded operands (register files, frame layouts, tiny
  plans) must clamp to the declared register count. This exact bug has
  shipped before.
- Inline caches are keyed on receiver class identity (interned class
  ids, see below), including polymorphic entries. A cache key that
  ignores the receiver class, the method name, or the signature is a
  correctness bug even if tests pass; that collision class has also
  shipped before.
- "Tiny" methods get a `TinyPlan`: a straight-line fast path for small
  bodies. A tiny plan must be semantically identical to the general
  interpreter path, including exception behavior. If a shape cannot be
  proven identical, reject it from the tiny path instead of approximating.

### Interpreter (`src/interp.rs`)

- Register machine: values are `u32` words in a register file; wide
  values (`long`, `double`) occupy register pairs, low word first.
  Object references are heap ids (`ObjectId = u32`), with 0 as null.
  There is no tagged-pointer scheme; do not invent one locally.
- `execute_method` is the public entry; nested execution (callbacks from
  natives into dex code, stream lambdas, comparators, `toString` during
  formatting) re-enters through the same machinery. Re-entrancy is
  normal: natives call back into the interpreter, and the interpreter
  calls natives, several levels deep.
- Class initialization (`<clinit>`) runs through
  `ensure_class_initialized` and must run exactly once per class, in
  superclass-first order, and be safe against re-entry from its own
  initializer.
- Exceptions are Java objects plus a Rust `Result<_, String>` channel.
  The string channel carries the exception identity up to the nearest
  catch handler (`find_catch_handler`, `is_exception_subclass`).
  Throwing the wrong exception type, or a Rust panic, where Java code
  expects a catchable exception is a behavior bug. Match the JDK
  exception type for the failure: `NullPointerException`,
  `ArrayIndexOutOfBoundsException`, `ArrayStoreException`,
  `ClassCastException`, `ArithmeticException` on integer divide by zero,
  `NegativeArraySizeException`, and so on.
- Virtual/interface dispatch resolves on the receiver's runtime class,
  walking superclasses and interfaces, and must respect overrides in
  user classes over native defaults (and the reverse for native-override
  classes, see Natives). `invokespecial`, `invokestatic`, and
  `invokeinterface` are not interchangeable shortcuts.

### Heap, fields, and identity (`src/vm.rs`)

- Objects live in the `Heap` arena and are referenced by `ObjectId`.
  Ids are stable for the life of the object; identity (`==`,
  `System.identityHashCode`, `IdentityHashMap`) depends on it.
- Field storage has multiple homes, and this is the single easiest
  invariant to break:
  - declared slots: dense `DeclaredSlots` indexed by `FieldLayout`,
  - overflow/extra storage for fields not in the declared layout,
  - native collection state (`CollState`) for map/set/list internals.
  Equality, hashing, copying/cloning, reflection, and serialization-like
  walks must see all homes. Code that iterates only one home has caused
  same-class objects to compare equal and collections to silently empty
  themselves. When in doubt, use the existing `InstanceFields`
  iteration/accessors instead of reaching into one storage directly.
- Declared slots win over stale extra entries for the same field name.
  If a field migrates between homes, the migration must not resurrect an
  old value.
- Class names and strings are interned (`intern_class_id`,
  `intern_class_name`, `intern_string`); class identity comparisons use
  interned ids, and `java.lang.Class` instances are canonical so `==`
  on `Class` objects works. Do not allocate a fresh class-name string
  per lookup on a hot path, and do not compare class identity by
  string equality where an id comparison exists.
- String interning (`String.intern`) is observable behavior: interned
  strings must be reference-identical. The intern table is also a GC
  root (below).
- ZIP/JAR/APK central directories are parsed once and cached
  (`ZipDir`); classpath resource and class loading read through that
  cache. Entry data is shared (`SharedBytes`), not copied per read.

### Garbage collection

- Mark-sweep over the heap arena, triggered by allocation count against
  a threshold derived from the post-GC live set
  (`heap.post_gc_live`, floor 100,000 allocations). `gc_suppress`
  defers collection inside operations that hold raw ids across
  allocations; respect it, and pair every increment with a decrement on
  all paths, including error paths.
- Roots include: static fields, interned strings, live thread register
  files and call stacks, monitors, weak-reference bookkeeping, and
  native resources. Adding a new place that holds an `ObjectId` across
  an allocation means adding it to the root scan, or the object can be
  swept while still referenced. This failure mode is silent and
  timing-dependent; it will not reliably show up in small tests.
- Weak references must actually clear when their referent dies, and
  reference queues must be notified. Do not "fix" a weak-ref test by
  keeping the referent alive.
- GC buffers (`gc_mark_buf`, `gc_stack_buf`) are reused across
  collections; do not allocate fresh mark structures per collection on
  the hot path without measuring.

### Threading and monitors (`src/threading.rs`)

- Guest threads are real host threads serialized by a global
  interpreter lock (the GIL in `threading.rs`). Most VM state assumes
  the GIL is held; that assumption is what makes several `unsafe`
  invariants true. Code that releases the GIL (sleep, yield, blocking
  I/O, `Object.wait`) must re-acquire it before touching VM state, and
  must restore its register file / execution state afterwards
  (`exec_enter` / `exec_exit`, the reacquire hook).
- Register files come from per-thread arenas (`RegSlice`); a frame's
  registers are not a fresh `Vec` per call. Do not hold a register
  slice reference across a call that can re-enter and reuse the arena.
- Monitors are re-entrant per thread with a hold count
  (`Vm::monitors`, `monitor_enter`/`monitor_exit`). `wait` releases the
  full hold count and restores it on wakeup; `notify`/`notifyAll`
  semantics and spurious-wakeup tolerance must match Java.
- Daemon vs non-daemon threads decide process exit (`join_non_daemon`).
  A change that makes the process hang on exit, or exit while
  non-daemon work remains, is a behavior regression.
- `ThreadLocal` storage is per guest thread and must not leak across
  threads or survive thread death into a reused host thread.

### Natives (`src/native.rs`, `src/native/`)

- Dispatch is routed by class-name prefix (`native_route`,
  `native_handler`) into per-package handlers. `invoke_native` is the
  general entry; `invoke_native_routed` / `invoke_native_handled` are
  the baked-route fast entries. Adding a native means wiring it into
  the right package handler and making sure the route table actually
  reaches it; an implemented-but-unrouted native looks exactly like an
  unimplemented one.
- Some classes are native-override classes (`is_native_override_class`):
  the native implementation wins even if dex bytecode for the class is
  present. Others (`is_native_class`) are native only when no dex
  definition exists. Putting a class in the wrong set changes dispatch
  for every program that bundles its own copy.
- Argument convention: `NativeContext` exposes args as `u32` words;
  wide args (`long`/`double`) consume two slots, low word first
  (`arg_u64`). `this` is arg 0 for instance methods. Shorty and
  signature strings describe the method; overload resolution must match
  the exact signature, not just the name. Reflective invocation has the
  same rule.
- Return convention: `Ok(Some(u64))` for a value (wide values packed in
  the `u64`), `Ok(None)` for void, `Err(String)` for a thrown Java
  exception. Use the `ok_val` / `ok_void` / `ok_bool` / `ok_string`
  helpers instead of hand-rolling.
- FastNative (`src/native/fast.rs`) dispatches hot methods
  (`System.arraycopy`, `Math.*`, `Object.*`, `StringBuilder.append`,
  enum helpers, and similar) without building a call frame. A
  FastNative entry must be behaviorally identical to the general native
  path, including bounds checks and exception types. If it cannot be,
  it does not belong in FastNative.
- Unimplemented natives are tracked and reported
  (`report_unimplemented_native`, `UnimplementedNativeInfo`), deduplicated
  so a hot missing method does not flood output. Never silence that
  reporting to make a program appear to work, and never return a
  plausible-looking wrong result for an unimplemented method: fail
  visibly or document the gap.
- Collections (`HashMap`, `TreeMap`, `LinkedHashMap`, sets, `EnumMap`,
  `IdentityHashMap`, lists, deques) keep native state in `CollState`
  with bucket indices and write-drift healing (`HEAL_SCAN_LIMIT`).
  Java-visible semantics (hashing via `object_hash`, equality, iterator
  invalidation, view write-through for `keySet`/`entrySet`/`subList`,
  unmodifiable/synchronized wrappers) must hold even though storage is
  native. Hash and equality of keys go through guest `hashCode` /
  `equals`, which can call back into the interpreter; do not hold
  borrows of collection state across such callbacks.
- Sorting uses guest comparators via callbacks; comparator exceptions
  propagate, and TimSort/dual-pivot behavior for primitives must match
  `java.util.Arrays` / `Collections.sort` observable results, including
  stability where Java guarantees it.

### Compatibility surface

- `COMPATIBILITY.md` is the public record of what is implemented, by
  package: `java.lang`, `java.math`, `java.text`, `java.util` and
  streams, `java.nio` / `java.nio.file`, `java.io`, reflection,
  `java.util.concurrent` basics, crypto/security, `java.net`.
  When a change adds or removes implemented surface, update it in the
  same commit. Do not claim surface in `COMPATIBILITY.md` or the README
  that is not implemented and tested.
- Known gaps, do not fake them:
  - Regex backreferences and lookarounds are unimplemented (the engine
    is finite-automaton based). Programs using them must fail visibly,
    not match wrongly.
  - `MathContext.hashCode()` is unimplemented.
  - `HashMap` iteration order is insertion order; the Java spec does not
    specify an order, but tests must not depend on JDK bucket order.
- Numeric behavior matches the JDK where observable: float/double
  formatting (`FloatingDecimal` behavior), `String.format` including
  `%a`, `BigInteger`/`BigDecimal` scale and rounding, `Random`'s exact
  LCG sequence, calendar week fields and `SimpleDateFormat` patterns,
  timezone/DST rules via `chrono-tz`. "Close enough" numeric output is
  a failing behavior fixture waiting to happen; the JDK is the oracle.
- Desugared input is normal input: dex produced with a low min-api
  contains synthetic backport classes (for example `$$ExternalSynthetic
  Backport` for newer `String` methods). Those execute as ordinary dex
  code. Do not special-case synthetic class names in the VM.

## Errors and failure behavior

- Malformed dex, missing classes/methods/fields, and unsupported
  features produce errors with the Java-visible type where one exists
  (`ClassNotFoundException`, `NoSuchMethodError`, `NoSuchFieldError`,
  `UnsatisfiedLinkError` for missing native libraries, and so on).
- A Rust panic on guest-controlled input is a bug. Guest input includes
  dex bytes, classpath archives, file contents, and arguments. Audit
  indexing, slicing, arithmetic overflow, and allocation sizes derived
  from guest data (array lengths, string lengths, counts) before
  trusting them.
- Do not swallow errors into empty results, default values, or silent
  fallbacks. If required data is missing, fail fast and visibly.
- Fault reports (`FAULT_REPORT_MARKER`) exist so a crash prints VM
  state. Keep that path working when touching dispatch or frames.

## Unsafe code

- `src/lib.rs` warns on undocumented unsafe blocks
  (`clippy::undocumented_unsafe_blocks`). Every `unsafe` block carries
  a `// SAFETY:` comment stating the invariant that makes it sound, in
  terms of this codebase (GIL held, id rooted, slice outlives frame,
  operand clamped), not generic boilerplate.
- Most unsafe invariants rest on three pillars: the GIL serializes
  execution, baked cache cells outlive their executions, and guest
  operands are clamped/checked at boundaries. If a change weakens a
  pillar, every SAFETY comment citing it must be re-audited in the same
  change.
- Input-shaped invariants (payload words, malformed dex, huge operands)
  are checked at the boundary, not assumed. One unchecked write past a
  buffer is heap corruption, not a performance win.
- Prefer removing unsafe over documenting around it when performance is
  equal. New unsafe needs a measured reason.

## Code style

- Match the conventions of the file being edited first.
- `PascalCase` types, `snake_case` functions and variables.
- Self-documenting code; comments only where logic cannot explain
  itself, except mandatory `SAFETY:` invariants beside unsafe code.
- Strict contracts: values guaranteed by a schema, signature, or
  earlier check are accessed directly. No fallback defaults, no
  dual-key fallback chains, no redundant type coercions, no swallowed
  errors. Missing required data fails fast.
- Configuration comes from the environment as-is; do not add code
  defaults for paths, hosts, ports, or credentials.
- Opening braces stay on the declaration line. Blank lines separate
  logical groups, not every statement. Statements stay on one line
  unless they are multi-line collections or structured literals.
- Prefer modifying existing files over adding new ones. Ask before
  adding a dependency; the dependency list is deliberately short and
  every entry is pure Rust (no host OpenSSL/JNI-style bindings).
- No application-specific or tool-specific hacks, names, fixtures, or
  special cases anywhere in code, tests, or commit messages. External
  programs may expose bugs; fix the general semantics and name fixtures
  by API or bytecode shape. A fix that only works for the program that
  exposed it is not a fix.

## Worked examples

### Adding a native method

Say `java.lang.Math.clamp`-style coverage is missing and the unimplemented
report names it. The full path, using the existing `Math.min` arm in
`src/native/lang/mod.rs` as the shape to copy:

1. Find the package handler. `java/lang/*` routes to
   `src/native/lang/mod.rs`; confirm the route in `native_route`
   (`src/native.rs`) reaches that handler for the class. A new package
   prefix needs a route entry, not just a handler arm.
2. Add the match arm keyed on `(class, method)`, then branch on
   `ctx.shorty` for overloads. Shorty starts with the return type, then
   parameter types: `III` is `int (int, int)`, `DDD` is
   `double (double, double)`, and a `long` parameter consumes two arg
   slots, so the second `long` starts at `ctx.arg_u64(2)`, not index 1.
   Instance methods have `this` at arg 0; static methods do not.
3. Return through the helpers: `Some(ctx.ok_val(bits))` for a value,
   `Some(ctx.ok_void())`, `Some(ctx.ok_bool(b))`, or
   `Some(Err("java.lang.IllegalArgumentException: ...".to_string()))`
   for a thrown Java exception with the JDK exception type. Returning
   `None` means "not handled here" and falls through to the
   unimplemented report; never return `None` for a method you claim to
   implement.
4. Decide FastNative separately. Only add a `src/native/fast.rs` entry
   if the method is hot and the fast path is behaviorally identical,
   exceptions included. Most new natives do not need one.
5. Update `COMPATIBILITY.md` in the same commit if the implemented
   surface changed.
6. Prove it with a behavior fixture (below) that prints the result,
   including edge inputs: NaN, signed zero, overflow, and the exception
   case. A direct-call test in `tests/native_fixes.rs` may pin the
   contract in addition, never instead.

### Adding a behavior fixture

1. Write `tests/fixtures/<Name>Behavior.java`: one public class named
   after the file, `main` printing deterministic labeled lines. Print
   exception class names for expected-exception cases instead of
   crashing. No timing, unseeded randomness, or host paths.
2. Add the test to `tests/behavior.rs`:
   `#[test] fn <name>_behavior() { check("<Name>Behavior"); }`
3. Regenerate the pair with JDK 17 and Android build-tools 34.0.0 set in
   the environment (no defaults):
   `JDK_HOME=... ANDROID_BUILD_TOOLS=... python3 scripts/regenerate_fixtures.py <Name>Behavior`
   This compiles the `.java`, dexes it at `--min-api 21`, and captures
   `.expected` from a real JDK. Never hand-write either output file.
4. Run `cargo test --release --test behavior <name>`. If output
   diverges, fix the VM, not the fixture. Lines that cannot pass yet
   are held out only with a comment in the `.java` source saying which
   lines and why, treated as follow-up work.
5. Commit the `.java`, `.dex`, `.expected`, and the `behavior.rs` entry
   together. The `.dex` is whitelisted in `.gitignore` only under
   `tests/fixtures/`.

## Testing

Three tiers, described fully in `tests/README.md`:

1. `tests/behavior.rs` (gold standard): each fixture runs the real
   binary on a checked-in `.dex` and diffs stdout byte-for-byte against
   output captured from a real JDK. New behavioral coverage goes here
   first. If a change alters what a Java program prints, returns, or
   throws, the proof is a behavior fixture (or new lines in an existing
   one).
2. `tests/native_test.rs` / `tests/native_fixes.rs`: direct-call tests
   pinning one native's contract. Fast and narrow, brittle by
   construction (they depend on internal layouts), and they prove
   nothing about the interpreter path. Right tool for regression pins;
   wrong place for new behavioral coverage. A direct-call test that
   duplicates a behavior fixture should be deleted, not kept.
3. `tests/vm_test.rs` / `tests/unimplemented_native_test.rs`: pins for
   VM-level decisions and unimplemented-native bookkeeping.

Rules that apply to all tiers:

- Every correctness fix ships with a regression test that fails without
  the fix. If a fix genuinely cannot be triggered by a test, say so in
  the commit message instead of silently skipping coverage.
- Fixtures are triples: `<Name>Behavior.java` (provenance, never run by
  the suite), `<Name>Behavior.dex` (compiled once), and
  `<Name>Behavior.expected` (JDK-captured stdout). Never hand-edit a
  `.dex` or `.expected` file. A divergence from `.expected` is a VM bug
  to fix, not a fixture to adjust. If a line must be held out, the
  fixture source says which lines and why, as follow-up work.
- Regenerating fixtures is author-only and needs JDK 17 plus Android
  build-tools 34.0.0 (`d8 --min-api 21`), via
  `scripts/regenerate_fixtures.py` with `JDK_HOME` and
  `ANDROID_BUILD_TOOLS` set (no defaults). `cargo test` never invokes
  it. If `.expected` changes for an unchanged `.java`, the toolchain
  changed; investigate before committing.
- Fixture programs print deterministic, labeled lines: no timing, no
  unseeded randomness, no host-specific paths. Expected-exception cases
  print the exception class name instead of crashing. Prefer APIs that
  exist at API 21; newer APIs arrive as desugared backports and behave
  as they would on a min-api-21 runtime.
- `.gitignore` ignores `*.dex` / `*.apk` generally but whitelists
  `tests/fixtures/*.dex`; `.gitattributes` marks dex/jar/class binary
  and pins `.expected` to LF. Do not fight these rules with force-adds
  outside the fixture directory.
- Before claiming a change done: `cargo test --release --tests` fully
  green, plus the large-workload check below when interpreter, native,
  GC, or dispatch semantics changed. Compile-only or mock evidence is
  not completion.

## Performance work

- Correctness first: a faster build that breaks behavior is a failure,
  not a trade-off. Revert or fix before continuing.
- Every performance candidate is A/B tested on the same workload, same
  machine, same profile (`release`), interleaved where load noise
  matters, with before/after numbers from the same test and the
  baseline named. Small synthetic benchmarks alone never prove a
  performance claim; they are for iteration, not verdicts.
- Before any performance claim or merge of performance work, run a
  large real-world workload end to end (a real program doing real work
  through the VM, per-stage timings reported) in addition to the full
  test suite. Small suites have stayed green while the large workload
  was broken; that gate exists because of it.
- Revert candidates with no measured gain. Keep only measured wins, or
  work-removal that cannot regress semantics, and say which kind it is.
- Profile before guessing: counters and sampling first, hot function
  identified before it is rewritten. Record any debugging or profiling
  method that proves it works, where future contributors will find it.
- Watch allocation and cloning on hot paths: class-name strings, field
  names, `Arc` clones, and hash-map lookups with owned keys have each
  been the bottleneck at different times. Borrowed keys, interned ids,
  and precomputed layouts are the established tools.
- Benchmark artefacts, logs, screenshots, and reports never enter the
  repository. Numbers that belong in the README are measured, dated,
  and state the machine and method, like the existing table.

## Boundaries: ask the maintainer first

- Starting JIT work. It changes the project's scope and risk profile.
- Changing the public library API (`src/lib.rs` surface:
  `dex`, `vm`, `interp`, `native`, and friends) in a breaking way.
- Adding or upgrading a dependency.
- Changing repository visibility, releases, version numbers, or the
  license.
- Deleting test fixtures, examples, or documentation.
- Reorganizing module structure (splitting `vm.rs` / `interp.rs` /
  `opcode.rs`) or changing the field-storage, GC-root, or GIL model.

Never, with or without asking:

- Commit secrets, tokens, keys, or credentials, or print them in logs
  or reports.
- Commit verification artefacts: benchmark logs, pixel diffs,
  screenshots, analysis dumps, progress reports. The README is a
  project README (what it is, how to build, structure, license), never
  a progress tracker or status log.
- Fake an unimplemented feature with a plausible-looking result.
- Land one large mixed commit.

## Commits and pull requests

- Work on a branch; never commit directly to `main`. After a branch is
  merged or deleted, new work starts on a fresh branch.
- Small, focused commits: one concern each, tree building and tested at
  every commit. Push only the branch you own; merging, deleting
  branches, and publishing are maintainer actions unless explicitly
  delegated.
- Commit subjects use a short prefix (`fix:`, `perf:`, `test:`,
  `docs:`) and a plain description of the change. The body states what
  was proven: tests run, fixture added, A/B numbers with baseline, or
  the large-workload result. Claims in the message must match evidence
  actually produced.
- A pull request description states what changed, why, and how it was
  tested, and calls out any known gap left behind (untestable fix,
  held-out fixture lines) instead of omitting it.
- Reviewing a parallel branch means fetching it, auditing the diff for
  scope and invariants above, and running the tests yourself. Green CI
  on someone else's branch is not a review.

## Where to look next

- `README.md`: user-facing overview, CLI, library use, benchmarks.
- `CONTRIBUTING.md`: contributor setup and fixture workflow.
- `SECURITY.md`: how to report a security issue.
- `CODE_OF_CONDUCT.md`: community expectations.
- `CHANGELOG.md`: notable changes per release.
- `COMPATIBILITY.md`: implemented surface by package.
- `tests/README.md` and `tests/fixtures/README.md`: test tiers and
  fixture format in full.
- This file: the invariants. When code and this file disagree, one of
  them is wrong; fix the wrong one in the same change and say which.
