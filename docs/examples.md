# Examples

Smallest first. Each example is one standalone file in the
repository `examples/` folder, carrying its whole run
sequence, so one file shows the full path from input to a
running guest. Clone the repository once, then run any of
them from the repository root. The first seven need no file
and no arguments; the last two read a dex file.

> [!IMPORTANT]
> The examples build against this repository checkout.
> The facade (`Vm::builder`, `run_main`, `call_static`
> with `Value`) and the smali, builder, structs, and raw
> opcode front doors are newer than the downloadable
> beta.1 binary, so pin a git revision, not the beta.1
> tag, when copying them into your own crate.

Use `--release`. Interpreter examples in a debug build
still work, they just run at debug speed, which tells you
nothing about the real thing. The `-q` flag keeps Cargo
quiet so the output shown is the whole output, not a
trimmed version of it. Without `-q`, Cargo prints its
`Compiling` and `Running` lines first, then the same guest
output.

## 1. Hello from smali text

```bash
$ cargo run --release -q --example smali_hello
hello
```

Embeds smali source with the `dalvikvm::smali!` macro and
runs its `main`. No dex file involved. The guest program is
ordinary smali text inside a Rust string literal:

```rust
let dex = Arc::new(dalvikvm::smali!(r#"
.class public LHello;
.super Ljava/lang/Object;
.method public static main([Ljava/lang/String;)V
    .registers 3
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
"#).expect("smali_hello: smali source did not assemble"));

let mut vm = dalvikvm::Vm::builder().dex(dex).build();
vm.run_main("LHello;", &[]).unwrap();
```

The macro expands only to `dalvikvm::parse_smali`, so it
uses the same smali frontend, canonical IR, central
validation and `smali line N:` errors as a `.smali` file on
the classpath. There is no second parser and no writer.
Pick this door when you already have smali text, or want
readable guest code inside your Rust source.
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/smali_hello.rs)

## 2. Hello from the IR builder

```bash
$ cargo run --release -q --example hello_builder
Hello, world!
```

Builds a program with the fluent `ProgramBuilder`: classes,
methods and instructions in Rust, lowered to the same
canonical IR dex and smali use, then run through
`DexFile::from_program`:

```rust
let mut builder = ProgramBuilder::new();

builder.class("LHello;", Access::PUBLIC, |class| {
    class.method("main", "([Ljava/lang/String;)V", Access::PUBLIC | Access::STATIC, |method| {
        let out = method.local();
        let text = method.local();

        method
            .sget_object(out, "Ljava/lang/System;", "out", "Ljava/io/PrintStream;")
            .const_string(text, "Hello, world!")
            .invoke_virtual("Ljava/io/PrintStream;", "println", "(Ljava/lang/String;)V", &[out, text])
            .return_void();
    });
});

let program = builder.build().expect("hello_builder: program did not validate");
let dex = Arc::new(DexFile::from_program(&program).expect("hello_builder: program did not link"));
```

Descriptors are text, references intern centrally at
`build()`, branch targets are labels, and locals are
allocated by the method builder. Validation is central: an
invalid program is rejected by name at build time, not
discovered mid-run. Pick this door when Rust generates the
guest program. The full builder surface is in
[IR builder](ir-builder.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/hello_builder.rs)

## 3. Hello from IR structs directly

```bash
$ cargo run --release -q --example hello_structs
hello
```

The raw front door the builder wraps: interned tables built
by hand, `Program`, `ClassDef` and `MethodDef` structs,
instructions with interned ids, one central validation
step. Every id in the example is an index into its
`strings` or `types` table, and the comments keep the
index map beside the tables. Branch targets are instruction
indexes, never byte offsets, and there are no pool indexes
anywhere in the IR.

This is advanced on purpose. Prefer the builder unless you
already hold tables in this shape, for example from another
frontend or a code generator with its own interned pools.
The contract the structs must satisfy is specified in
[Canonical IR spec](ir-spec.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/hello_structs.rs)

## 4. Hello from raw opcode numbers

```bash
$ cargo run --release -q --example hello_raw
hello from raw opcodes
```

The builder escape hatch: every instruction emitted by
frozen IR opcode number through `method.raw(...)`, no typed
helpers. StaticGet is 25, ConstString is 6, Invoke is 27
and Return is 4. These are IR kind numbers, not Dalvik
opcode bytes, and operand shapes plus validation are the
same central ones the typed helpers use. Pick this only
for a shape no typed helper names; the complete program
and the raw operand rules are in
[IR builder](ir-builder.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/hello_raw.rs)

## 5. Embed dex bytes

```bash
$ cargo run --release -q --example embed_dex
embed_dex: built a 952 byte dex in memory
Hello from a hand-built dex!
```

Assembles a tiny dex in Rust code and executes it from
bytes, with no file on disk. The hand-assembled dex lives
in `examples/shared/dexbuild.rs`, the one shared piece,
because assembling a dex by hand is the advanced part:

```rust
let bytes = dexbuild::build_example_dex();
println!("embed_dex: built a {} byte dex in memory", bytes.len());

let dex = Arc::new(DexFile::parse(&bytes).expect("embed_dex: hand-built dex did not parse"));
let mut vm = dalvikvm::Vm::builder().dex(dex).build();
vm.run_main(dexbuild::CLASS_DESC, &[]).unwrap();
```

This is the shape you want when dex arrives over a socket
or from a database instead of a file: parse the bytes with
`DexFile::parse`, hand the result to a `Vm`, call in.
Parsing validates the dex tables up front, so malformed
bytes fail here, by name, before any guest code runs.
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/embed_dex.rs)

## 6. Call methods from Rust

```bash
$ cargo run --release -q --example invoke_method
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
```

