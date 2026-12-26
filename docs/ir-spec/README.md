# Canonical IR spec

Status: spec only, no code, beta.3 direction. Dex and smali frontends
lower into one canonical IR. No writers. The IR carries no offsets and
no pool indexes, branches are instruction indexes, references are
interned ids, linking is lazy.

Opcode-by-opcode mapping: [opcode-coverage.md](opcode-coverage.md).
218 of 218 standard mnemonics mapped, 19 custom fused variants
classified as non-input, 4 modern mnemonics flagged missing.

## Invariants

1. One instruction stream per method, addressed by instruction index.
   Branch, switch, and handler targets are instruction indexes, never
   code-unit offsets. Payloads (packed-switch, sparse-switch,
   fill-array-data) live in a per-method payload arena, referenced by
   `PayloadId`, and are not instructions.
2. No pool indexes anywhere. Every reference operand is an interned id:
   `StringId`, `TypeId`, `FieldId`, `MethodId`, and for the missing
   modern opcodes `ProtoId`, `CallSiteId`, `MethodHandleId`. The
   frontend interns from its own pools (dex) or names (smali), so both
   inputs produce comparable IR.
3. Width and encoding variants canonicalise at the frontend: move
   widths, const widths and shifts, goto widths, lit8 vs lit16, 2addr
   vs 3-operand, const-string vs jumbo. The IR value is final, nobody
   re-derives sign-extension downstream.
4. Wide values are a register pair named by the first register. No
   separate wide register file, no pair object.
5. Lazy linking: an interned id names a class, field, or method, it
   does not resolve it. Resolution, class init, and access checks
   happen at first execution of the instruction, exactly where dex
   semantics put them, not at load.
6. Method header stays metadata: register count, in/out counts,
   access flags, proto. It is not instructions.

## Missing kinds

There is no IR in the tree yet, so nothing below is missing from code,
these are the kinds the spec requires before frontend work starts.
From the coverage table, 31 instruction kinds cover the 218:

`Nop`, `Move`, `MoveResult`, `MoveException`, `Return`, `Const`,
`ConstString`, `ConstClass`, `Monitor`, `CheckCast`, `InstanceOf`,
`ArrayLength`, `NewInstance`, `NewArray`, `FilledNewArray`,
`FillArrayData`, `Throw`, `Goto`, `Switch`, `Cmp`, `If`, `ArrayLoad`,
`ArrayStore`, `InstanceFieldLoad`, `InstanceFieldStore`,
`StaticFieldLoad`, `StaticFieldStore`, `Invoke`, `Unary`, `Binary`,
`BinaryLit`.

Gaps that must be decided, in order:

1. Modern opcodes: `InvokePolymorphic`, `InvokeCustom`,
   `ConstMethodHandle`, `ConstMethodType`, plus `ProtoId`,
   `CallSiteId`, `MethodHandleId` interned kinds. The dex frontend
   accepts dex 038 and 039 today, which can legally contain
   `invoke-polymorphic` and `invoke-custom`, so this is a correctness
   gap, not a future nicety. Rejecting them in the frontend is a
   valid beta.3 call, silently mis-decoding them is not.
2. `RegList` shape for `Invoke` and `FilledNewArray`: inline fixed
   array of 5 plus count, or arena slice. See Performance flags.
3. Payload shapes: packed-switch (first key plus target list),
   sparse-switch (sorted key/target pairs), fill-array-data (element
   width plus raw elements). Targets inside payloads are instruction
   indexes, converted by the frontend.
4. Result plumbing: `MoveResult` stays an instruction (dex semantics,
   and smali has the same shape), the spec must state it is only
   valid immediately after `Invoke`, `FilledNewArray`, and the two
   missing invoke kinds, and frontends enforce it.
5. `CheckCast` is in-place with no dst, `InstanceOf` has a dst. Keep
   that asymmetry, do not normalise it away.
6. Fused variants 0xe3-0xf5 are not IR kinds. If fusion survives, it
   is a downstream pass with its own table.

## Leak check: annotation, debug, try

None of the three belongs in the instruction stream. Current tree
state, for reference: `CodeItem` carries `debug_info_off`, `tries`,
and `handlers` beside `insns` (`src/dex.rs`), handlers store code-unit
addresses and type pool indexes, annotations are parsed into
`EncodedAnnotation` with string type names and a `HashMap` of values.
The IR spec moves each to a side table keyed by instruction index or
by owning declaration, and strips every offset and pool index.

### Try/catch

- Side table per method: list of `{ start: InstrIndex, end: InstrIndex,
  handlers: [{ ty: Option<TypeId>, target: InstrIndex }] }`, end
  exclusive, handlers in source order, `ty: none` is catch-all and
  must be last. Handler order is semantics, first match wins, never
  sort or deduplicate.
- Dex ranges are code-unit `[start_addr, start_addr + insn_count)`.
  The frontend converts both ends to instruction indexes. A range
  boundary that lands mid-instruction or inside a payload is a
  frontend error, not something to round.
- Overlapping and nested ranges are legal and common. Keep them as
  written, resolution walks the table at throw time. Do not flatten
  into per-instruction handler lists in the canonical IR, that bloats
  every method for a cold path.
