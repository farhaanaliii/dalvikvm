# Examples

Run these from the repository root. Start at the top and stop when
one matches what you already have: smali text, a program to generate
from Rust, tables in IR shape, dex bytes, or a dex file.

The first seven need no file and no arguments. Each one is standalone
and carries its whole run sequence, so one file shows the full path
from input to a running `main`. The facade examples use
`Vm::builder()`, `vm.run_main(...)`, and `vm.call_static(...)`.
The last two read a dex file; the repository ships one at
`tests/fixtures/ir/Hello.dex`.

## 1. Smali text: [smali_hello.rs](smali_hello.rs)

Tiny first example. Embed smali source with `smali!` and run its
`main`. Pick this when you already have smali text.

```sh
cargo run --example smali_hello
```

Expected output:

```text
hello
```

## 2. Generate from Rust: [hello_builder.rs](hello_builder.rs)

Build a Hello program with the fluent IR builder
(`dalvikvm::ir::ProgramBuilder`), no dex file and no smali, then run
it through `DexFile::from_program`. Pick this when you generate
programs from Rust.

```sh
cargo run --example hello_builder
```

Expected output:

```text
Hello, world!
```

## 3. IR tables: [hello_structs.rs](hello_structs.rs)

Advanced. The same Hello from the IR structs directly (`Program`,
`ClassDef`, `MethodDef`, hand-interned tables). This is the raw door
the builder wraps; prefer the builder unless you already hold tables
in this shape.

```sh
cargo run --example hello_structs
```

Expected output:

```text
hello
```

## 4. Raw opcode numbers: [hello_raw.rs](hello_raw.rs)

Advanced. The same Hello emitted by frozen IR opcode
number through `method.raw(...)`, no typed helpers.
Pick this only for a shape no typed helper names.

```sh
cargo run --example hello_raw
```

Expected output:

```text
hello from raw opcodes
```

## 5. Dex bytes: [embed_dex.rs](embed_dex.rs)

Advanced. Assemble a tiny dex in Rust code and run it without it
touching disk. The hand-assembled dex lives in
[shared/dexbuild.rs](shared/dexbuild.rs), the one shared piece left,
because assembling a dex by hand is the advanced part.

```sh
cargo run --example embed_dex
```

Expected output:

```text
embed_dex: built a 952 byte dex in memory
Hello from a hand-built dex!
```

## 6. Call methods from Rust: [invoke_method.rs](invoke_method.rs)

Advanced. Call individual methods on the same hand-built dex from
Rust and read the results back: an `int`, a `String` read back with
the narrow `Value` conversion, and a thrown exception surfacing
as the `Err` of `call_static`.

```sh
cargo run --example invoke_method
```

Expected output:

```text
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
```

## 7. Sandbox limits: [sandbox_limits.rs](sandbox_limits.rs)

Run untrusted guest code under deny-host sandbox limits:
fuel, deadline, output cap, and captured stdout. A guest
loop and a host file read stop as distinct typed traps,
never panics. In-process policy, not OS isolation.

```sh
cargo run --example sandbox_limits
```

Expected output:

```text
captured stdout: "hello from the sandbox\n"
loop stopped by trap kind: fuel
host file stopped by trap kind: file
```

## 8. Inspect a dex file: [inspect_dex.rs](inspect_dex.rs)

Print a dex file's structure: version, table counts, and the classes
it defines. Reads only, runs nothing.

```sh
cargo run --example inspect_dex -- tests/fixtures/ir/Hello.dex
```

Expected output:

```text
dex version: 039
file size:   708 bytes
strings:     14
types:       7
protos:      3
fields:      1
methods:     4
classes:     1

defined classes:
  LHello;
```

## 9. Run a dex file: [run_dex.rs](run_dex.rs)

Run a dex file's `main` method with command-line arguments. The class
name may be dotted (`com.example.Main`) or a descriptor
(`Lcom/example/Main;`).

```sh
cargo run --example run_dex -- tests/fixtures/ir/Hello.dex Hello
```

Expected output:

```text
hello
```

## Where to go next

- [Project README](../README.md): install, run dex tools, and use
  dalvikvm as a library.
- [IR spec](../docs/ir-spec/README.md): the canonical `Program` shape
  the builder and structs examples build.
- [Compatibility](../COMPATIBILITY.md): what runs, what fails by
  name, and the supported tools matrix.
