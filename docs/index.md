# Run Dalvik dex without Android or a JDK.

dalvikvm executes Dalvik dex bytecode directly on Windows and Linux, as one binary or embedded as a Rust library. Dex is Android's bytecode format; smali is its readable assembly text. It runs dex-packaged tools such as ECJ, D8, R8 and apksigner as plain dex programs.

> [!IMPORTANT]
> The downloadable release is `0.1.0-beta.3`. In beta.3 a jar or apk runs only through its `classes.dex`. Smali files, dex or smali entries with other names, the IR builder, structs, macro and raw opcode described on this site are unreleased dev work at `ca4954a`, labelled dev where it matters.

Beta 0.1.0-beta.3 · Linux x86_64 and arm64, Windows x86_64 · DEX 035, 037, 038, 039 · interpreter, no JIT (no just-in-time native compilation) · GPL-3.0-only
[Download](https://github.com/farhaanaliii/dalvikvm/releases) · [First run](first-run.md) · [GitHub](https://github.com/farhaanaliii/dalvikvm)

## Install and run

```bash
$ git clone https://github.com/farhaanaliii/dalvikvm
Cloning into 'dalvikvm'... (output varies)
$ cd dalvikvm
(no output)
$ cargo build --release
   Compiling dalvikvm v0.1.0-beta.3
    Finished `release` profile [optimized] target(s)
$ ./target/release/dalvikvm -cp classes.dex com.example.Main
hello from dex  (expected: your program's output)
```

Prebuilt beta binaries for Windows and Linux are on the
[GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases). Download, unpack, run
`dalvikvm -version`. Full steps in [Install](install.md).

```toml
[dependencies]
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm", rev = "ca4954a62a365b89eff3e0ed92c8d8b07802c031" }
```

## Terminal proof

```bash
$ dalvikvm -cp Hello.smali Hello
hello from smali

$ dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
(no output on success; writes build/classes.dex, exit 0)
$ dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -version
ECJ version output (exact text depends on your ECJ build)
```

On dev, dex, smali, and dex or smali entries inside a jar or apk load the same way. In beta.3, a jar or apk loads only its `classes.dex`. A normal jar of JVM class files still needs a JVM. `Hello.smali`, `d8.dex` and `ecj.jar` above are files you supply; they are not bundled with dalvikvm. The rules are in
[Classpath](classpath.md).

## What it does

- Executes 16-bit register bytecode in an interpreter. No host JVM, no Android runtime, no JNI.

- Dex and smali lower to one canonical Program IR, then link, predecode and execute through one interpreter.

- On dev, programs can also be built in Rust: builder, direct structs, smali macro, raw opcode. IR means intermediate representation, the one internal program shape every front door produces.

- Unimplemented natives (class-library methods implemented in Rust) fail by name. No silent success, no fake result.

- Headless by design: developer tooling, CI, backend utilities, test harnesses.

| Fact | Measured |
| --- | --- |
| Tests | 684 passing on dev at ca4954a; 508 in beta.3 |
| Dev release-profile binary | 10.2 MB, Linux x86_64; beta.3 size differs |
| Proven tools | ECJ 3.27.0, D8 8.2.47, R8 8.2.47, apksigner 0.9, manifest-merger 32.5.3 |
| Unimplemented hits | 0 in frozen gate runs |

## How it runs

{{DIAGRAM}}

Dex and smali lower to one IR and execute through one interpreter. Builder and struct programs enter at the IR.

## Proven on real tools

| Tool | What was proven |
| --- | --- |
| ECJ 3.27.0 | Compiles Java source. Frozen output byte-identical in gate runs. |
| D8 8.2.47 | Dexes class files. Frozen output byte-identical in gate runs. |
| R8 8.2.47 | Shrinks and optimizes with a keep rule. Valid dex, not byte-identical to host JVM output. |
| apksigner 0.9 | Signs and verifies APKs, v1, v2 and v3. Full app build signed and verified end to end. |
| manifest-merger 32.5.3 | Merges Android manifests, byte-identical to the JVM oracle on tested inputs. |
| Kotlin | Hello plus data class, lambdas, when, templates and ranges. Output byte-identical to the JVM oracle. |

Proven means that exact tool version ran end to end on the tested workload and matched the recorded output, except R8 where valid dex differed from the host JVM. Coverage is partial. Other tools, and other versions, may hit unimplemented natives and fail by name. The matrix is in [Compatibility](compatibility.md).

## Five front doors, one interpreter

| Front door | You have | Start |
| --- | --- | --- |
| Dex | A .dex file, or dex inside a jar or apk | [First run](first-run.md) |
| Smali | Readable assembly text | [Examples](examples.md) |
| [IR builder](ir-builder.md) | Rust code generating a guest program | [IR builder](ir-builder.md) |
| IR structs | Raw program tables, no sugar | [Canonical IR spec](ir-spec.md) |
| Raw opcode | One instruction with no typed helper yet | [Opcode coverage](opcode-coverage.md) |

These are not five VMs. Every front door lowers to the same canonical Program IR,
passes the same central validation, and executes on the same register interpreter.
A fix or a speedup lands for all of them at once.

## Embed it in Rust

Fragment, not a complete program. The [embedding guide](embedding.md) has a complete program:

```rust
let dex = Arc::new(DexFile::from_program(&program).unwrap());
```

Load a program, build a VM, call guest methods, get values or named guest
exceptions back. No shelling out, no JNI, no Android framework underneath.
An instruction budget bounds how long guest code runs; it is not a security sandbox, because guest code still uses the host file and network surface the class library exposes. Unimplemented natives fail by name.

[Embedding guide](embedding.md)

## Where it fits

- **Android build tooling without the SDK.** Compile, dex, shrink, sign and merge manifests with the real tools running as dex.

- **CI test harnesses.** Run guest logic headless on any runner, no emulator image to boot.

- **Backend utilities.** Execute dex-packaged logic inside a Rust service or command line binary.

- **Bounded analysis runs.** Run a dex sample with an instruction budget and named failures instead of a device. This is not isolation: use an OS sandbox or VM for hostile samples.

- **On-device tooling.** A Termux source build can run dex-packaged tools on the phone itself; no prebuilt Termux package is published.

## Honest failures

Coverage is partial, and the VM says so at the exact call site. An unimplemented
native throws an error naming the class, method and signature. It never returns a
fake success, never silently skips, and never pretends a result. That discipline is
what makes the proven-tools table above mean something: those tools pass because the
surface they need exists, not because failures were papered over.

## Known limits

- Beta software. Read compatibility before relying on it.

- No JIT. Guest threads are serialized by a global lock.

- Not an Android emulator. No GUI, no Android OS.
