# Run Dalvik dex without Android or a JDK.

dalvikvm is a single Rust binary that executes dex bytecode directly on
Windows and Linux. It runs dex-packaged tools such as ECJ, D8, R8 and apksigner as plain
dex programs, and embeds into Rust programs that need to execute dex.

Beta 0.1.0-beta.3 · Windows and Linux · DEX 035, 037, 038, 039
· interpreter, no JIT · GPL-3.0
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
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm" }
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

Dex, smali, and dex or smali entries inside a jar or apk all load the same way.
A normal jar of JVM class files still needs a JVM. The rules are in
[Classpath](classpath.md).

## What it does

- Executes 16-bit register bytecode in an interpreter. No host JVM, no Android runtime, no JNI.

- Dex and smali lower to one canonical Program IR, then link, predecode and execute through one interpreter.

- Programs can also be built in Rust: builder, direct structs, smali macro, raw opcode.

- Unimplemented natives fail by name. No silent success, no fake result.

- Headless by design: developer tooling, CI, backend utilities, test harnesses.

| Fact | Measured |
| --- | --- |
| Tests | 684 passing at ca4954a |
| Release binary | 10.2 MB, Linux x86_64 |
| Proven tools | 5: ECJ, D8, R8, apksigner, manifest-merger |
| Unimplemented hits | 0 in frozen gate runs |

## How it runs

{{DIAGRAM}}

Dex and smali lower to one IR and execute through one interpreter. Builder and struct programs enter at the IR.

## Proven on real tools

| Tool | What was proven |
| --- | --- |
| ECJ | Compiles Java source. Frozen output byte-identical in gate runs. |
| D8 | Dexes class files. Frozen output byte-identical in gate runs. |
| R8 | Shrinks and optimizes with a keep rule. Valid dex, not byte-identical to host JVM output. |
| apksigner | Signs and verifies APKs, v1, v2 and v3. Full app build signed and verified end to end. |
| manifest-merger 32.5.3 | Merges Android manifests, byte-identical to the JVM oracle on tested inputs. |
| Kotlin | Hello plus data class, lambdas, when, templates and ranges. Output byte-identical to the JVM oracle. |

Coverage is partial. Other tools, and other versions, may hit unimplemented natives and
fail by name. The exact matrix is in [Compatibility](compatibility.md).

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

```rust
use std::sync::Arc;
use dalvikvm::DexFile;

let dex = Arc::new(DexFile::from_program(&program).unwrap());
// run a main class, or invoke guest methods directly
```

Load a program, build a VM, call guest methods, get values or named guest
exceptions back. No shelling out, no JNI, no Android framework underneath.
Instruction budgets bound untrusted dex, and unimplemented natives fail by name.

[Embedding guide](embedding.md)

## Where it fits

- **Android build tooling without the SDK.** Compile, dex, shrink, sign and merge manifests with the real tools running as dex.

- **CI test harnesses.** Run guest logic headless on any runner, no emulator image to boot.

- **Backend utilities.** Execute dex-packaged logic inside a Rust service or command line binary.

- **Analysis sandboxes.** Run a dex sample with an instruction budget and named failures instead of a device.

- **On-device tooling.** The Termux build runs the same tools on the phone itself.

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
