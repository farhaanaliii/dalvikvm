# IR builder

Dex and smali are not the only front doors. You can build a program in Rust and execute it with no dex file and no smali text anywhere.

## Fluent builder

Complete builder program from the `hello_builder` example, minus its shared run helper:

```rust
use std::sync::Arc;
use dalvikvm::dex::DexFile;
use dalvikvm::ir::{Access, ProgramBuilder};

fn main() {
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
    let program = builder.build().unwrap();
    let _dex = Arc::new(DexFile::from_program(&program).unwrap());
}
```

Descriptors are typed, references are interned for you, labels and try ranges are builder state, and validation is central: an invalid program is rejected by name at build time, not discovered mid-run.

## Direct structs

The builder wraps plain structs: `Program`, `ClassDef`, `MethodDef`, instructions with interned ids. Branch targets are instruction indexes, never byte offsets, and there are no pool indexes anywhere in the IR. That is the same shape the dex and smali frontends produce, specified in the [Canonical IR spec](ir-spec.md).

## Raw opcode escape hatch

When a typed helper does not cover an instruction, `raw` takes an opcode number with its operands and validates against the same central opcode table. Unknown opcodes and bad operand shapes are rejected by name. It is an escape hatch, not a second IR.

## No writers, on purpose

There is no dex writer and no smali printer in dalvikvm. The VM reads, builds and executes; it does not emit bytecode. That is different from guest tools such as D8 or apksigner writing files while they run: those writes are the guest program's, not a VM writer API.

## Why build programs instead of writing dex

Dex is a file format for shipping compiled code. If your Rust program is generating the guest program at runtime, writing dex bytes just to parse them back is wasted work and a second place for bugs. The builder goes straight to the canonical IR the interpreter executes, with the same validation the dex and smali frontends get.

Typical shapes:

- A rules engine that compiles user rules into guest methods.
- A test harness that generates guest programs per case.
- A code generator that targets the VM instead of a file.
- Protected logic shipped as IR built at runtime, with no dex or smali text on disk.

## Validation is central and early

Descriptors, register counts, branch targets, try ranges and operand shapes are checked when the program is built, by one central validator shared by every front door. An invalid program fails at build time with the problem named. It does not fail halfway through execution with a corrupted frame, and the builder does not have its own private idea of what is legal.

## Labels, tries and payloads

The builder tracks labels so you branch to names, not instruction numbers you counted by hand. Try ranges and catch handlers are builder state attached to the method. Switch and fill-array payloads are built through typed helpers instead of hand-packed tables. All of it lowers to the same IR payload arena the dex frontend produces.

## Choosing a front door

| Front door | Use it when |
| --- | --- |
| Dex file or bytes | The program already exists as dex |
| Smali text or macro | You want readable guest code in source |
| Fluent builder | Rust generates the program |
| Direct structs | You want the raw tables, no sugar |
| Raw opcode | One instruction has no typed helper yet |

They are not five VMs. They are five ways into one IR and one interpreter, which is why a builder program and a dex program behave the same once running.

## Debugging a built program

Validation errors name the class, method and operand problem at build time. Runtime failures name the guest throwable or the unimplemented native with its full signature. Between those two, a generated program rarely fails silently: either it was never legal, or the missing surface is named exactly.
