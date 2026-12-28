# Canonical IR spec

Dex and smali are two spellings of the same program. dalvikvm makes that literal: both frontends lower into one canonical Program IR, and only the IR executes. There is no dex execution path and no smali execution path to drift apart.

## Invariants

- One instruction stream per method, addressed by instruction index. Branch, switch and handler targets are instruction indexes, never code-unit offsets. Payloads live in a per-method payload arena, referenced by id, and are not instructions.
- No pool indexes anywhere. Every reference operand is an interned id: string, type, field, method, and for modern opcodes proto, call-site and method-handle ids. The frontend interns from its own pools or names, so both inputs produce comparable IR.
- Width and encoding variants canonicalise at the frontend: move widths, const widths and shifts, goto widths, literal forms, two-address versus three-operand forms, string versus jumbo. The IR value is final; nobody re-derives sign-extension downstream.
- Wide values are a register pair named by the first register. No separate wide register file, no pair object.
- Linking is lazy. An interned id names a class, field or method; it does not resolve it. Resolution happens against the loaded program, so the same IR can link in different classpaths.

## Why canonical matters

One IR means one validator, one linker, one predecoder and one interpreter to make correct and fast. A bug fixed for dex is fixed for smali, builder and struct programs in the same commit. A performance improvement in the interpreter lifts every front door. That is the architectural bet of the whole project, and the reason the builder and struct front doors exist at all: they are not plugins, they produce the native format.

## Annotations, debug info and tries

Annotations, debug information and try ranges are generic IR data, not dex-specific side tables. Reflection reads parameter annotations from the same homes regardless of which frontend produced the program. Static initializers and annotation defaults have IR homes too, so smali and builder programs are not second-class.

## Modern invoke forms

Invoke-polymorphic and invoke-custom have IR homes with bootstrap, lambda, method-handle and call-site kinds. Forms the runtime cannot execute yet fail by name instead of being silently dropped at load time. The shape is present so coverage can grow without another IR redesign.

## No writers

There is no dex writer and no smali printer in dalvikvm, on purpose. The IR is an execution format, not a round-trip format. Guest tools writing dex or APK files during a run are guest programs doing file output, not a VM writer.

The full specification, including instruction kinds and the leak checks that keep offsets and pool indexes out, lives in the repository [docs/ir-spec](https://github.com/farhaanaliii/dalvikvm/blob/main/docs/ir-spec/README.md).

## Reading the full spec

This page is the user-facing summary. The repository spec carries instruction kinds, payload shapes and the leak checks that keep byte offsets and pool indexes out of the IR. If you are building programs through structs or the raw opcode path, read the full spec before depending on operand shapes.

## What this summary does not specify

Operand shapes for every instruction kind, payload layouts and the exact validation rules are in the repository spec linked above. Do not depend on undocumented struct fields across revisions; pin the git revision and treat IR changes as API changes until a stable release says otherwise.
