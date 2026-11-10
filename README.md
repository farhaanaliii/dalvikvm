<div align="center">

# dalvikvm

An independent, high-performance Dalvik Virtual Machine runtime implemented from scratch in Rust, engineered specifically to execute Android `classes.dex` files with zero dependency on the Android OS or host Java runtime.

[![License: MIT](https://img.shields.io/badge/License-MIT-blue.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/rust-1.80%2B-orange.svg)](https://www.rust-lang.org)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-lightgrey.svg)](#)
[![Format](https://img.shields.io/badge/spec-DEX%20035%20%7C%20037%20%7C%20038%20%7C%20039-brightgreen.svg)](#)
[![Architecture](https://img.shields.io/badge/runtime-pure%20standalone-success.svg)](#)

</div>

## Overview

dalvikvm is a lightweight, standalone execution engine for Dalvik executable files (`classes.dex`), Android application packages (`.apk`), and Java archives (`.jar`). It operates directly on bare metal without requiring an Android system image or a local Java Virtual Machine installation.

The engine parses DEX structures, executes Dalvik 16-bit register bytecode, manages an internal object and array heap, and resolves virtual, direct, and static method hierarchies. Core standard library functionality and framework APIs are backed by a comprehensive, high-performance native kernel written entirely in Rust.

The command-line interface provides drop-in argument compatibility with Android's native `dalvikvm` binary.

## Key Features

- Direct execution of standard `classes.dex`, `.jar`, `.apk`, and `.zip` archives.
- Complete DEX format parser with Adler-32 checksum and SHA-1 header validation.
- Fast ULEB128/SLEB128 and Modified UTF-8 (MUTF-8) decoder handling embedded nulls and surrogate pairs.
- Dalvik 16-bit register execution model supporting 32-bit registers and 64-bit paired registers.
- Full opcode coverage including arithmetic, bitwise shifts, control flow, array manipulation, object instantiation, field mutations, and polymorphic invocations.
- Pure Rust native runtime kernel:
  - Engine Architecture & Performance Optimizations:
    - Per-callsite inline caching (monomorphic and polymorphic IC) embedded in predecoded bytecode to eliminate dynamic method and virtual table lookups.
    - Direct FastNative function pointer dispatch bypassing interpreter frame and reflection overhead for high-frequency runtime primitives (`System.arraycopy`, `Math`, `Object`, `Enum`, `StringBuilder`).
    - Zero-copy native `System.arraycopy` implementations for primitive and reference arrays.
    - Dense slot indexing for 32-bit instance fields with seamless bridging across `Object.clone` and reflection.
    - Precomputed branch target instruction indices, eliminating binary search lookups on control flow jumps.
    - Pre-resolved constant pool references (strings, types, methods, fields) and `FxHasher`-accelerated lookup sets.
    - Lightweight borrowed frame references eliminating call stack allocations.
  - Reflection (`java.lang.reflect.*`): Runtime inspection and dynamic invocation of `Class`, `Method`, `Field`, `Constructor`, `Modifier`, and dynamic `Array`, with full primitive support (`byte`, `short`, `char`, `int`, `long`, `float`, `double`, `boolean`) and generic field type introspection.
  - Concurrency & Threading (`java.lang.*`, `java.util.concurrent.*`): Native thread lifecycle management (`Thread.start`, `sleep`, `join`, `interrupt`, `isAlive`), monitor synchronization (`Object.wait`, `notify`, `notifyAll`), lock-free atomic primitives (`AtomicInteger`, `AtomicLong`, `AtomicBoolean`, `AtomicReference`), and thread-safe collections (`ConcurrentLinkedQueue`).
  - Cryptography & Security (`javax.crypto.*`, `java.security.*`): Hardware-accelerated AES block ciphers in ECB and CBC modes via `Cipher`, HMAC message authentication (`Mac`), RSA PKCS#1 v1.5 verification, X.509 certificate decoding, security providers (`Provider`), privileged execution (`AccessController.doPrivileged`), and security manager stubs.
  - Networking (`java.net.*`): HTTP clients via `URL` and `HttpURLConnection`, TCP stream networking with `Socket` and `ServerSocket`, `InetAddress` domain resolution, and URL encoding/decoding (`URLEncoder`, `URLDecoder`).
  - Regular Expressions (`java.util.regex.*`): Regular expression engine powered by `Pattern` and `Matcher` supporting capture groups, incremental finding, and replacement, with `String.matches` evaluation.
  - Identity & Utilities (`java.util.*`): Pseudo-random number generators (`Random`), RFC 4122 UUID generation and parsing (`UUID`), calendar and date calculations (`Date`, `Calendar`, `TimeZone`), properties persistence and lookup (`Properties.load`, `getProperty`, `setProperty`), and collections (`ArrayList`, `HashMap`, `HashSet`, `IdentityHashMap`, `LinkedHashSet`, `BitSet`, `PriorityQueue`, `TreeSet`, `SortedMap`, `NavigableMap`, `Collections`, `Arrays`, `Objects`).
  - Archive & File I/O (`java.io.*`, `java.nio.*`): On-the-fly extraction and execution from ZIP/JAR/APK archives, native file and directory bindings (`File`, `File.getAbsoluteFile`, `FileInputStream`, `FileOutputStream`, `BufferedReader`, `RandomAccessFile`, `FileChannel`), and byte buffer manipulation (`ByteBuffer`).
  - Core Language & Primitives (`java.lang.*`): Boxed primitive wrappers (`Byte`, `Short`, `Character`, `Integer`, `Long`, `Float`, `Double`, `Boolean`), enums (`Enum.valueOf`, `compareTo`, `ordinal`), `String`, `StringBuilder`/`StringBuffer` (`append`, `insert`), `System` (`loadLibrary`, `mapLibraryName`, `getSecurityManager`, `arraycopy`), class loading resolution (`ClassLoader.getResource`, canonical class caching, `<clinit>`), and extended `Math` functions.
  - Android Runtime Compatibility (`android.util.*`): Native logging via `android.util.Log` (`Log.v`, `Log.d`, `Log.i`, `Log.w`, `Log.e`, `Log.wtf`, `println`, `isLoggable`, `getStackTraceString`, and priority constants).
- Complete drop-in Android CLI compatibility (`-cp`, `-classpath`, `-Xbootclasspath`, `-Dproperty=value`, `-verbose:class,jni`, `-showversion`, `-Xms`, `-Xmx`, `-Xss`).

## Usage

### Building

```bash
cargo build --release
```

### Running a DEX or JAR File

To execute the entry point `main(String[] args)` of a compiled class within a `.dex` or `.jar` archive:

```bash
dalvikvm -cp classes.dex HelloWorld
```

Running directly from a `.jar` or `.apk` archive:

```bash
dalvikvm -cp app.jar com.example.Main arg1 arg2
```

Overriding system properties:

```bash
dalvikvm -Dcustom.prop=value -cp classes.dex com.example.Main
```

Verbose class loading and JNI tracing:

```bash
dalvikvm -verbose:class -cp classes.dex com.example.Main
```

### Supported Options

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

## Compilation Workflow

Compile Java sources to class files using Java 8 compatibility, then convert them with `d8`:

```bash
javac --release 8 -d build/ src/HelloWorld.java
d8 --output ./ build/HelloWorld.class
dalvikvm -cp classes.dex HelloWorld
```

## Verification

The test suite validates parser correctness, register arithmetic, control flow, object allocation, pure Rust cryptography, archive loading, and real-world tools such as `apksigner.dex`:

```bash
cargo test
```

## Author

Farhan Ali ([@farhaanaliii](https://github.com/farhaanaliii)) - i.farhanali.dev@gmail.com

## License

This project is open source and available under the [MIT License](LICENSE).
