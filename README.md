<div align="center">

# dalvikvm

An independent, high-performance Dalvik Virtual Machine runtime implemented from scratch in Rust.
Execute Android `classes.dex`, `.apk`, and `.jar` binaries directly on bare metal with zero dependencies on Java or Android.

[![License: GPL-3.0](https://img.shields.io/badge/License-GPL--3.0-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)](#)
[![Spec](https://img.shields.io/badge/spec-DEX%20035%20%7C%20037%20%7C%20038%20%7C%20039-brightgreen.svg)](#)
[![Tests](https://img.shields.io/badge/tests-105%20passed%20%7C%200%20failed-success.svg)](#)

</div>

## Overview

dalvikvm is an independent execution engine designed to eliminate the heavy JVM and Android OS requirement when running Android bytecode. Engineered in pure Rust, it runs Dalvik bytecode from standard executables (`classes.dex`), Java archives (`.jar`), and Android packages (`.apk`) natively on Windows, Linux, and macOS.

Instead of launching a multi-hundred-megabyte Java Virtual Machine or an Android emulator, dalvikvm directly parses DEX binary structures, executes 16-bit Dalvik register bytecode, and powers core runtime APIs through a high-performance Rust native kernel.

> [!NOTE]
> dalvikvm is a headless bytecode execution engine built for developer tooling, command-line binaries, backend utilities, and test harnesses. It executes Dalvik classes directly out of `.dex`, `.jar`, and `.apk` archives via standard entry points—it is not an interactive Android OS GUI emulator or display server.

| Characteristic | Traditional JVM / Android Runtime | dalvikvm (Rust) |
| :--- | :--- | :--- |
| Runtime Requirement | Full JRE/JDK (300MB+) or Android Emulator (GBs) | Standalone single binary (~15MB) |
| Cold Startup Time | 400ms - 1.2s | Under 5ms |
| Base Memory Footprint | 60MB - 120MB | Under 8MB |
| Host Environment | Requires Java or Android OS installation | Bare-metal Windows, Linux, and macOS |
| Cryptography & I/O | Host JNI / OpenSSL / Native bindings | Pure Rust hardware-accelerated crypto |

## Real-World Showcases

dalvikvm is built to power real production toolchains out of the box, executing official Android developer tools without Java installed:

### 1. Google D8 (`d8.dex`)
Compile Java bytecode directly to Dalvik DEX format on bare metal:

```bash
dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

### 2. Android APK Signer (`apksigner.dex`)
Verify and sign Android application packages using pure Rust cryptography (RSA, PKCS#1 v1.5, AES, and SHA-256):

```bash
dalvikvm -cp apksigner.dex com.android.apksigner.ApkSignerTool sign --key debug.pk8 --cert debug.x509.pem app.apk
```

### 3. Eclipse Java Compiler (`ecj.jar`)
Compile Java source code directly into class files on headless environments:

```bash
dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -1.8 -cp android.jar -d build/ src/
```

## Architecture

The execution pipeline translates raw DEX binaries into predecoded, cache-accelerated register instructions backed by native Rust state:

```mermaid
flowchart LR
    A["DEX / APK / JAR"] --> B["DEX Parser & MUTF-8 Decoder"]
    B --> C["Predecoder & Inline Cache"]
    C --> D["Register Interpreter (16-bit)"]
    D --> E["FastNative Dispatch"]
    E --> F["Pure Rust Native Kernel"]
```

## Engineering Highlights

### 1. Monomorphic & Polymorphic Inline Caching
Virtual and interface invocations in object-oriented bytecode are traditionally bottlenecked by virtual method table lookups. dalvikvm embeds static and polymorphic inline caches directly into the predecoded instruction stream, resolving target methods on the first invocation and executing subsequent calls with zero lookup overhead.

### 2. FastNative Dispatch & Zero-Copy Arrays
High-frequency runtime calls (`System.arraycopy`, `Math.*`, `Object.*`, `Enum.*`, and `StringBuilder.append`) bypass standard interpreter call frame construction. Primitives are dispatched directly via native Rust function pointers, and array operations are performed through zero-copy memory slices.

### 3. Native Memory-Backed Collections
Core `java.util` data structures (`HashMap`, `TreeMap`, `LinkedHashMap`, `HashSet`, `TreeSet`, and `EnumSet`) are backed directly by native Rust collection state rather than simulated Dalvik heap objects. Bucket indices and incremental write-drift healing guarantee identical Java hashing semantics with native hash table execution speeds.

### 4. Dense Instance Slot Indexing & In-Memory ZIP Cache
32-bit instance fields utilize dense slot storage to eliminate hash map lookups on field access. ZIP, JAR, and APK central directories are parsed once and cached in memory, providing stateless, zero-allocation entry reading across all class loading and resource lookups.

## Quickstart

### Building

Ensure a modern Rust toolchain (1.80+) is installed:

```bash
cargo build --release
```

The compiled standalone executable will be located at `target/release/dalvikvm` (`dalvikvm.exe` on Windows).

### Running Bytecode

Execute the `main` entry point from a `.dex` file:

```bash
dalvikvm -cp classes.dex com.example.Main
```

Execute an entry point directly from an archived `.jar` or `.apk`:

```bash
# Executing from a JAR
dalvikvm -cp app.jar com.example.Main arg1 arg2

# Executing classes.dex directly out of an APK
dalvikvm -cp app.apk com.example.Main arg1 arg2
```

Pass system properties directly to the runtime:

```bash
dalvikvm -Dcustom.property=value -cp classes.dex com.example.Main
```

Enable verbose class loading and JNI tracing:

```bash
dalvikvm -verbose:class,jni -cp classes.dex com.example.Main
```

### Command-Line Interface

dalvikvm provides drop-in argument parity with Android's native `dalvikvm` command:

```text
dalvikvm: [options] class [argument ...]

The following standard options are supported:
  -classpath classpath (-cp classpath)
  -Dproperty=value
  -verbose:tag ('gc', 'jit', 'jni', or 'class')
  -showversion
  -help
  -Xbootclasspath:bootclasspath
  -XmsN (min heap)
  -XmxN (max heap)
  -XssN (stack size)
```

## JDK Parity & Verification

dalvikvm maintains rigorous behavioral fidelity against the OpenJDK. The test suite includes 105 automated tests consisting of unit assertions, integration flows, and 27 end-to-end behavioral test programs that diff dalvikvm standard output directly against reference executions from the OpenJDK:

```bash
cargo test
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

## Author

Farhan Ali ([@farhaanaliii](https://github.com/farhaanaliii)) - i.farhanali.dev@gmail.com

## License

This project is licensed under the GNU General Public License v3.0 (GPL-3.0). See [LICENSE](LICENSE) for details.
