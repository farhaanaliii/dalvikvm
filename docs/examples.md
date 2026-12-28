# Examples

Smallest first. Each example is one standalone file in the repo `examples/` folder, and each states its command and expected output. Clone the repo once, then run any of them.

## Hello from smali text

```bash
$ cargo run --release -q --example smali_hello
hello
```

Embeds smali source with the `dalvikvm::smali!` macro and runs it. No dex file involved. [Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/smali_hello.rs)

## Hello from the IR builder

```bash
$ cargo run --release -q --example hello_builder
Hello, world!
```

Builds a program with the fluent `ProgramBuilder`: classes, methods and instructions in Rust, lowered to the same canonical IR dex and smali use. [Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/hello_builder.rs)

## Hello from IR structs directly

```bash
$ cargo run --release -q --example hello_structs
hello
```

The raw front door the builder wraps: interned ids, `ClassDef` and `MethodDef` structs, one central validation step. [Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/hello_structs.rs)

## Embed dex bytes

```bash
$ cargo run --release -q --example embed_dex
embed_dex: built a 952 byte dex in memory
Hello from a hand-built dex!
```

Builds a small dex in memory and executes it from bytes, the shape you want when dex arrives over a socket or from a database instead of a file. [Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/embed_dex.rs)

## Call methods from Rust

```bash
$ cargo run --release -q --example invoke_method
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
```

Calls guest methods from host Rust and shows a guest exception surfacing as a Rust `Err`, named, not swallowed. [Source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/invoke_method.rs)

## Run and inspect a dex file

```bash
$ cargo run --release -q --example run_dex -- classes.dex com.example.Main
(expected: your program's output)
$ cargo run --release -q --example inspect_dex -- classes.dex
(expected: dex version, file size, strings/types/protos/fields/methods/classes counts, then defined classes; every number is your file's)
```

`run_dex` executes the dex file you pass it; the command above needs your own `classes.dex` and class name. `inspect_dex` prints the header, table counts and defined classes without running anything. [run_dex source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/run_dex.rs), [inspect_dex source](https://github.com/farhaanaliii/dalvikvm/blob/main/examples/inspect_dex.rs)

## Which example should you read first

| You want to | Start with |
| --- | --- |
| See it run in ten seconds | smali_hello |
| Generate guest code from Rust | hello_builder |
| Understand the raw IR tables | hello_structs |
| Execute dex you received as bytes | embed_dex |
| Call guest methods and handle errors | invoke_method |
| Run or inspect a dex file on disk | run_dex, inspect_dex |

The hello, embed and invoke examples run as-is from a fresh clone and print exactly what this page says. `run_dex` and `inspect_dex` need a dex file you supply.

## From example to your own program

The examples are deliberately small, but the shapes scale. The builder example that prints hello is the same builder that can generate a whole guest program at runtime. The embed example that runs a hand-built dex from bytes is the same entry point a server would use for dex arriving over a socket. Copy the example closest to your shape, replace the guest program, keep the host code.

## Running them all

```bash
$ cargo run --release -q --example smali_hello
hello
$ cargo run --release -q --example hello_builder
Hello, world!
$ cargo run --release -q --example hello_structs
hello
$ cargo run --release -q --example embed_dex
embed_dex: built a 952 byte dex in memory
Hello from a hand-built dex!
$ cargo run --release -q --example invoke_method
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
$ cargo run --release -q --example run_dex -- classes.dex com.example.Main
(expected: your program's output)
$ cargo run --release -q --example inspect_dex -- classes.dex
(expected: dex version, table counts, defined classes)
```

Use `--release`. Interpreter examples in a debug build still work, they just run at debug speed, which tells you nothing about the real thing.

## Output discipline

Each block above shows the command and the output it produces. Where the output depends on a file you supply, the line is labelled expected and describes the shape, not a fabricated result. The `-q` flag keeps Cargo quiet so the output shown is the whole output, not a trimmed version of it.

That is every standalone example except `run_dex` and `inspect_dex`, which need your dex file. Running them all is a smoke test, not a test suite; use `cargo test --profile fast-release --tests` for that.
