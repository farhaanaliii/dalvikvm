<!-- Generated from docs-src/index.md by scripts/render-docs.py. Edit the template, not this file. -->

# Run Dalvik dex without Android or a JDK.

dalvikvm executes Dalvik dex bytecode directly on Windows and
Linux, as one binary or embedded as a Rust library. Dex is
Android's bytecode format; smali is its readable assembly text.
It runs dex-packaged tools such as ECJ, D8, R8 and apksigner as
plain dex programs, with no host JVM, no Android runtime, no
emulator image and no JNI underneath.

> [!IMPORTANT]
> The downloadable release is `0.1.0-beta.3`. Smali files, the IR
> builder, IR structs, the `smali!` macro and the raw opcode
> described on this site are unreleased dev work at `ca4954a`,
> labelled dev where it matters. The beta.3 release runs dex files,
> directories of dex files, and jar/apk containers through the
> `.dex` entries inside them.

Beta 0.1.0-beta.3 · Linux x86_64 and arm64, Windows x86_64 ·
DEX 035, 037, 038, 039 · interpreter, no JIT (no just-in-time
native compilation) · GPL-3.0-only
[Download](https://github.com/farhaanaliii/dalvikvm/releases) ·
[First run](first-run.md) ·
[GitHub](https://github.com/farhaanaliii/dalvikvm)

Built and maintained by [Farhan Ali](https://github.com/farhaanaliii).

## Install and run

Download a prebuilt beta binary from the
[GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases),
unpack it, and check the version banner. Or build from source
with a Rust toolchain, 1.89 or newer:

```bash
$ git clone https://github.com/farhaanaliii/dalvikvm
$ cd dalvikvm
$ cargo build --release
```

The binary lands at `target/release/dalvikvm`
(`dalvikvm.exe` on Windows). Running a dex program is one
command: put the dex on the classpath with `-cp`, name the
class whose `public static void main(String[] args)` should
run, and pass program arguments after the class name.

```bash
$ ./target/release/dalvikvm -cp tests/fixtures/ir/Hello.dex Hello
hello
```

That dex ships in the repository, so the output above is
exactly what a fresh clone prints. With your own dex the
command shape is the same and the output is your program's.
Full steps, checksums and the Termux route are in
[Install](install.md).

To embed dalvikvm in a Rust program instead, add this to the
`[dependencies]` section of your `Cargo.toml`. It is a git
dependency, not a crates.io release, and `rev` pins the exact
dev commit this site describes, so your build does not drift
when dev moves:

```toml
[dependencies]
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm", rev = "ca4954a62a365b89eff3e0ed92c8d8b07802c031" }
```

## Terminal proof

On a dev build, smali text runs directly, with no dex file
anywhere. Save a `Hello.smali` (the full text is in
[First run](first-run.md)) and run it:

```bash
$ dalvikvm -cp Hello.smali Hello
hello from smali
```

Real dex-packaged tools run the same way, when you supply the
tool and its inputs. D8 dexing class files:

```bash
$ dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

D8 prints nothing on success; it writes `build/classes.dex`
and exits 0. That silence is the tool's own behaviour, and
the exit code plus the output file are the proof it worked.

On dev, dex, smali, and dex or smali entries inside a jar or
apk load the same way, mixed freely on one classpath. In
beta.3, a jar or apk loads its `.dex` entries, and there is
no smali input at all. A normal jar of JVM `.class` files
still needs a JVM on both: the archive is only a container,
and the dex or smali entries inside it are what run.
`Hello.smali` and `d8.dex` above are files you supply; they
are not bundled with dalvikvm. The rules are in
[Classpath](classpath.md).

## What it does

- Executes 16-bit register bytecode in an interpreter. No
  host JVM, no Android runtime, no JNI, and no guest native
  libraries are ever loaded.

- Dex and smali lower to one canonical Program IR, then link,
  predecode and execute through one interpreter. There is no
  separate dex path and smali path to drift apart.

- On dev, programs can also be built in Rust: the fluent IR
  builder, direct IR structs, the `smali!` macro, and a raw
  opcode escape hatch. IR means intermediate representation,
  the one internal program shape every front door produces.

- The Java class library it supports is implemented as native
  Rust code inside the VM. Unimplemented natives (class
  library methods implemented in Rust) fail by name, with the
  class, method and full signature. No silent success, no
  fake result, no plausible-looking wrong answer.

- Guest threads run on real host threads, serialized by a
  global interpreter lock: one guest thread executes bytecode
  at a time, and blocking calls release the lock while they
  wait.

- Headless by design: developer tooling, CI, backend
  utilities, test harnesses. It is not an Android emulator,
  not a display server, and not a JDK replacement.

| Fact | Measured |
| --- | --- |
| Tests | 684 passing on dev at ca4954a; 508 in beta.3 |
| Dev release-profile binary | 10.2 MB, Linux x86_64; beta.3 size differs |
| Proven tools | ECJ 3.27.0, D8 8.2.47, R8 8.2.47, apksigner 0.9, manifest-merger 32.5.3 |
| Unimplemented hits | 0 in frozen gate runs |

## How it runs

{{DIAGRAM}}

Dex and smali lower to one IR and execute through one
interpreter. Parsing validates the dex tables up front, so
malformed input fails at load time instead of inside the
interpreter. Each method is predecoded once; the first
execution resolves call, type, allocation and field targets
and bakes them into the instruction stream, and later
executions reuse those baked targets instead of repeating
name and signature lookups. Native class-library bodies can
call back into dex code (comparators, lambdas, `toString`
during formatting), so the interpreter and the class library
re-enter each other several levels deep, the same shape a
real runtime has.

Objects live in a heap arena with stable ids, which identity
operations depend on, and a mark-sweep garbage collector
roots static fields, interned strings, live thread stacks
and monitors. None of that is configuration you manage: it
is what makes the guest program's observable behaviour match
Java semantics where coverage exists.

## Proven on real tools

| Tool | What was proven |
| --- | --- |
| ECJ 3.27.0 | Compiles Java source. Frozen output byte-identical in gate runs. |
| D8 8.2.47 | Dexes class files. Frozen output byte-identical in gate runs. |
| R8 8.2.47 | Shrinks and optimizes with a keep rule. On dev, valid dex, not byte-identical to host JVM output. Beta.3 release notes record byte-identical frozen artefacts for its tested R8 workload; the dev gate workload differs. |
| apksigner 0.9 | Signs and verifies APKs, v1, v2 and v3. Full app build signed and verified end to end. |
| manifest-merger 32.5.3 | Merges Android manifests, byte-identical to the JVM oracle on tested inputs. |
| Kotlin 2.0.21 (tried, not a proven tool) | Hello plus data class, lambdas, when, templates and ranges, compiled with kotlinc 2.0.21 and dexed with D8. Output byte-identical to the JVM oracle. Coroutines and reflect not tried. |

Proven means that exact tool version ran end to end on the
tested workload and matched the recorded output, except R8
on dev where valid dex differed from the host JVM. Kotlin is
tried, not proven: one workload matched the oracle.
Coverage is partial. Other tools, and other versions, may
hit unimplemented natives and fail by name. The matrix,
including what each tool needs and where it stops, is in
[Compatibility](compatibility.md).

A full Android app build was proven end to end with these
tools: ECJ compiled 383 classes, D8 and R8 each produced a
dex, and both APKs signed and verified (v1, v2 and v3). The
R8 full-app dex is valid but not byte-identical to the host
JVM output; shrinking and renaming decisions differ.

## Five front doors, one interpreter

| Front door | You have | Start |
| --- | --- | --- |
| Dex | A dex file, or dex entries inside a jar or apk | [First run](first-run.md) |
| Smali (dev only) | Readable assembly text, as a file or the `smali!` macro | [Examples](examples.md) |
| [IR builder](ir-builder.md) (dev only) | Rust code generating a guest program | [IR builder](ir-builder.md) |
| IR structs (dev only) | Raw program tables, no sugar | [Canonical IR spec](ir-spec.md) |
| Raw opcode (dev only) | One instruction with no typed helper yet | [Opcode coverage](opcode-coverage.md) |

These are not five VMs. Every front door lowers to the same
canonical Program IR, passes the same central validation,
and executes on the same register interpreter. A fix or a
speedup lands for all of them at once. The beta.3 release has only the
dex front door; the other four are dev work, and each page
says so where it matters.

## Embed it in Rust

The same engine is a Rust library crate. Load a program
through any front door, build a `Vm`, call guest methods,
and get values or named guest exceptions back. No shelling
out, no JNI, no Android framework underneath:

```rust
let dex = Arc::new(DexFile::from_program(&program).unwrap());
```

That line is a fragment, not a complete program. The
[embedding guide](embedding.md) has complete programs, the
calling conventions, the threading rules and the resource
limits. An instruction budget bounds how long guest code
runs; it is not a security sandbox, because guest code still
uses the host file and network surface the class library
exposes. Unimplemented natives fail by name, embedded or
not.

[Embedding guide](embedding.md) ·
[Examples](examples.md)

## Where it fits

- **Android build tooling without the SDK.** Compile, dex,
  shrink, sign and merge manifests with the real tools
  running as dex, on a desktop, in CI, or in Termux on a
  phone.

- **CI test harnesses.** Run guest logic headless on any
  runner, no emulator image to boot and no JDK to install.

- **Backend utilities.** Execute dex-packaged logic inside
  a Rust service or command line binary, through the library
  API instead of a subprocess.

- **Bounded analysis runs.** Run a dex sample with an
  instruction budget and named failures instead of a device.
  This is not isolation: use an OS sandbox or VM for hostile
  samples.

- **On-device tooling.** A Termux source build can run
  dex-packaged tools on the phone itself; no prebuilt Termux
  package is published.

## Honest failures

Coverage is partial, and the VM says so at the exact call
site. An unimplemented native throws an error naming the
class, method and signature. A missing static field throws
`NoSuchFieldError` naming the class and field. A failing
class initializer surfaces as `ExceptionInInitializerError`
and the class stays erroneous. Nothing returns null, 0 or
void success in place of a missing implementation, and the
allowlist of intentional silent exceptions is empty.

That discipline is what makes the proven-tools table above
mean something: those tools pass because the surface they
need exists, not because failures were papered over. It also
makes bug reports precise: the error name plus a small repro
dex is exactly what extends coverage.

## Known limits

- Beta software. Read [Compatibility](compatibility.md)
  before relying on it, and pin the exact version or git
  revision you tested against.

- No JIT. The interpreter is the execution engine, and
  guest threads are serialized by a global lock, so
  whole-program tools stay far behind a host JVM or ART on
  speed even when their output matches.

- Partial class library, deep where the proven tools needed
  it and thin elsewhere. Regex backreferences and
  lookarounds, most crypto algorithms beyond AES ECB/CBC,
  HMAC and RSA PKCS#1 v1.5, and XML XPath/XSLT/validation
  are named gaps, not silent ones.

- Not an Android emulator. No GUI, no Android OS, no
  Android framework beyond small pieces such as
  `android.util.Log`.

- No dex writer and no smali writer. The VM reads, builds
  and executes; it does not emit bytecode or smali text.
  Guest tools writing files while they run are guest
  programs doing file output, not a VM writer API.

## Where to go next

| You want to | Read |
| --- | --- |
| Get the binary running | [Install](install.md) |
| Run your first dex or smali program | [First run](first-run.md) |
| Understand classpath entries and resources | [Classpath](classpath.md) |
| See runnable Rust examples | [Examples](examples.md) |
| Embed the VM in Rust | [Embedding in Rust](embedding.md) |
| Generate guest programs from Rust | [IR builder](ir-builder.md) |
| Check what runs and what fails by name | [Compatibility](compatibility.md) |
| Read the IR contract | [Canonical IR spec](ir-spec.md) |
| Check instruction coverage | [Opcode coverage](opcode-coverage.md) |

dalvikvm is an independent, clean-room reimplementation
written from scratch in Rust. It is not affiliated with,
endorsed by, or sponsored by Google LLC or the Android Open
Source Project. Android, Dalvik and ART are trademarks of
Google LLC, used here only to describe compatibility.
