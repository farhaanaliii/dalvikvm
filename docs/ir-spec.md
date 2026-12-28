<!-- Generated from docs-src/ir-spec.md by scripts/render-docs.py. Edit the template, not this file. -->

# Canonical IR spec

Dex and smali are two spellings of the same program.
dalvikvm makes that literal: on dev, both frontends lower
into one canonical Program IR, and only the IR executes.
There is no dex execution path and no smali execution path
to drift apart. Embedders build the same IR with
`ProgramBuilder` or from the structs directly. The beta.3 release has
no IR surface; this page describes dev work, unreleased.

This page is the user-facing summary. The full
specification, including instruction kinds, payload shapes
and the leak checks that keep offsets and pool indexes
out, lives in the repository
[docs/ir-spec](https://github.com/farhaanaliii/dalvikvm/blob/main/docs/ir-spec/README.md).
If you are building programs through structs or the raw
opcode path, read the full spec before depending on operand
shapes, and pin the git revision: IR changes are API
changes until a stable release says otherwise.

## Invariants

1. One instruction stream per method, addressed by
   instruction index. Branch, switch and handler targets
   are instruction indexes, never code-unit offsets.
   Payloads (packed-switch, sparse-switch, fill-array-data)
   live in a per-method payload arena, referenced by
   `PayloadId`, and are not instructions.

2. No pool indexes anywhere. Every reference operand is an
   interned id: `StringId`, `TypeId`, `FieldId`,
   `MethodId`, and for the modern opcodes `ProtoId`,
   `CallSiteId` and `MethodHandleId`. The frontend interns
   from its own pools (dex) or names (smali, builder), so
   both inputs produce comparable IR.

3. Width and encoding variants canonicalise at the
   frontend: move widths, const widths and shifts, goto
   widths, literal forms, two-address versus three-operand
   forms, const-string versus jumbo. The IR value is final;
   nobody re-derives sign-extension downstream.

4. Wide values are a register pair named by the first
   register. No separate wide register file, no pair
   object.

5. Linking is lazy. An interned id names a class, field or
   method; it does not resolve it. Resolution, class init
   and access checks happen at first execution of the
   instruction, exactly where dex semantics put them, not
   at load. The same IR can therefore link in different
   classpaths.

6. The method header stays metadata: register count, in and
   out counts, access flags, proto. It is not instructions.

## The program shape

A `Program` is interned tables plus class definitions:
strings, types, protos, fields, methods, method handles
and call sites, then `ClassDef` values carrying access,
superclass, interfaces, source file, fields and methods.
A `MethodDef` carries its reference, access and optional
`Code`: register, in and out counts, the instruction
stream, the payload arena, and the side tables below.
An `Insn` is an `Op` kind, an operand shape tag saying what
its source field means, a destination register, and an
auxiliary word carrying sub-operations, second registers
and width or invoke-kind tags where the central opcode
table says so.

The frozen `Op` has 35 instruction kinds: the 31 kinds that
cover the 218 standard mnemonics, plus the 4 modern kinds
`InvokePolymorphic`, `InvokeCustom`, `ConstMethodHandle`
and `ConstMethodType`. The kind names are the code names,
one name each:

`Nop`, `Move`, `MoveResult`, `MoveException`, `Return`,
`Const`, `ConstString`, `ConstClass`, `Monitor`,
`CheckCast`, `InstanceOf`, `ArrayLength`, `NewInstance`,
`NewArray`, `FilledNewArray`, `FillArrayData`, `Throw`,
`Goto`, `Switch`, `Compare`, `Branch`, `ArrayGet`,
`ArrayPut`, `InstanceGet`, `InstancePut`, `StaticGet`,
`StaticPut`, `Invoke`, `Unary`, `Binary`, `BinaryLit`,
`InvokePolymorphic`, `InvokeCustom`, `ConstMethodHandle`,
`ConstMethodType`.

Sub-operations live in the auxiliary word: which unary
conversion, which binary arithmetic, which branch
condition, which element type. That is how 35 kinds cover
218 mnemonics without 218 dispatch arms, and why the raw
builder path takes an IR opcode number plus an aux word
instead of a Dalvik opcode byte. See
[Opcode coverage](opcode-coverage.md) for the mapping.

A few shapes are deliberately asymmetric, because dex and
smali are: `CheckCast` is in place with no destination,
`InstanceOf` has one. `MoveResult` stays an instruction,
valid only immediately after `Invoke`, `FilledNewArray`
and the two modern invoke kinds, and frontends enforce it.
Normalising those away would break shape parity between
front doors for no gain.

## Why canonical matters

One IR means one validator, one linker, one predecoder and
one interpreter to make correct and fast. A bug fixed for
dex is fixed for smali, builder and struct programs in the
same commit. A performance improvement in the interpreter
lifts every front door. That is the architectural bet of
the whole project, and the reason the builder and struct
front doors exist at all: they are not plugins, they
produce the native format.

Canonicalisation is also what makes the coverage claim
checkable. Because every standard mnemonic lowers to a
named IR kind, [Opcode coverage](opcode-coverage.md) can
account for all 256 opcode byte values exactly, instead of
sampling.

## Side tables: tries, debug, annotations

None of the three belongs in the instruction stream. Each
is a side table keyed by instruction index or by owning
declaration, with every offset and pool index stripped at
the frontend boundary.

### Try and catch

A per-method list of ranges: start and end instruction
indexes, end exclusive, with handlers in source order. A
handler is an optional exception type id plus a target
instruction index; no type means catch-all, and catch-all
must be last. Handler order is semantics, first match
wins, never sorted or deduplicated. Overlapping and nested
ranges are legal and common, kept as written, and
resolution walks the table at throw time. A dex range
boundary that lands mid-instruction or inside a payload is
a frontend error, not something to round. `MoveException`
is the only instruction-stream trace of a handler, and only
as the handler's first instruction. Smali `.catch` and
`.catchall` directives with labels lower to the same table;
label identity does not survive, only indexes do.

### Debug info

A cold per-method table: line entries keyed by instruction
index, and local entries carrying register, name, type,
optional generic signature, and a live range of instruction
indexes. Prologue and epilogue markers are flags on the
table, not instructions. Local identity is the register
plus its live range: two locals reusing one register are
two entries, and frontends must not merge them by name.
Debug data is optional and droppable, but if a frontend
keeps any of it, indexes must be instruction indexes.
Half-converted debug tables with code-unit addresses are
the leak to refuse. Smali `.line`, `.local`, `.end local`,
`.restart local` and `.param` lower to the same table.

### Annotations

Declaration metadata, never instructions, never
per-instruction: attached to class, field, method or
parameter in that owner's metadata. Parameter annotations
are a per-method list aligned with the proto parameter
list, with explicit empty slots, which is how reflection
reads them back through `Method.getParameterAnnotations`
and `Constructor.getParameterAnnotations` regardless of
which frontend produced the program.

Values are encoded-value trees: primitives, string, type,
field, enum, array, nested annotation, null, boolean.
Every reference inside a value is an interned id, element
names are string ids, and element order is preserved as
written. Visibility (build, runtime, system) is part of the
annotation and survives lowering, because runtime-visible
annotations are observable through reflection and dropping
them is a semantic change. Annotation defaults, static
field initial values, and method handle and method type
annotation values all have typed IR homes from both
frontends, so smali and builder programs are not
second-class. The builder is the one exception today: it
does not emit annotations yet, and says so.

## Modern invoke forms

Invoke-polymorphic and invoke-custom have IR homes with
bootstrap, lambda, method-handle and call-site kinds.
Bootstrap methods returning a call site with a target
handle, and `LambdaMetafactory` sites with captured
arguments, execute. Forms the runtime cannot execute yet
fail by name instead of being silently dropped at load
time. The shape is present so coverage can grow without
another IR redesign. Call-site and method-handle contents
are method and class metadata, never instruction operands
beyond the id.

## Validation

One central validator checks every program, whichever door
built it: descriptors, register counts, branch and handler
targets, try ranges, payload references, operand shapes
and sub-operation ranges. `Program::validate` runs it
directly, `ProgramBuilder::build` runs it before returning,
and `DexFile::from_program` validates definitions again
before linking. An invalid program is rejected by name,
naming the class, method and problem. There is no
builder-specific legality and no frontend-specific
execution path for an invalid shape to slip through.

## Performance shape

The spec choices are flagged where they can cost, because
losing performance is not allowed:

- Interned ids are dense indexes into a per-runtime intern
  table, with the resolved reference cached beside the id
  after first link, so the hot path is one array read. The
  IR stays canonical; the cache is runtime state, not IR.
- Lazy linking patches on first link, so steady state has
  no resolved-or-not check in the hot loop.
- Instruction-index branches are cheaper than offset
  translation, and conversion happens once in the frontend,
  never in the interpreter.
- Instructions are fixed-size, register lists are inline,
  and switch and array payloads live in one arena
  referenced by id, so no invoke allocates a vector and no
  payload is boxed per switch.
- Try, debug and annotation tables are cold and stay out
  of the instruction stream. Handler resolution walks
  ranges in order, on throw only.
- The IR is the input to predecoding and fusion, not the
  executed form. Fused variants are a downstream pass with
  their own table, so canonicalisation cannot forbid the
  optimizations the interpreter already has.

## No writers

There is no dex writer and no smali printer in dalvikvm, on
purpose. The IR is an execution format, not a round-trip
format: it carries no offsets to write back and no pool
layout to reproduce. Guest tools writing dex or APK files
during a run are guest programs doing file output, not a
VM writer.

## What this summary does not specify

Operand shapes for every instruction kind, payload layouts
and the exact validation rules are in the repository spec
linked above. Do not depend on undocumented struct fields
across revisions; pin the git revision and treat IR changes
as API changes until a stable release says otherwise.
