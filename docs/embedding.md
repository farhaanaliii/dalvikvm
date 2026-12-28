# Embedding in Rust

dalvikvm is a library first and a binary second. If your Rust program needs to execute dex, you do not shell out to anything: you load the program, build a VM, and call in.

## The smallest embed

```rust
use std::sync::Arc;
use dalvikvm::DexFile;

fn main() {
    let dex = Arc::new(DexFile::from_program(&program).unwrap());
    // run a main class, or invoke methods directly
}
```

There are four ways to get a program in, and they all land on the same canonical IR and the same interpreter:

- **Dex bytes or files** when the program already exists as dex.
- **Smali text** with `dalvikvm::smali!` when you want readable guest code inside your Rust source.
- **The IR builder** when your program generates guest code.
- **IR structs directly** when you want the raw tables.

## Errors stay honest

A guest exception surfaces in Rust as an `Err` naming the guest throwable. An unimplemented native fails by name with the full signature. Nothing returns a silent fake success, so an embedder can tell "guest said no" apart from "VM cannot do this yet".

## Where this fits

Developer tooling, command line binaries, backend utilities and test harnesses. Headless by design: there is no GUI and no Android framework underneath, and guest threads are serialized by a global lock in this beta.

## Calling guest methods

Running a `main` class is the simple case. Embedders usually want the other direction: host Rust calls a named guest method, passes arguments, and gets a return value or a guest exception back.

```rust
use dalvikvm::interp::execute_method;

let value = execute_method(&mut vm, &dex, "LCalc;", "add", &proto, &code, &[19, 23])?;
println!("add(19, 23) = {}", value as i32);
```

The `invoke_method` example shows this end to end, including a guest exception surfacing as a Rust `Err` instead of unwinding through your program. Guest failures stay guest failures.

## Threading model, plainly

In this beta, guest threads are serialized by a global lock. Guest code that spawns threads runs correctly, but one guest thread executes bytecode at a time. Host Rust threads can each own a VM. If your workload is one big guest program that assumes parallel guest threads for speed, measure before you commit to it. If your workload is many independent guest runs, one VM per host thread scales the normal way.

## Resource limits

Embedders running untrusted or semi-trusted dex can bound execution with an instruction budget. When the budget runs out, execution stops with a named error instead of spinning forever. Combined with named failures for unimplemented natives, that gives a sandbox shape: guest code gets the class library surface that exists, fails loudly outside it, and cannot run unbounded.

## What embedding does not give you

There is no JNI and no way to load guest native libraries. There is no Android framework: no activities, no intents, no UI. The class library is the Java-style core library surface the VM implements, and [Compatibility](compatibility.md) is the honest map of where that surface ends.

## Version and compatibility for embedders

Pin the git revision in Cargo.lock and treat a bump like any dependency upgrade: run your guest workloads, watch for named unimplemented natives, and read the changelog. The library and the binary are the same code, so a workload proven through the CLI behaves the same embedded.
