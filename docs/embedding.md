# Embedding in Rust

dalvikvm is a library first and a binary second. If your Rust program needs to execute dex, you do not shell out to anything: you load the program, build a VM, and call in.

## The smallest embed

Complete program, using the smali macro front door. It prints `hello`:

```rust
use std::sync::Arc;

fn main() {
    let dex = Arc::new(dalvikvm::smali!(r#"
.class public LHello;
.super Ljava/lang/Object;
.method public static main([Ljava/lang/String;)V
    .registers 2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
"#).unwrap());
    println!("loaded {} classes", dex.class_defs.len());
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

Fragment from the `invoke_method` example, where `vm`, `dex`, `proto` and `code` are already built:

```rust
let value = execute_method(&mut vm, &dex, "LCalc;", "add", &proto, &code, &[19, 23])?;
println!("add(19, 23) = {}", value as i32);
```

The `invoke_method` example shows this end to end, including a guest exception surfacing as a Rust `Err` instead of unwinding through your program. Guest failures stay guest failures.

## Threading model, plainly

In this beta, guest threads are serialized by a global lock. Guest code that spawns threads runs correctly, but one guest thread executes bytecode at a time. Host Rust threads can each own a separate `Vm`; do not share one `Vm` between threads. If your workload is one big guest program that assumes parallel guest threads for speed, measure before you commit to it. If your workload is many independent guest runs, one VM per host thread scales the normal way.

## Resource limits

Embedders can bound execution with `Vm::set_execution_budget`. When the budget runs out, execution aborts with `ExecutionBudgetExceeded`; catch it and call `Vm::reset_after_budget_abort` before reuse, as the library docs describe. A budget is not a security sandbox: guest code can still use exposed file, network and process-adjacent class-library surface with host privileges. Run hostile dex in an OS sandbox or separate process.

## What embedding does not give you

There is no JNI and no way to load guest native libraries. There is no Android framework: no activities, no intents, no UI. The class library is the Java-style core library surface the VM implements, and [Compatibility](compatibility.md) is the honest map of where that surface ends.

## Version and compatibility for embedders

Pin `rev` in `Cargo.toml` (and therefore `Cargo.lock`) and treat a bump like any dependency upgrade: run your guest workloads, watch for named unimplemented natives, and read the changelog. The library and the binary are the same code, so a workload proven through the CLI behaves the same embedded.