- `MoveException` is the only instruction-stream trace of a handler,
  and only as the handler's first instruction.
- Smali `.catch` / `.catchall` directives with labels lower to the
  same table. Label identity does not survive, only indexes do.

### Debug info

- Side table per method, cold: line entries `{ at: InstrIndex, line }`
  and local entries `{ reg, name: StringId, ty: TypeId, signature:
  Option<StringId>, start: InstrIndex, end: InstrIndex }`, covering
  dex `DBG_START_LOCAL`, `DBG_START_LOCAL_EXTENDED`, `DBG_END_LOCAL`,
  `DBG_RESTART_LOCAL`, `DBG_SET_PROLOGUE_END`, `DBG_SET_EPILOGUE_BEGIN`,
  and line advances. Prologue/epilogue markers are flags on the table,
  not instructions.
- Local identity is the register plus its live range. Two locals
  reusing one register are two entries, frontends must not merge them
  by name. `DBG_RESTART_LOCAL` reopens the previous entry for that
  register.
- Debug data is optional and droppable: a frontend may skip it
  entirely, but if it keeps any of it, indexes must be instruction
  indexes. Half-converted debug tables with code-unit addresses are
  the leak to refuse.
- Smali `.line`, `.local`, `.end local`, `.restart local`, `.param`
  lower to the same table.

### Annotations

- Declaration metadata, never instructions, never per-instruction.
  Attached to class, field, method, or parameter, in that owner's
  metadata. Parameter annotations are a per-method list aligned with
  the proto parameter list, with explicit empty slots.
- Values are encoded-value trees: primitives, string, type, field,
  enum, array, nested annotation, null, boolean. In IR terms every
  string, type, field, and enum reference inside a value is an
  interned id, element names are `StringId`s, and element order is
  preserved as written. A `HashMap` of elements loses order and is
  not a spec shape.
- Visibility (build, runtime, system) is part of the annotation and
  survives lowering. Runtime-visible annotations are observable
  through reflection, dropping them is a semantic change.
- Annotation defaults on annotation-type methods, and
  `dalvik.annotation.*` system annotations (throws, signature,
  enclosing class/method, inner class, member classes), are metadata
  the runtime already consumes. They lower with the rest, they do
  not become instructions.

### Other offset and pool-index leaks to refuse

- `debug_info_off`, `annotations_off`, `code_off`, handler `offset`,
  and `catch_all_addr` never cross the frontend boundary.
- Static initial values, class data, and encoded arrays are
  declaration metadata with interned references, same rule as
  annotation values.
- Source file name is a `StringId` on class metadata.

## Performance flags

Losing performance is not allowed, so every spec choice above is
flagged where it can cost, with the cheaper alternative.

1. Interned id vs pool index. An id that needs a hash lookup or a
   second indirection per execution is a regression against reading
   the pool directly. Cheaper: ids are dense u32 indexes into a
   per-runtime intern table, resolved reference cached beside the id
   after first link, so the hot path is one array read. The IR stays
   canonical, the cache is runtime state, not IR.
2. Lazy linking checks. A resolved-or-not test on every field access
   and invoke is a branch in the hot loop. Cheaper: patch on first
   link, either a resolved cache slot the instruction reads directly
   or a kind rewrite to a linked variant, so steady state has no
   check. The check must be predictable and free after warmup.
3. Instruction-index branches. Index arithmetic is cheaper than
   offset translation, this one is a win, keep it. The cost to avoid
   is a pc-to-index map consulted at runtime: conversion happens once
   in the frontend, never in the interpreter.
4. Operand shape boxing. A `Vec` per invoke, a boxed payload per
   switch, or an enum variant that forces the whole instruction to
   the size of its largest variant all cost allocation and cache
   density. Cheaper: fixed-size instruction, `RegList` inline as
   `[u16; 5]` plus count, range form as first plus count, switch and
   array payloads in one arena referenced by `PayloadId`, wide
   constants in the arena if inline `i64` inflates every instruction.
   Measure instruction size before locking the shape.
5. Canonicalising 2addr and lit forms. Free at runtime, done once in
   the frontend. The risk is the opposite: a canonical shape with
   more operands than the encoding had must not widen the instruction.
6. Side-table lookups. Try table is consulted only on throw, debug
   and annotation tables never in the hot loop. Keep them cold and
   out of the instruction stream, that is the point of the split.
   Handler resolution walks ranges in order, no per-instruction
   handler pointer to maintain.
7. Wide handling. Pair-by-first-register costs nothing. Splitting
   wide into two instructions, or boxing pairs, would. Keep wide as
   one instruction with a kind tag.
8. Fusion. The 0xe3-0xf5 fusions exist because dispatch is the cost.
   Canonical IR must not forbid a downstream fusion or predecode
   pass, and the spec should state the IR is the input to that pass,
   not the executed form. Losing fusion to canonicalisation is a
   performance regression by design, flag it in any implementation
   plan.
9. Move-result plumbing. Keeping `MoveResult` as an instruction
   costs one dispatch per call. Folding the result register into
   `Invoke` would save it but breaks dex and smali shape parity and
   complicates the missing invoke kinds. Keep it, and let the fusion
   pass eat it.
