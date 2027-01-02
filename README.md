<div align="center">

# dalvikvm

Run Dalvik dex anywhere. No Android, no JDK, no emulator.

A single Rust binary that executes dex bytecode on Windows and Linux, runs dex-packaged tools such as ECJ, D8, R8, and apksigner as plain dex programs, and embeds into Rust programs that need to execute dex. This is a beta: expect rough edges, and read the known gaps below before relying on it.

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.89%2B-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux-lightgrey.svg)](#)
[![Spec](https://img.shields.io/badge/spec-DEX%20035%20%7C%20037%20%7C%20038%20%7C%20039-brightgreen.svg)](#)
[![Tests](https://img.shields.io/badge/tests-684%20passed%20%7C%200%20failed-success.svg)](#)
[![Version](https://img.shields.io/badge/version-0.2.0--beta.1-blue.svg)](#)

</div>

> [!IMPORTANT]
> dalvikvm is an independent, clean-room reimplementation written from scratch in Rust. It is not affiliated with, endorsed by, or sponsored by Google LLC or the Android Open Source Project. Android, Dalvik, and ART are trademarks of Google LLC, used here only to describe compatibility. No Google or Android Open Source Project source code is included in this repository. See [NOTICE](NOTICE) for details.

Install on Windows, in PowerShell:

```powershell
irm https://farhaanaliii.github.io/dalvikvm/install.ps1 | iex
```

Install on Linux x86_64 and arm64:

```bash
curl -LsSf https://farhaanaliii.github.io/dalvikvm/install.sh | sh
```

Then run dex:

```bash
dalvikvm -cp classes.dex com.example.Main
dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

**Website and docs:** [Install](docs/install.md) ·
[First run](docs/first-run.md) · [Classpath](docs/classpath.md) ·
[Examples](docs/examples.md) · [Embedding in Rust](docs/embedding.md) ·
[IR builder](docs/ir-builder.md) · [Compatibility](docs/compatibility.md) ·
[Canonical IR spec](docs/ir-spec.md). The same markdown in `docs/`
builds the website with `python3 website/build.py`.

That is the whole pitch: dex is a portable bytecode format, so run it like one. On a desktop, in CI, in Termux on a phone, or embedded in your own Rust program. No JVM install, no Android SDK, no emulator image.

## Overview

dalvikvm is an independent Dalvik execution engine written from scratch in Rust. It parses DEX directly, executes 16-bit register bytecode in an interpreter (no JIT), and implements the Java class-library surface it supports as native Rust code.

> [!NOTE]
> dalvikvm is a headless bytecode execution engine built for developer tooling, command-line binaries, backend utilities, and test harnesses. It executes Dalvik dex via standard entry points. A `.jar` or `.apk` on the classpath is only a container: the `.dex` and `.smali` entries inside it are what load and run. A normal Java `.jar` full of JVM `.class` files does not run here, that still needs a JVM. It is not an interactive Android OS GUI emulator or display server.

| Characteristic | dalvikvm |
| :--- | :--- |
| Runtime | Standalone single binary, about 7.1 MB measured |
| Startup | About 6 ms for `-version`, median of 5 runs |
| Host | Windows and Linux, no JDK or Android install |
| Execution | Register interpreter, no JIT, guest threads serialized by a global lock |
| Class library | Implemented as native Rust code, coverage is partial, see [COMPATIBILITY.md](COMPATIBILITY.md) |

## Real-World Showcases

The large workloads dalvikvm is tested against are dex-packaged developer tools: ECJ, D8, R8, apksigner, and manifest-merger. The exact versions tested, what was proven, and the limits for each are in the [supported tools matrix](COMPATIBILITY.md#supported-tools). ECJ compiles Java, D8 dexes classes, R8 shrinks and optimizes with a keep rule, and apksigner signs and verifies APKs. A full Android app build was proven end to end: ECJ compiled 383 classes, D8 and R8 each produced a dex, and both APKs signed and verified (v1, v2, and v3). The R8 full-app dex is valid but not byte-identical to the host JVM output; shrinking and renaming decisions differ (610 classes against 617 on the host). Manifest-merger 32.5.3 merges manifests with output byte-identical to the JVM oracle on the tested inputs. Other tools, and other versions of these tools, may still hit unimplemented natives and fail by name.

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

Why a jar here, when D8 and R8 above are bare dex? A jar is a zip container, and this one carries two things together: `classes.dex`, the code dalvikvm runs, and ECJ's parser tables and message bundles, which ECJ reads as classpath resources at runtime. Resource lookup finds them inside the same jar, so one file is enough. A bare `.dex` is code only, resources are stripped out during dexing, so a bare `ecj.dex` needs its resources directory next to it on the classpath or it fails. D8 and R8 need no such thing: their main path reads no classpath resources, so bare `d8.dex` and `r8.dex` are the normal form. A normal JVM `.jar` of `.class` files will not run; a jar or apk only works when it contains `.dex` or `.smali` entries, because those entries are what run.

### Tested libraries

Real libraries have also been dexed and run against a JVM oracle. Proven means the workload below, not the whole library:

- **ZXing core 3.5.3**: QR, Code128, Code39, EAN13, DataMatrix, PDF417 and Aztec encode and decode, output identical to the JVM. Raw pixels only. No BufferedImage, AWT, camera or Android paths.
- **Gson 2.11**: nested objects, SerializedName, transient fields, enums, nulls, generics and Unsafe allocation. Values exact. Field order differs: dex sorted order against JVM declaration order.
- **OkHttp**: HTTP, TLS and async calls, with SAN and hostname verification. Wrong-host and self-signed certificates are rejected.
- **Guava 33.4.8**: collections, cache and concurrency workloads, output identical to the JVM.
- **Jsoup 1.24.1**: HTML parsing, selectors and cleaning, output identical to the JVM.
- **Protobuf, Moshi, Kotlin coroutines**: integrated, with behavior fixtures covering the surface those libraries needed (calendar and date formatting, reflection and generic method types, TreeMap and map dispatch, LockSupport permits and scheduled executors). That is fixture scope, not a promise that every API in those libraries works.

One known gap from the Guava work: the atomic field updater does not check caller access to a private field of another guest class. That is a guest-visible access check gap, not a host escape.

## Architecture

dalvikvm is a register interpreter with no JIT, no host JVM, and no
Android runtime. Dex is parsed once, methods are predecoded with
their caches baked in, and execution runs against native Rust state
for the class library.

Input frontends: dex and smali both lower to the same canonical
IR (`dalvikvm::ir::Program`, built from `ClassDef` and
`MethodDef` structs) and execute through one interpreter.
Embedders can also build that IR directly with
`dalvikvm::ir::ProgramBuilder`, or embed smali source with the
`dalvikvm::smali!` macro; see Use as a Library. Unsupported
smali directives and mnemonics fail by name instead of
pretending to run. There is no dex writer and no smali writer;
this VM reads and executes, it does not emit bytecode or smali
text. The IR shape is specified in
[docs/ir-spec](docs/ir-spec/README.md).

### Execution pipeline

```mermaid
flowchart LR
    CP["Classpath<br/>.dex/.smali, jar/apk, directory"] --> Load["Classpath loader<br/>ZIP directory cache"]
    Load --> Dex["DexFile<br/>parsed tables (crates/dalvikvm-dex)"]
    Load --> Reg["Class registry<br/>interned class ids"]
    Dex --> Pre["Predecode<br/>PredecodedCode (crates/dalvikvm-ir)"]
    Pre --> Cache["Baked caches<br/>callsite, type, alloc, field"]
    Cache --> Interp["Register interpreter<br/>(src/interp)"]
    Reg --> Interp
    Interp --> DexM["Dex method<br/>register frame"]
    Interp --> Target["Resolved native target<br/>body plus proof"]
    Target --> Body["Native Rust body<br/>one NativeCall ABI"]
    Body -. "callbacks: comparators,<br/>lambdas, toString" .-> Interp
    DexM -. "nested invokes" .-> Interp
    Interp --> Exc["Class init and<br/>exception handling"]
```

- Parsing validates the dex tables up front, so malformed input
  fails at load time instead of inside the interpreter.
- Predecoding happens once per method. First execution resolves and
  bakes targets into the instruction stream; later executions reuse
  them.
- Native bodies can call back into dex code, so the interpreter and
  the class library re-enter each other several levels deep.

### Runtime internals

```mermaid
flowchart LR
    Invoke["Invoke site"] --> Check{"Receiver class<br/>matches cache?"}
    Check -- "hit" --> Run["Baked target<br/>dex, tiny plan, or native"]
    Check -- "miss" --> Resolve["Resolve once<br/>declaring identity"]
    Resolve --> Register["Native registration<br/>exactly one body"]
    Register --> Call["NativeCall<br/>no registry lookup"]
    Resolve --> Run
    Run --> Heap["Heap arena<br/>stable object ids"]
    Call --> Heap
    Heap --> Fields["Declared slots and<br/>native collection state"]
    Heap --> GC["Mark-sweep GC<br/>statics, strings, stacks, monitors"]
    Threads["Guest threads<br/>real host threads"] --> Gil["Global interpreter lock<br/>monitors, wait and notify"]
    Gil --> Invoke
    Gil -. "released while blocking,<br/>reacquired on wake" .-> Threads
```

- A cached invoke hit checks the receiver class and cache generation,
  then runs the baked target. It does not allocate, hash, or compare
  name and signature strings.
- Native methods have one route: resolution picks the declaring
  identity, registration maps it to one body, and invocation runs
  that body directly. There is no direct-versus-generic split and no
  fallback path.
- Objects keep stable ids for their whole life, which identity
  operations depend on. Field storage is dense declared slots, with
  native state behind the collection classes.
- Guest threads run on real host threads but execute under the
  global interpreter lock. Sleeping, waiting, and blocking I/O
  release it and reacquire it before touching VM state again.

## Engineering Highlights

### 1. Monomorphic & Polymorphic Inline Caching
Virtual and interface invocations in object-oriented bytecode are traditionally bottlenecked by virtual method table lookups. dalvikvm embeds static and polymorphic inline caches directly into the predecoded instruction stream, resolving target methods on the first invocation and executing subsequent calls without repeating the name and signature lookup.

### 2. One Native Route & Zero-Copy Arrays
Every native method resolves once to a target carrying its one registered body. Invocation runs that body through a single ABI with no registry lookup, no route discovery, and no second fallback path, and array operations work on memory slices where the semantics allow it.

### 3. Native Memory-Backed Collections
Core `java.util` data structures (`HashMap`, `TreeMap`, `LinkedHashMap`, `HashSet`, `TreeSet`, and `EnumSet`) are backed directly by native Rust collection state rather than simulated Dalvik heap objects. Bucket indices are maintained on write so lookups stay indexed instead of scanning.

### 4. Dense Instance Slot Indexing & In-Memory ZIP Cache
32-bit instance fields utilize dense slot storage to eliminate hash map lookups on field access. ZIP central directories of archives that contain dex (`.apk` files) are parsed once and cached in memory, and entry data is shared rather than copied per read across class loading and resource lookups.

## Quickstart

Install commands are at the top of this README. Manual downloads:

Prebuilt beta archives are attached to the prerelease on the
[GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases):
`dalvikvm-v0.2.0-beta.1-linux-x64.tar.gz`,
`dalvikvm-v0.2.0-beta.1-linux-arm64.tar.gz`, and
`dalvikvm-v0.2.0-beta.1-windows-x64.zip`, each with a matching
`.sha256` file. Verify the checksum before running the binary:

```bash
sha256sum -c dalvikvm-v0.2.0-beta.1-linux-x64.tar.gz.sha256
tar -xzf dalvikvm-v0.2.0-beta.1-linux-x64.tar.gz
./dalvikvm-v0.2.0-beta.1-linux-x64/dalvikvm --version
```

On Windows, compare `(Get-FileHash .\dalvikvm-v0.2.0-beta.1-windows-x64.zip).Hash`
against the contents of the `.sha256` file, then extract the zip and run
`dalvikvm.exe --version` from the extracted folder. A beta is a prerelease:
it is not marked as the latest stable release, and the known gaps below apply.

### Building from source

Ensure a modern Rust toolchain (1.89+) is installed:

```bash
cargo build --release -p dalvikvm-cli
```

The compiled standalone executable will be located at `target/release/dalvikvm` (`dalvikvm.exe` on Windows).

### Running Bytecode

Execute the `main` entry point from a `.dex` file:

```bash
dalvikvm -cp classes.dex com.example.Main
```

An `.apk` works too, but only because of the dex or smali entries inside it. Tools such as D8, R8, and apksigner run in dex form (`d8.dex`, `r8.dex`, `apksigner.dex`), and ECJ runs from `ecj.jar`, a jar container holding `classes.dex` plus the parser and message resources ECJ reads from the classpath. A normal Java `.jar` of JVM `.class` files will not run:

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
- There is no `-jar` option, same as the original. Put the dex or smali file (or an archive containing `.dex` or `.smali` entries) on `-cp` and name the class.
- A `.smali` file on `-cp` runs through the smali frontend; a `.smali` class argument and `.class` or `.java` classpath entries fail by name with usage and exit 1. See Architecture.
- Classpath entries can mix: single `.dex` and `.smali` files, archives, and directories in one `-cp` list. A directory loads its top-level `.dex` and `.smali` files only (no recursion, hidden files included, extension match case-insensitive) in sorted file-name order. An archive loads its `.dex` and `.smali` entries at any path in sorted entry-name order, extension match case-insensitive; nested archives are ignored. An empty directory loads nothing and the run then fails naming the missing main class; an archive with no loadable entries fails with `No .dex or .smali files found inside archive`. One `.smali` file may define several classes in sequence, a local extension beyond standard one-class-per-file smali. A duplicate class inside one file fails by name; when separate loaded units define the same class, the first in load order wins.
- Loading caps are policy limits that stop whole inputs being slurped into memory, not format limits: at most 100,000 entries in one archive, 1,024 loaded dex/smali units and 512 MiB of loaded bytes across bootclasspath and classpath together, and 256 MiB per loaded file or entry. Over-cap inputs fail by name with the path and limit. Smali classes also carry a measured materialization charge (about 0.87 KiB per class) against the same amplification shape as dex, 32x loaded bytes plus 16 MiB, shared across bootclasspath and classpath so splitting classes across files cannot dodge it; over-budget inputs fail by name with the file or archive entry and the budget.
- Smali honesty: try/catch ranges, class, field, method, and parameter annotations, parameter names, payloads referenced by an instruction, and debug info (`.line`, `.local` including restart ranges and generic signatures, `.prologue`, and `.epilogue`) lower into the same IR as dex. Dex parameter annotations read into the same aligned IR home; parameter annotations reach reflection through `Method.getParameterAnnotations` and `Constructor.getParameterAnnotations`. Static field initial values and method handle and method type annotation values have typed IR homes from both frontends. `const-method-handle`, `const-method-type`, `invoke-polymorphic`, and `invoke-custom` run, including bootstrap call sites and `LambdaMetafactory` sites with captured arguments; unsupported shapes fail by name.
- With no class, it prints `Class name required` and exits 1. Unknown options, a missing or empty `-cp` value, an empty `-Xbootclasspath:` value, a `-D` with no property name, a bad heap size, and an unknown or empty `-verbose:` tag are errors too, never silently ignored.

#### Options that do something

| Option | What it does |
| :--- | :--- |
| `-cp <path>`, `-classpath <path>` | Classpath: `.dex` and `.smali` files, archives containing `.dex` or `.smali` entries (`.apk`, or a `.jar` packaged with `classes.dex`), or directories of `.dex` and `.smali` files; see the input rules above. A normal `.jar` of JVM `.class` files does not run. Entries are separated by `:` (`;` on Windows). Default is `classes.dex`. |
| `-Xbootclasspath:<path>` | Extra dex and smali loaded before the classpath, same entry rules and shared caps. |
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
| `--sandbox` | Deny guest file, network, process, environment, and unclassified native access. A denied call or exceeded quota is a named sandbox trap the guest cannot catch, exit 1. In-process policy, not OS isolation. |
| `--sandbox-fuel=<n>`, `--sandbox-deadline-ms=<n>`, `--sandbox-heap=<size>`, `--sandbox-stack=<n>`, `--sandbox-output=<n>` | Sandbox quotas: interpreter steps, wall clock, heap, call depth, printed output bytes. Each implies `--sandbox`. |
| `--sandbox-max-file-opens=<n>`, `--sandbox-max-socket-opens=<n>`, `--sandbox-max-threads=<n>`, `--sandbox-max-native-calls=<n>` | Sandbox host quotas, counted over the whole run. Each implies `--sandbox`. |
| `--sandbox-allow-root=<path>`, `--sandbox-allow-host=<host[:port]>`, `--sandbox-allow-env=<name>`, `--sandbox-allow-native=<class.method>` | Scoped sandbox allows, repeatable. Roots are symlink-resolved; a path outside every root traps. `class.*` allows a whole native class. |
| `--sandbox-stats` | Print sandbox counters (native calls, denied, traps, output, opens, threads, fuel) on exit; with `--sandbox-isolate` also print the isolation line naming the Landlock, seccomp, uid, job, and namespace mechanisms that actually applied, and the layers a platform cannot enforce. |
| `--sandbox-isolate` | Process sandbox: run the guest in a disposable worker process under a broker, with the in-process policy still enforced inside. Scrubbed environment (only `--sandbox-allow-env` names pass), empty working directory, closed stdin, own process group, OS limits below, broker output cap (policy output quota or 16 MiB) and deadline kill of the whole group, including blocking natives. On Linux the worker also gets Landlock path/TCP rules (classpath read-only, allow roots read/write, TCP bind denied, connect denied or port-scoped), a seccomp syscall allowlist (default EPERM, clone threads-only, socket syscalls only with an allowed network), and best-effort user/mount/net/pid/uts/ipc namespaces with `/proc` and `/sys` masked; each mechanism is named as applied or unavailable in the `--sandbox-stats` isolation line. macOS gets the Unix-basic worker (process, limits, env scrub, in-process policy) with those mechanisms reported unavailable. Windows gets a Job Object worker: the broker assigns the suspended worker to a job before it runs, with one active process (no child processes), CPU user-time and committed-memory limits, and kill-on-job-close so the worker dies with the broker; only the worker handles are inherited, the environment is scrubbed (allow-env names plus `SystemRoot`, which the guest env policy still gates), and the empty working directory carries an owner-only DACL. File and network restriction on Windows is the in-process policy only, and per-file-size and open-file OS limits do not exist there; the isolation line names each as `unavailable-windows` instead of claiming them. Implies `--sandbox`. Other platforms fail by name; there is no silent in-process fallback. |
| `--sandbox-limit-memory=<size>`, `--sandbox-limit-cpu-seconds=<n>`, `--sandbox-limit-file-size=<size>`, `--sandbox-limit-open-files=<n>` | Worker OS limits: memory (default 2g; address space on Unix, committed memory in the Windows job), CPU seconds (default 120; user time in the Windows job), per-file size (default 64m, unavailable on Windows and named there), open files (default 256, unavailable on Windows and named there); core dumps off on Unix. Each implies `--sandbox-isolate`. |
| `--threads <n>`, `--threads=<n>` | Worker threads for parsing class definitions in large dex files (512 or more classes; smaller dex always parses sequentially). `n` is 1 to 64 and is honored exactly, including above the core count; 1 is fully sequential. Default is automatic: OS cores capped at 4. `DALVIKVM_THREADS=<n>` sets the same value and `--threads` wins over it. Invalid values fail before execution, never silently. More threads use more CPU and can cut load wall time on large dex; memory stays roughly flat. If the OS refuses a worker spawn under resource pressure, that share parses sequentially instead of failing. Class order and errors are identical at every count. |

`DALVIKVM_THREADS=<n>` (1 to 64) sets the class-definition parse worker count when `--threads` is absent; see the option table above. The `DALVIKVM_PROFILE` and `DALVIKVM_REPORT_UNIMPLEMENTED` environment toggles parse boolean values: unset, `0`, `false`, `no`, and `off` are off; `1`, `true`, or a bare empty value are on. Two debug toggles follow the same rule: `DALVIKVM_PRINT_EX` prints guest exceptions as they propagate, and `DALVIKVM_DEBUG_NPE` prints diagnostics for null-pointer failures.

#### Sandbox warning

> [!WARNING]
> The sandbox is beta and is NOT guaranteed secure. It has had no security audit, and escapes may exist. Do not rely on it as the only protection for hostile or untrusted code. For hostile code, use an OS container, a VM, or a low-privilege user account, with the sandbox as one extra layer at most.
>
> The in-process sandbox (`--sandbox`) is policy inside the VM, not OS isolation: a bug in a native body is an escape. The process sandbox (`--sandbox-isolate`) runs a disposable worker as the same user. On Linux it adds Landlock, a seccomp allowlist and best-effort namespaces, which may be unavailable on the host, so check the `--sandbox-stats` isolation line. macOS gets the Unix-basic worker only. Windows gets Job Object limits only (one process, CPU and memory caps, kill on broker death); file and network deny there is in-process only, not OS-enforced, and per-file-size and open-file OS limits are `unavailable-windows`. See [SECURITY.md](SECURITY.md).

#### Accepted and ignored

Android launch scripts pass options for a JIT, oat files, and agents. This VM is an interpreter with none of those, so the following are accepted instead of breaking the script: `-Xint`, `-Xzygote`, `-ea`, `-da`, `-esa`, `-dsa`, `-Xrs`, `-Xnoquithandler`, `-Xcheckdexsum`, `-Xno-dex-file-fallback`, `-Xrelocate`, `-Xnorelocate`, `-Xdex2oat`, `-Xnodex2oat`, `-Xno-dex2oat`, `-Ximage-dex2oat`, `-Xnoimage-dex2oat`, `-Xno-image-dex2oat`, `-Xmethod-trace`, and anything starting with `-XX:`, `-Xgc:`, `-Xcheck:`, `-Xverify:`, `-Xdexopt:`, `-Xjniopts:`, `-Xusejit:`, `-Xjit`, `-Xcompiler:`, `-Xcompiler-option`, `-Ximage:`, `-Ximage-compiler-option`, `-Xpatchoat:`, `-Xplugin:`, `-Xexperimental:`, `-Xprofile:`, `-Xmethod-trace-file:`, `-Xmethod-trace-file-size:`, `-Xps-`, `-Xstacktracefile:`, `-Xjnitrace:`, `-Xbootclasspath-locations:`, `-Xrunjdwp:`, `-agentlib:`, `-agentpath:`, or `-javaagent:`.

Options that already match this VM (interpreter-only, no oat files, assertions off, dex checksum always verified) are silent. Options that request something this VM does not do (assertions on with `-ea`/`-esa`, agents, JDWP, bytecode verification, JNI tracing, method tracing, GC tuning, `-XX:` tuning) print a one-line `dalvikvm: notice:` message naming what will not happen, and the program still runs. Nothing semantic is dropped silently.

Anything else starting with a dash is `Unknown argument: <option>` and exit 1. That is deliberate: a typo should fail loudly, not run with different settings than asked.

#### Version output

`--version` prints this project's own rich identity, clang-style. `-version` and `-showversion` print the same banner. The version comes from `Cargo.toml`, the single source the release scripts check:

```text
dalvikvm 0.2.0-beta.1 (independent Dalvik VM in Rust)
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

The same engine is exposed as a Rust library. The supported embedding API is the narrow facade at the crate root: `Vm::builder()` (dex, properties, heap/stack limits, execution budget, captured stdout, sandbox limits), `Vm::run_main`, and `Vm::call_static` through the narrow `dalvikvm::Value` type (primitives, `String`, and `Null`; no heap ids cross the boundary), plus `dalvikvm::dex` to parse and inspect dex and `dalvikvm::ir` to build programs directly. Guest exceptions and host traps (sandbox, budget, shutdown) come back as distinct typed errors, never panics. A program can parse dex bytes, load them into a boxed `Vm`, and execute methods directly - the dex never has to exist as a file. The `embed_dex` and `invoke_method` examples below show that end to end, and [Embedding in Rust](docs/embedding.md) is the full guide.

Under the facade the code is five workspace crates versioned in lockstep, none published to crates.io (`publish = false` in every manifest): `dalvikvm-ir` (canonical IR, builder, predecode, no dependencies), `dalvikvm-dex` (parsed dex model and frontend, depends on the IR crate), `dalvikvm-smali` (smali frontend, depends on the IR crate), `dalvikvm` itself (runtime, native class library, sandbox; re-exports the frontends), and `dalvikvm-cli` (the command line binary, depends on `dalvikvm`). Depend on the top crate by git revision, pinned to the revision you tested; the split is for build and boundary clarity, not a separate release train, and a packaged `.crate` of the root alone is not a supported route because the path dependencies live beside it in the workspace.

Cargo features: `default = ["smali"]`. The binary is the separate `dalvikvm-cli` package (`cargo build --release -p dalvikvm-cli`); it enables `smali` because the CLI loads `.smali` classpath entries. An embedder who only runs dex or IR can set `default-features = false` and get the runtime without the smali crate; add `features = ["smali"]` back if guest code arrives as smali text.

Smali source can be embedded the same way. `dalvikvm::smali!` takes a string literal and expands only to `dalvikvm::parse_smali`, so it uses the same smali frontend, canonical IR, Program validation, and `smali line N:` errors, with no second parser and no writer:

```rust
let dex = dalvikvm::smali!(".class public LHello;\n.super Ljava/lang/Object;\n")?;
```

Programs can also be built without any frontend. `dalvikvm::ir::ProgramBuilder` builds the same canonical `Program` the dex and smali frontends emit, and the `Program`, `ClassDef`, and `MethodDef` structs can be filled in directly when tables already exist in that shape. `DexFile::from_program` turns either into a runnable dex image in memory. There is still no dex writer: nothing here emits a `.dex` file.

The `examples/` directory shows the API end to end, smallest first. The first seven need no file and no arguments; each one is standalone, carries its whole run sequence, and states its expected output at the top. Pick by what you already have: smali text, a program to generate from Rust, tables in IR shape, dex bytes, or a dex file.

- `smali_hello` - tiny first example, embed smali source with `smali!` and run its `main`, prints `hello`: `cargo run --example smali_hello`
- `hello_builder` - build a Hello program with the fluent IR builder (`dalvikvm::ir::ProgramBuilder`), no dex file and no smali, run it through `DexFile::from_program`, prints `Hello, world!`: `cargo run --example hello_builder`
- `hello_structs` - advanced, the same Hello from the IR structs directly (`Program`, `ClassDef`, `MethodDef`, hand-interned tables), for embedders who already hold tables in that shape, prints `hello`: `cargo run --example hello_structs`
- `hello_raw` - advanced, the same Hello emitted by frozen IR opcode number through `method.raw(...)`, prints `hello from raw opcodes`: `cargo run --example hello_raw`
- `embed_dex` - advanced, build a tiny dex in Rust code and run it, no dex file involved: `cargo run --example embed_dex`
- `invoke_method` - advanced, call methods on a code-built dex from Rust, read `int` and `String` results back, and see Java exceptions surface as Rust errors: `cargo run --example invoke_method`
- `sandbox_limits` - run untrusted guest code under deny-host sandbox limits (fuel, deadline, output, captured stdout) and see a loop and a host file read stop as distinct typed traps: `cargo run --example sandbox_limits`
- `inspect_dex` - print a dex file's structure (classes, methods, strings), using the dex this repository ships: `cargo run --example inspect_dex -- tests/fixtures/ir/Hello.dex`
- `run_dex` - run a dex file's `main` method with command-line arguments, using the same shipped dex, prints `hello`: `cargo run --example run_dex -- tests/fixtures/ir/Hello.dex Hello`

## Testing

Behavior fixtures diff dalvikvm output against a real JDK, byte for byte. That is proof for the covered programs, not full JDK parity. The suite has 684 tests, including 126 behavior fixtures, unit and integration tests, and hostile-input security regression suites:

```bash
cargo test --workspace --release --tests
```

Fixture coverage includes:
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

- Unsupported smali directives and mnemonics fail by name, several classes per file is a local extension, and parameter annotations reach reflection through `Method.getParameterAnnotations` and `Constructor.getParameterAnnotations` (see Command-Line Interface). JVM `.class` bytecode does not run either, so a normal Java `.jar` will not work. Convert it to dex first (for example with D8), or use a JVM.

- Regular expression backreferences and lookarounds are not supported; the regex engine is a finite-automaton implementation.
- `HashMap` iteration order is insertion order, which can differ from OpenJDK's order; the Java specification does not specify an iteration order for `HashMap`.
- JDK breadth is thin outside the tested programs. Unimplemented native methods fail by name (see `--report-unimplemented`). ECJ, D8, R8, and apksigner work on the workloads above; that is not a promise that every tool or every input works.
- Single-threaded interpreter, no JIT, headless only. Cryptography coverage is narrower than a full JDK.
- Performance is not fixed yet. In the latest gate on a quiet Linux VM (release profile, interleaved pairs, each step timed separately), ECJ took 3.107s, D8 took 22.571s, and apksigner sign took 0.141s. R8 on the full app took about 88s at `-Xmx96m`. This interpreter has no JIT and guest threads run one at a time, so whole-program tools stay far behind a host JVM or ART there.
- XML support covers DOM, SAX, and identity serialization. XPath, XSLT stylesheet compilation, DTD and Schema validation, and XInclude are not implemented and fail visibly. External entities are never fetched.
- Cryptography is narrow: AES ECB/CBC, HMAC, and RSA PKCS#1 v1.5. No GCM, ECDSA, or PSS. See [COMPATIBILITY.md](COMPATIBILITY.md) for the exact surface.

## Author

Farhan Ali ([@farhaanaliii](https://github.com/farhaanaliii)) - i.farhanali.dev@gmail.com

## License

This project is licensed under the GNU General Public License v3.0 (GPL-3.0). See [LICENSE](LICENSE) for details.