Calls individual guest methods from host Rust on the same
hand-built dex and reads the results back: an `int` and a
`String`, both as `dalvikvm::Value`, and a thrown exception
surfacing as the `Err` of `call_static`, named, not
swallowed and not unwinding through your program. Running a
`main` class is the simple case; this is the direction
embedders usually want. Arguments and returns travel as
the narrow `Value` type only: primitives, `String`, and
`Null`, converted exactly with no widening. No other guest
object or array crosses in either direction, and no heap
id is exposed to the host or accepted back; a mismatch or
an unsupported return type fails by name before any guest
code runs. The conventions, and what an unimplemented
native looks like from Rust, are in
[Embedding in Rust](embedding.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/invoke_method.rs)

## 7. Sandbox limits

```bash
$ cargo run --release -q --example sandbox_limits
captured stdout: "hello from the sandbox\n"
loop stopped by trap kind: fuel
host file stopped by trap kind: file
```

Runs untrusted guest code under deny-host sandbox limits
installed on the builder: fuel, deadline, output cap, and
captured stdout. Any `sandbox_*` builder call installs the
deny-host policy first, then applies that limit. A guest
loop stops on fuel and a host file read stops on file
policy, both as distinct typed traps the guest cannot
catch, never panics and never silent success. This is
in-process policy, not OS isolation; the process sandbox
form and its limits are in [Embedding in Rust](embedding.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/sandbox_limits.rs)

## 8. Inspect a dex file

```bash
$ cargo run --release -q --example inspect_dex -- tests/fixtures/ir/Hello.dex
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

Prints a dex file's structure without running anything:
version, file size, string, type, proto, field, method and
class counts, and the classes it defines. That fixture dex
ships in the repository, so the output above is exact.
With your own file, every number is your file's. This is
the quick check that a dex is what you think it is before
you run it: right version, right classes, plausible size.
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/inspect_dex.rs)

## 9. Run a dex file

```bash
$ cargo run --release -q --example run_dex -- tests/fixtures/ir/Hello.dex Hello
hello
```

Runs a dex file's `main` method with command-line
arguments, through the library API instead of the CLI. The
class name may be dotted (`com.example.Main`) or a
descriptor (`Lcom/example/Main;`), and arguments after it
reach the guest `String[]`. On a second repository fixture,
a program exercising `Integer` min and max:

```bash
$ cargo run --release -q --example run_dex -- tests/fixtures/IntegerMinMaxBehavior.dex IntegerMinMaxBehavior
-2
-5
3
2147483647
-2147483648
$ cargo run --release -q --example inspect_dex -- tests/fixtures/IntegerMinMaxBehavior.dex
dex version: 035
file size:   1088 bytes
strings:     19
types:       8
protos:      4
fields:      1
methods:     6
classes:     1

defined classes:
  LIntegerMinMaxBehavior;
```

With your own dex, pass your file and class name instead
and the output is your program's.
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/run_dex.rs)

## The run sequence every example shares

The facade examples share one short sequence, so there is
no hidden harness to reverse-engineer:

1. Get a `DexFile`: parse dex bytes, assemble smali, or
   build IR and convert it with `DexFile::from_program`.
2. Build a boxed `Vm` with `Vm::builder().dex(dex).build()`,
   adding sandbox limits on the builder when guest code is
   untrusted.
3. Run it with `vm.run_main(class, args)` or call one
   static method with `vm.call_static(class, method,
   signature, args)`, and handle the `Err` if the guest
   throws. Class initialization, method lookup, and the
   `String[]` argument array are inside those calls.

The IR builder, structs, and raw opcode examples still
show the wider run sequence on purpose, because they teach
the program shape itself.

## Which example should you read first

| You want to | Start with |
| --- | --- |
| See it run in ten seconds | `smali_hello` |
| Generate guest code from Rust | `hello_builder` |
| Understand the raw IR tables | `hello_structs` |
| Emit one instruction by IR opcode number | `hello_raw` |
| Execute dex you received as bytes | `embed_dex` |
| Call guest methods and handle errors | `invoke_method` |
| Run untrusted guest code with limits | `sandbox_limits` |
| Check a dex file's structure | `inspect_dex` |
| Run a dex file from Rust | `run_dex` |

## Running them all

```bash
$ cargo run --release -q --example smali_hello
hello
$ cargo run --release -q --example hello_builder
Hello, world!
$ cargo run --release -q --example hello_structs
hello
$ cargo run --release -q --example hello_raw
hello from raw opcodes
$ cargo run --release -q --example embed_dex
embed_dex: built a 952 byte dex in memory
Hello from a hand-built dex!
$ cargo run --release -q --example invoke_method
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
$ cargo run --release -q --example sandbox_limits
captured stdout: "hello from the sandbox\n"
loop stopped by trap kind: fuel
host file stopped by trap kind: file
```

That is the seven examples that need no input file.
`inspect_dex` and `run_dex` above use repository fixture
dex files with exact output shown there. Running them all
is a smoke test, not a test suite; use
`cargo test --workspace --profile fast-release --tests`
for that, and `cargo test --workspace --release --tests`
as the final gate.

## When an example does not run

| Symptom | Likely cause |
| --- | --- |
| `no example target named ...` | Not in the repository root, or a typo; example names use underscores |
| Smali or builder example fails to compile | Building against an older tag; use beta.1 or newer |
| `class not found` from `run_dex` | The class name does not match a class defined in that dex; check with `inspect_dex` |
| Guest exception as `Err` | Working as designed; the guest threw, and the error names the throwable |
| Very slow run | Debug build; add `--release` |

Each block on this page shows the command and the full
output it produces. Where output depends on a file you
supply, the text around the block says so instead of
fabricating a result.
