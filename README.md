<div align="center">

# dalvikvm

Run Dalvik dex anywhere. No Android, no JDK, no emulator.

A single Rust binary that executes dex bytecode on Windows and Linux, runs dex-packaged tools such as ECJ, D8, R8, and apksigner as plain dex programs, and embeds into Rust programs that need to execute dex. This is a beta: expect rough edges, and read the known gaps below before relying on it.

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg)](#)
[![Spec](https://img.shields.io/badge/spec-DEX%20035%20%7C%20037%20%7C%20038%20%7C%20039-brightgreen.svg)](#)
[![Tests](https://img.shields.io/badge/tests-426%20passed%20%7C%200%20failed-success.svg)](#)
[![Version](https://img.shields.io/badge/version-0.1.0--beta.1-blue.svg)](#)

</div>

> [!IMPORTANT]
> dalvikvm is an independent, clean-room reimplementation written from scratch in Rust. It is not affiliated with, endorsed by, or sponsored by Google LLC or the Android Open Source Project. Android, Dalvik, and ART are trademarks of Google LLC, used here only to describe compatibility. No Google or Android Open Source Project source code is included in this repository. See [NOTICE](NOTICE) for details.

```bash
cargo build --release
./target/release/dalvikvm -cp classes.dex com.example.Main
./target/release/dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

That is the whole pitch: dex is a portable bytecode format, so run it like one. On a desktop, in CI, in Termux on a phone, or embedded in your own Rust program. No JVM install, no Android SDK, no emulator image.

## Overview

dalvikvm is an independent Dalvik execution engine written from scratch in Rust. It parses DEX directly, executes 16-bit register bytecode in an interpreter (no JIT), and implements the Java class-library surface it supports as native Rust code.

> [!NOTE]
> dalvikvm is a headless bytecode execution engine built for developer tooling, command-line binaries, backend utilities, and test harnesses. It executes Dalvik dex via standard entry points. A `.jar` or `.apk` on the classpath is only a container: the `classes.dex` inside it is what loads and runs. A normal Java `.jar` full of JVM `.class` files does not run here, that still needs a JVM. It is not an interactive Android OS GUI emulator or display server.

| Characteristic | Traditional JVM / Android Runtime | dalvikvm (Rust) |
| :--- | :--- | :--- |
| Runtime Requirement | Full JRE/JDK (300MB+) or Android Emulator (GBs) | Standalone single binary (7.1 MB, measured) |
| Cold Startup Time | 400ms - 1.2s | ~6 ms (measured) |
| Host Environment | Requires Java or Android OS installation | Bare-metal Windows and Linux |
| Cryptography & I/O | Host JNI / OpenSSL / Native bindings | Pure Rust cryptography |

## Real-World Showcases

The large workloads dalvikvm is tested against are dex-packaged developer tools: ECJ, D8, R8, and apksigner. ECJ compiles Java, D8 dexes classes, R8 shrinks and optimizes with a keep rule, and apksigner signs and verifies APKs. A full Android app build was proven end to end: ECJ compiled 383 classes, D8 and R8 each produced a dex, and both APKs signed and verified (v1, v2, and v3). The R8 full-app dex is valid but not byte-identical to the host JVM output; shrinking and renaming decisions differ (610 classes against 617 on the host). Other tools may still hit unimplemented natives and fail by name.

### 1. D8, dex form (`d8.dex`)
Compile Java bytecode to Dalvik DEX format with a dex-packaged D8 build:

```bash
dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

### 2. R8, dex form (`r8.dex`)
Shrink and optimize an app with a dex-packaged R8 build:

```bash
dalvikvm -cp r8.dex com.android.tools.r8.R8 --lib android.jar --pg-conf rules.pro --output ./build/ build/classes/
```

### 3. Android APK Signer (`apksigner.dex`)
Verify and sign Android application packages using pure Rust cryptography (RSA, PKCS#1 v1.5, AES, and SHA-256):

```bash
dalvikvm -cp apksigner.dex com.android.apksigner.ApkSignerTool sign --key debug.pk8 --cert debug.x509.pem app.apk
```

### 4. Eclipse Java Compiler (dex form)
Compile Java source code directly into class files on headless environments. The `ecj.jar` below is not the normal ECJ jar: it is ECJ dexed and packaged as a jar containing `classes.dex`, the same trick Android toolchains use so tools can run under `dalvikvm` in Termux. D8 and apksigner are packaged the same way in some toolchains. The dex inside is what runs:

```bash
dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -version
dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -1.8 -cp android.jar -d build/ src/
```

Why a jar here, when D8 and R8 above are bare dex? A jar is a zip container, and this one carries two things together: `classes.dex`, the code dalvikvm runs, and ECJ's parser tables and message bundles, which ECJ reads as classpath resources at runtime. Resource lookup finds them inside the same jar, so one file is enough. A bare `.dex` is code only, resources are stripped out during dexing, so a bare `ecj.dex` needs its resources directory next to it on the classpath or it fails. D8 and R8 need no such thing: their main path reads no classpath resources, so bare `d8.dex` and `r8.dex` are the normal form. A normal JVM `.jar` of `.class` files will not run; a jar or apk only works when it contains `classes.dex`, because the dex inside is what runs.

## Architecture

Raw DEX becomes parsed tables, then a predecoded instruction stream
with baked caches, then register bytecode execution backed by native
Rust state. There is no host JVM, no Android runtime, and no JIT.

```mermaid
flowchart TB
    subgraph Inputs["Classpath inputs"]
        DEX[".dex file"]
        JAR[".jar / .apk<br/>classes.dex inside"]
        RES["Classpath resources<br/>from the same archives"]
    end

    subgraph Loading["Classpath loading"]
        CLI["CLI<br/>-cp, -D, -Xmx, main class"]
        ZIP["ZIP directory cache<br/>parsed once, entries shared"]
        ADD["add_dex<br/>new dex set, cache generation advances"]
    end

    subgraph Parsing["DEX parser"]
        HDR["Header check<br/>035 / 037 / 038 / 039, Adler-32"]
        TABLES["Tables<br/>strings, types, protos<br/>fields, methods, class defs"]
        CODE["Code items<br/>registers, ins/outs, try/catch<br/>raw u16 instruction stream"]
        MUTF["MUTF-8 strings<br/>annotations stay lenient"]
    end

    subgraph Predecode["Predecode, once per method"]
        INSNS["DecodedInsn stream<br/>pc mapping, payload words clamped"]
        CACHES["Baked cache cells<br/>static, mono, callsite<br/>type, alloc, field slots"]
        TINY["TinyPlan<br/>small straight-line bodies<br/>frameless when proven identical"]
    end

    subgraph Execution["Register interpreter"]
        REGS["u32 register words<br/>wide values in pairs, low first<br/>object refs are heap ids, 0 is null"]
        LOOP["Dispatch loop<br/>predecoded opcodes<br/>GC poll on backedges and invokes"]
        TARGETS["Resolved targets<br/>dex target or native target"]
    end

    DEX --> CLI
    JAR --> ZIP
    ZIP --> CLI
    RES --> ZIP
    CLI --> HDR
    ADD --> TABLES
    HDR --> TABLES
    TABLES --> CODE
    TABLES --> MUTF
    CODE --> INSNS
    INSNS --> CACHES
    INSNS --> TINY
    CACHES --> LOOP
    TINY --> LOOP
    REGS --> LOOP
    LOOP --> TARGETS
    TARGETS --> LOOP
```

### Invoke resolution

Resolution happens once per callsite and receiver class. A cache hit
checks receiver class identity and cache generation, then runs the
baked target. It does not repeat the name and signature lookup.

```mermaid
flowchart TB
    subgraph Kinds["Invoke kinds"]
        STATIC["invoke-static<br/>class init, then target"]
        DIRECT["invoke-direct<br/>constructors and private methods"]
        VIRTUAL["invoke-virtual<br/>receiver runtime class"]
        SUPER["invoke-super<br/>superclass implementation"]
        IFACE["invoke-interface<br/>interface dispatch, defaults"]
    end

    subgraph Resolve["First call at a site"]
        MISS["Cache miss"]
        WALK["Hierarchy walk<br/>superclasses and interfaces<br/>dex overrides win"]
        VALIDATE["Reference validation<br/>signature, static-ness<br/>receiver belongs to declaring class"]
        BAKE["Bake target into the site<br/>static cell, mono cell,<br/>callsite cache, mega cache"]
    end

    subgraph Targets["One target shape per kind"]
        DEX_T["DexTarget<br/>dex, code, proto, predecoded stream<br/>tiny plan when eligible"]
        NAT_T["NativeTarget<br/>one body, canonical identity<br/>expected args, receiver proof<br/>generation"]
    end

    subgraph Native["One native route"]
        REG["Registration, once<br/>declaring class, method<br/>signature, static-ness"]
        EXACT["Exact registered body<br/>bodies.rs table"]
        PKG["Package body<br/>lang, util, io, nio<br/>net, math, text, security"]
        CALL["NativeCall ABI<br/>vm, identity, arg words<br/>view target, receiver-exact proof"]
        FALL["Unimplemented identity<br/>reported, shared fallthrough<br/>defaults only where defined"]
    end

    STATIC --> MISS
    DIRECT --> MISS
    VIRTUAL --> MISS
    SUPER --> MISS
    IFACE --> MISS
    MISS --> WALK
    WALK --> VALIDATE
    VALIDATE --> BAKE
    BAKE --> DEX_T
    BAKE --> NAT_T
    REG --> EXACT
    REG --> PKG
    EXACT --> NAT_T
    PKG --> NAT_T
    NAT_T --> CALL
    CALL --> FALL
```

Native bodies live in their package modules. Collections keep native
`CollState` storage with bucket indices, while hashing and equality of
keys still go through guest `hashCode` and `equals`. Sorting runs guest
comparators through the same callback machinery as any other call.

### Runtime state

```mermaid
flowchart TB
    subgraph Heap["Heap and objects"]
        ARENA["Heap arena<br/>stable ObjectId per object"]
        FIELDS["Instance fields<br/>dense declared slots<br/>overflow storage, CollState"]
        ARRAYS["Arrays and strings<br/>typed array data<br/>interned strings stay identical"]
        CLASSES["Class registry<br/>interned class ids and names<br/>canonical Class objects"]
    end

    subgraph GC["Mark-sweep GC"]
        ROOTS["Roots<br/>statics, interned strings<br/>thread registers and stacks<br/>monitors, weak refs, natives"]
        MARK["Mark from roots<br/>reused mark buffers"]
        SWEEP["Sweep the arena<br/>weak refs clear, queues notified"]
    end

    subgraph Threads["Threads and monitors"]
        GIL["Guest threads on host threads<br/>serialized by the GIL"]
        ARENAS["Per-thread register arenas<br/>no fresh Vec per call"]
        MON["Re-entrant monitors<br/>hold count per thread<br/>wait releases, notify wakes"]
        BLOCK["Blocking calls release the GIL<br/>sleep, yield, wait, blocking IO<br/>state restored on reacquire"]
    end

    subgraph Reentry["Callbacks, exceptions, class init"]
        CB["Native to guest callbacks<br/>comparators, lambdas, equals<br/>hashCode, toString, iterators"]
        EXC["Exceptions<br/>Java exception object plus<br/>Result channel to nearest catch"]
        INIT["Class initialization<br/>exactly once, superclass first<br/>re-entry safe"]
    end

    ARENA --> FIELDS
    ARENA --> ARRAYS
    CLASSES --> ARENA
    ROOTS --> MARK
    MARK --> SWEEP
    SWEEP --> ARENA
    GIL --> ARENAS
    GIL --> MON
    MON --> BLOCK
    BLOCK --> GIL
    CB --> EXC
    INIT --> CB
    ARENAS --> ROOTS
    MON --> ROOTS
```

## Engineering Highlights

### 1. Monomorphic & Polymorphic Inline Caching
Virtual and interface invocations in object-oriented bytecode are traditionally bottlenecked by virtual method table lookups. dalvikvm embeds static and polymorphic inline caches directly into the predecoded instruction stream, resolving target methods on the first invocation and executing subsequent calls without repeating the name and signature lookup.

### 2. One Native Route & Zero-Copy Arrays
Every native method resolves once to a target carrying its one registered body. Invocation runs that body through a single ABI with no registry lookup, no route discovery, and no second fallback path, and array operations are performed through zero-copy memory slices.

### 3. Native Memory-Backed Collections
Core `java.util` data structures (`HashMap`, `TreeMap`, `LinkedHashMap`, `HashSet`, `TreeSet`, and `EnumSet`) are backed directly by native Rust collection state rather than simulated Dalvik heap objects. Bucket indices and incremental write-drift healing provide Java-compatible hashing with native hash table execution speeds.

### 4. Dense Instance Slot Indexing & In-Memory ZIP Cache
32-bit instance fields utilize dense slot storage to eliminate hash map lookups on field access. ZIP central directories of archives that contain dex (`.apk` files) are parsed once and cached in memory, and entry data is shared rather than copied per read across class loading and resource lookups.

## Quickstart

### Download (beta)

Prebuilt beta archives are attached to the prerelease on the
[GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases):
`dalvikvm-v0.1.0-beta.1-linux-x64.tar.gz`,
`dalvikvm-v0.1.0-beta.1-linux-arm64.tar.gz`, and
`dalvikvm-v0.1.0-beta.1-windows-x64.zip`, each with a matching
`.sha256` file. Verify the checksum before running the binary:

```bash
sha256sum -c dalvikvm-v0.1.0-beta.1-linux-x64.tar.gz.sha256
tar -xzf dalvikvm-v0.1.0-beta.1-linux-x64.tar.gz
./dalvikvm-v0.1.0-beta.1-linux-x64/dalvikvm --version
```

On Windows, compare `(Get-FileHash .\dalvikvm-v0.1.0-beta.1-windows-x64.zip).Hash`
against the contents of the `.sha256` file, then extract the zip and run
`dalvikvm.exe --version` from the extracted folder. A beta is a prerelease:
it is not marked as the latest stable release, and the known gaps below apply.

### Building from source

Ensure a modern Rust toolchain (1.89+) is installed:

```bash
cargo build --release
```

The compiled standalone executable will be located at `target/release/dalvikvm` (`dalvikvm.exe` on Windows).

### Running Bytecode

Execute the `main` entry point from a `.dex` file:

```bash
dalvikvm -cp classes.dex com.example.Main
```

An `.apk` works too, but only because of the dex inside it. Tools such as D8, R8, and apksigner run in dex form (`d8.dex`, `r8.dex`, `apksigner.dex`), and ECJ runs from `ecj.jar`, a jar container holding `classes.dex` plus the parser and message resources ECJ reads from the classpath. A normal Java `.jar` of JVM `.class` files will not run:

```bash
# Executing classes.dex directly out of an APK
dalvikvm -cp app.apk com.example.Main arg1 arg2

# ECJ from its jar container: classes.dex plus resources in one file
dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -version
```

Pass system properties directly to the runtime:

```bash
dalvikvm -Dcustom.property=value -cp classes.dex com.example.Main
```

Enable verbose class loading:

```bash
dalvikvm -verbose:class -cp classes.dex com.example.Main
```

### Command-Line Interface

The command line matches the original Android `dalvikvm` command where scripts depend on it, and says so plainly where it does not. Run `dalvikvm --help` for the same reference from the binary itself.

```text
dalvikvm [options] class [argument ...]
```

- `class` is a dotted name (`com.example.Main`) or a descriptor (`Lcom/example/Main;`). Its `public static void main(String[] args)` runs.
- Everything after the class name is passed to `main` unchanged, even if it starts with a dash. `--` stops option parsing explicitly.
- There is no `-jar` option, same as the original. Put the dex file (or an `.apk` containing `classes.dex`) on `-cp` and name the class.
- With no class, it prints `Class name required` and exits 1. Unknown options, a missing or empty `-cp` value, an empty `-Xbootclasspath:` value, a `-D` with no property name, a bad heap size, and an unknown or empty `-verbose:` tag are errors too, never silently ignored.

#### Options that do something

| Option | What it does |
| :--- | :--- |
| `-cp <path>`, `-classpath <path>` | Classpath: a `.dex` file, an archive containing dex (`.apk`, or a `.jar` packaged with `classes.dex`; its `.dex` entries load in name order), or a directory of `.dex` files. A normal `.jar` of JVM `.class` files does not run. Entries are separated by `:` (`;` on Windows). Default is `classes.dex`. |
| `-Xbootclasspath:<path>` | Extra dex loaded before the classpath, same entry rules. |
| `-D<name>=<value>` | Set a system property the program can read. `-D<name>` alone sets it to `true`. |
| `-Xmx<size>` | Heap limit, for example `-Xmx512m`. |
| `-Xms<size>` | Initial heap size. Parsed and validated, currently advisory. |
| `-Xss<size>` | Stack size, mapped to a call-depth limit (size in KiB, minimum depth 100). |
| `-verbose:<tags>` | Comma-separated tags. Only `class` is wired up (dex loading and invoke tracing). The other tags the original accepts (`gc`, `jit`, `jni`, `collector`, `compiler`, `deopt`, `dex`, `heap`, `interpreter`, `jdwp`, `monitor`, `oat`, `profiler`, `signals`, `startup`, `threads`, `verifier`) are accepted, print a notice that they are not implemented here, and produce no output. An unknown or empty tag is an error. |
| `-verbose` | Same as `-verbose:class,gc,jit,jni`. |
| `-showversion` | Print the version banner, then run the class. |
| `-version`, `--version` | Print rich version info (version, target, build, author, license, source) and exit. |
| `-help`, `--help`, `-h` | Print help and exit. |
| `--` | Stop option parsing; the next argument is the class. |

Sizes are a number with an optional `k`, `m`, or `g` suffix (`-Xmx512m`, `-Xmx1048576`). `-Xms` and `-Xmx` values must be a multiple of 1024, like the original.

#### dalvikvm's own options

These use the long `--` form so they can never collide with an original single-dash option:

| Option | What it does |
| :--- | :--- |
| `--profile` | Print runtime profile counters on exit: instructions, invocations, inline-cache hits, native calls, top opcodes. Same as `DALVIKVM_PROFILE=1`. |
| `--report-unimplemented` | Report each unimplemented native method as it is first hit, plus a counted summary on exit. Same as `DALVIKVM_REPORT_UNIMPLEMENTED=1`. |
| `--max-steps=<n>` | Abort guest execution after roughly `n` interpreter steps (checked every 1024 backward branches or invokes). Default is unlimited. For untrusted dex that might loop forever. |

The `DALVIKVM_PROFILE` and `DALVIKVM_REPORT_UNIMPLEMENTED` environment toggles parse boolean values: unset, `0`, `false`, `no`, and `off` are off; `1`, `true`, or a bare empty value are on. Two debug toggles follow the same rule: `DALVIKVM_PRINT_EX` prints guest exceptions as they propagate, and `DALVIKVM_DEBUG_NPE` prints diagnostics for null-pointer failures.

#### Accepted and ignored

Android launch scripts pass options for a JIT, oat files, and agents. This VM is an interpreter with none of those, so the following are accepted instead of breaking the script: `-Xint`, `-Xzygote`, `-ea`, `-da`, `-esa`, `-dsa`, `-Xrs`, `-Xnoquithandler`, `-Xcheckdexsum`, `-Xno-dex-file-fallback`, `-Xrelocate`, `-Xnorelocate`, `-Xdex2oat`, `-Xnodex2oat`, `-Xno-dex2oat`, `-Ximage-dex2oat`, `-Xnoimage-dex2oat`, `-Xno-image-dex2oat`, `-Xmethod-trace`, and anything starting with `-XX:`, `-Xgc:`, `-Xcheck:`, `-Xverify:`, `-Xdexopt:`, `-Xjniopts:`, `-Xusejit:`, `-Xjit`, `-Xcompiler:`, `-Xcompiler-option`, `-Ximage:`, `-Ximage-compiler-option`, `-Xpatchoat:`, `-Xplugin:`, `-Xexperimental:`, `-Xprofile:`, `-Xmethod-trace-file:`, `-Xmethod-trace-file-size:`, `-Xps-`, `-Xstacktracefile:`, `-Xjnitrace:`, `-Xbootclasspath-locations:`, `-Xrunjdwp:`, `-agentlib:`, `-agentpath:`, or `-javaagent:`.

Options that already match this VM (interpreter-only, no oat files, assertions off, dex checksum always verified) are silent. Options that request something this VM does not do (assertions on with `-ea`/`-esa`, agents, JDWP, bytecode verification, JNI tracing, method tracing, GC tuning, `-XX:` tuning) print a one-line `dalvikvm: notice:` message naming what will not happen, and the program still runs. Nothing semantic is dropped silently.

Anything else starting with a dash is `Unknown argument: <option>` and exit 1. That is deliberate: a typo should fail loudly, not run with different settings than asked.

#### Version output

`--version` prints this project's own rich identity, clang-style. `-version` and `-showversion` print the same banner. The version comes from `Cargo.toml`, the single source the release scripts check:

```text
dalvikvm 0.1.0-beta.1 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-13, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
```

Target, build date, rustc version, and profile describe the binary you actually have, so a bug report with `--version` output says exactly what was running.

#### Identity seen by programs

Programs sometimes check who they are running on. `java.vm.name` is `Dalvik` and `java.vm.version` is `2.1.0`, kept so programs that branch on them keep working. The vendor properties (`java.vm.vendor`, `java.vendor`, `java.specification.vendor`) say `Farhan Ali`, because that is who wrote this VM.

## Use as a Library

The same engine is exposed as a Rust library crate: DEX parsing (`dalvikvm::dex`), the virtual machine (`dalvikvm::vm`), and the interpreter (`dalvikvm::interp`). A program can parse dex bytes, load them into a `Vm`, and execute methods directly - the dex never has to exist as a file:

```rust
let bytes = dexbuild::build_example_dex();
let dex = common::parse_dex("embed_dex", &bytes, "the hand-built dex did not parse");

let mut vm = common::vm_with_dex(&dex);

let (proto, code) =
    common::find_direct_method_or_exit("embed_dex", &dex, dexbuild::CLASS_DESC, "main");
let args_array_id = common::alloc_string_array(&mut vm, Vec::new());
common::initialize_class_or_exit("embed_dex", &mut vm, dexbuild::CLASS_DESC);
execute_method(&mut vm, &dex, dexbuild::CLASS_DESC, "main", &proto, &code, &[args_array_id])?;
```

(`common` and `dexbuild` above are the example helpers in `examples/shared/`; `execute_method` is `dalvikvm::interp::execute_method`.)

The `examples/` directory shows the API end to end:

- `inspect_dex` - print a dex file's structure (classes, methods, strings): `cargo run --release --example inspect_dex -- <file.dex>`
- `run_dex` - run a dex file's `main` method with command-line arguments: `cargo run --release --example run_dex -- <file.dex> <ClassName> [args...]`
- `embed_dex` - build a tiny dex in Rust code and run it, no dex file involved: `cargo run --release --example embed_dex`
- `invoke_method` - call methods on a code-built dex from Rust, read `int` and `String` results back, and see Java exceptions surface as Rust errors: `cargo run --release --example invoke_method`

## JDK Parity & Verification

dalvikvm maintains rigorous behavioral fidelity against the OpenJDK. The test suite includes 426 automated tests consisting of unit assertions, integration flows, security regression suites, and 69 end-to-end behavioral test programs that diff dalvikvm standard output directly against reference executions from the OpenJDK:

```bash
cargo test --release --tests
```

Test categories verified against reference JDK output include:
- Arbitrary-precision mathematics (`BigInteger`, `BigDecimal`, `MathContext`)
- Cryptographic ciphers, hashes, and secure random number generators
- Concurrency, monitors, latches, and atomic primitives
- Dynamic reflection, array instantiation, and type widening
- Java 8 stream pipelines, reductions, and collectors
- Modern NIO paths, byte buffers, and file system operations
- Regular expressions, boundary matching, and replacement expansions
- Text formatting, number patterns, and daylight saving time calculations

For a complete breakdown of implemented classes and framework methods, see [COMPATIBILITY.md](COMPATIBILITY.md).

## Benchmarks

Measured figures, not estimates. One real Android app build, same input everywhere, each step timed separately with every tool (ECJ, D8, apksigner) running under dalvikvm. Medians of 2 controlled runs, 2026-12-13, dex output byte-identical on every run:

| Step | Windows x64 | LDPlayer (emulator) | Phone (Termux, ARM) |
| :--- | :--- | :--- | :--- |
| ECJ compile | 5.844s | 5.509s | 14.789s |
| D8 dex | 31.422s | 37.199s | 69.533s |
| apksigner sign | 0.375s | 0.378s | 0.593s |

For reference, the original Android runtime (ART, with JIT and multiple cores) on the same emulator build: ECJ 8.169s, D8 29.230s, sign 0.337s, each step separately. dalvikvm is a single-threaded interpreter with no JIT, so D8 is still behind ART, and on a phone ART pulls much further ahead. ECJ already beats ART on the emulator. The phone numbers had high run-to-run variance under load, treat them as indicative.

The release binary is about 7.1 MB, and `dalvikvm -version` starts in ~6 ms (median of 5 runs).

## Limitations

- Dex only. JVM `.class` bytecode does not run, so a normal Java `.jar` will not work. Convert it to dex first (for example with D8), or use a JVM.

- Regular expression backreferences and lookarounds are not supported; the regex engine is a finite-automaton implementation.
- `HashMap` iteration order is insertion order, which can differ from OpenJDK's order; the Java specification does not specify an iteration order for `HashMap`.
- JDK breadth is thin outside the tested programs. Unimplemented native methods fail by name (see `--report-unimplemented`). ECJ, D8, R8, and apksigner work on the workloads above; that is not a promise that every tool or every input works.
- Single-threaded interpreter, no JIT, headless only. Cryptography coverage is narrower than a full JDK.
- Performance is not fixed yet. In the latest gate on a quiet Linux VM (release profile, medians, each step timed separately), ECJ took 2.868s against 2.931s for the previous main, D8 took 21.747s against 21.691s (inside run-to-run spread, no proven loss), and apksigner sign was flat at 0.127s. R8 on the full app took about 88s at `-Xmx96m`; R8 does whole-program shrinking and optimization, and this interpreter has no JIT, so it stays far behind a host JVM there. Closing the remaining speed gap is the main blocker for a stable release.

## Author

Farhan Ali ([@farhaanaliii](https://github.com/farhaanaliii)) - i.farhanali.dev@gmail.com

## License

This project is licensed under the GNU General Public License v3.0 (GPL-3.0). See [LICENSE](LICENSE) for details.
