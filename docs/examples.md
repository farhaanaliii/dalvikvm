<!-- Generated from docs-src/examples.md by scripts/render-docs.py. Edit the template, not this file. -->

# Examples

Smallest first. Each example is one standalone file in the
repository `examples/` folder, carrying its whole run
sequence, so one file shows the full path from input to a
running guest. Clone the repository once, then run any of
them from the repository root. The first six need no file
and no arguments; the last two read a dex file.

> [!IMPORTANT]
> `smali_hello`, `hello_builder`, `hello_structs` and
> `hello_raw` use dev front doors (the `smali!` macro, the
> IR builder, structs and raw opcodes) and need a dev build. `embed_dex`,
> `invoke_method`, `run_dex` and `inspect_dex` use the dex
> library surface that beta.3 already has.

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
run_main(&dex, "LHello;");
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
run_main(&dex, dexbuild::CLASS_DESC);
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
hand-built dex and reads the results back: an `int`, a
`String` object on the VM heap, and a thrown exception
surfacing as the `Err` of `execute_method`, named, not
swallowed and not unwinding through your program. Running a
`main` class is the simple case; this is the direction
embedders usually want. Arguments and returns travel as
register words, wide values (`long`, `double`) as pairs,
and object references as heap ids. The conventions, and
what an unimplemented native looks like from Rust, are in
[Embedding in Rust](embedding.md).
[Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/invoke_method.rs)

## 7. Inspect a dex file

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

## 8. Run a dex file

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

Each standalone example carries the same visible sequence,
so there is no hidden harness to reverse-engineer:

1. Get a `DexFile`: parse dex bytes, assemble smali, or
   build IR and convert it with `DexFile::from_program`.
2. Build a `Vm` and give it the dex with `vm.add_dex(...)`.
3. Find the class and method, and keep the proto and code.
4. Allocate the `String[]` argument array on the VM heap.
5. Initialize the class with `ensure_class_initialized`,
   so static initializers run exactly once, superclass
   first.
6. Execute with `execute_method`, and handle the `Err` if
   the guest throws.

Copy the example closest to your shape, replace the guest
program, keep the host code. The builder example that
prints hello is the same builder that can generate a whole
guest program at runtime. The embed example that runs a
hand-built dex from bytes is the same entry point a server
would use for dex arriving over a socket.

## Which example should you read first

| You want to | Start with |
| --- | --- |
| See it run in ten seconds | `smali_hello` |
| Generate guest code from Rust | `hello_builder` |
| Understand the raw IR tables | `hello_structs` |
| Emit one instruction by IR opcode number | `hello_raw` |
| Execute dex you received as bytes | `embed_dex` |
| Call guest methods and handle errors | `invoke_method` |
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
```

That is the six examples that need no input file.
`inspect_dex` and `run_dex` above use repository fixture
dex files with exact output shown there. Running them all
is a smoke test, not a test suite; use
`cargo test --profile fast-release --tests` for that, and
`cargo test --release --tests` as the final gate.

## When an example does not run

| Symptom | Likely cause |
| --- | --- |
| `no example target named ...` | Not in the repository root, or a typo; example names use underscores |
| Smali or builder example fails to compile | Building against beta.3; those front doors are dev-only, use the pinned dev revision |
| `class not found` from `run_dex` | The class name does not match a class defined in that dex; check with `inspect_dex` |
| Guest exception as `Err` | Working as designed; the guest threw, and the error names the throwable |
| Very slow run | Debug build; add `--release` |

Each block on this page shows the command and the full
output it produces. Where output depends on a file you
supply, the text around the block says so instead of
fabricating a result.
