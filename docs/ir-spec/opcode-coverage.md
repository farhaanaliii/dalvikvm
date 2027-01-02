# Opcode coverage checklist

Status: spec only, no code. Base checked against the `Opcode` enum in
`crates/dalvikvm-ir/src/opcode.rs` on dev. Direction: dex and smali frontends lower into one
canonical IR, no writers, IR carries no offsets or pool indexes, branches
are instruction indexes, references are interned ids, linking is lazy.

## Count reconciliation

- `Opcode` enum variants: 194, collapsed by width family.
- Standard Dalvik mnemonics, 0x00 to 0xe2: 218. Every one is a row below.
- Custom fused variants, 0xe3 to 0xf5: 19. Not Dalvik mnemonics, not
  frontend input, listed separately below.
- Modern mnemonics, 0xfa to 0xff: 6 rows below, 4 IR kinds.
- Internal modern remap values 0xf6 to 0xf9 in the interpreter enum:
  not dex input values. 218 + 9 unused + 19 fused + 4 remap + 6 modern
  accounts for all 256 opcode byte values.
- Unused opcode space in 0x00 to 0xe2: 0x3e-0x43, 0x73, 0x79, 0x7a
  (9 values). Frontends reject them, they have no IR kind.
- Payload pseudo-instructions share opcode byte 0x00 with idents
  0x0100 (packed-switch), 0x0200 (sparse-switch), 0x0300 (fill-array-data).
  They are not `nop` and not instructions: frontends consume them into the
  payload arena and they never appear in the IR stream. A payload ident
  with no referencing instruction, or a reference landing mid-payload, is
  a frontend error.
- Quickened opcodes (odex `*-quick`, `execute-inline`, and friends) are
  not in the enum and must not enter the IR. A frontend that meets one
  rejects it or de-quickens it to the standard mnemonic first. Quickening
  is a runtime cache concern, see Performance flags in the README.

## Modern mnemonics

Dex 038+ defines six mnemonics. The frozen IR `Op` in
`src/ir/mod.rs` has 4 modern kinds for them, so they are not rows in
the 218 below: 31 kinds cover the 218, plus 4 modern kinds is 35
kinds total. The interpreter enum remaps them to internal values
0xf6 to 0xf9; those values are not dex input.

| Opcode | Mnemonic | Format | Required IR shape | Note |
| --- | --- | --- | --- | --- |
| 0xfa | `invoke-polymorphic` | 45cc | `InvokePolymorphic { method: MethodId, proto: ProtoId, regs: RegList }` | two pool refs, both become interned ids |
| 0xfb | `invoke-polymorphic/range` | 4rcc | `InvokePolymorphic { method: MethodId, proto: ProtoId, regs: RegRange }` | range form of invoke-polymorphic |
| 0xfc | `invoke-custom` | 35c | `InvokeCustom { call_site: CallSiteId, regs: RegList }` | call-site item holds bootstrap method handle plus args |
| 0xfd | `invoke-custom/range` | 3rc | `InvokeCustom { call_site: CallSiteId, regs: RegRange }` | range form of invoke-custom |
| 0xfe | `const-method-handle` | 21c | `ConstMethodHandle { dst, handle: MethodHandleId }` | handle kind plus field/method ref |
| 0xff | `const-method-type` | 21c | `ConstMethodType { dst, proto: ProtoId }` | |

Supporting interned id kinds these need: `ProtoId`, `CallSiteId`,
`MethodHandleId`, alongside `StringId`, `TypeId`, `FieldId`, `MethodId`.
Call-site and method-handle contents (bootstrap arguments, encoded
values) are method/class metadata, never instruction operands beyond the id.

## The 218

Operand names: `dst`/`src`/`a`/`b`/`reg`/`array`/`index`/`object`/`size`
are register numbers (u16). Wide values occupy a register pair named by
its first register. `target` is an instruction index into the same
method's IR stream. `RegList` is at most 5 registers, `RegRange` is
`{ first, count }`. `PayloadId` indexes the method payload arena.
Width variants of one mnemonic family (move/from16, const/16,
goto/32, lit8 vs lit16, 2addr) canonicalise to one IR shape, the
frontend does the sign-extension and shifting, the IR value is final.

| Opcode | Mnemonic | Dex format | IR kind and operand shape | Note |
| --- | --- | --- | --- | --- |
| 0x00 | `nop` | 10x | `Nop {}` | payload idents 0x0100/0200/0300 are not nop, see payloads |
| 0x01 | `move` | 12x | `Move { kind: Word, dst, src }` |  |
| 0x02 | `move/from16` | 22x | `Move { kind: Word, dst, src }` |  |
| 0x03 | `move/16` | 32x | `Move { kind: Word, dst, src }` |  |
| 0x04 | `move-wide` | 12x | `Move { kind: Wide, dst, src }` | dst/src are wide pairs |
| 0x05 | `move-wide/from16` | 22x | `Move { kind: Wide, dst, src }` | dst/src are wide pairs |
| 0x06 | `move-wide/16` | 32x | `Move { kind: Wide, dst, src }` | dst/src are wide pairs |
| 0x07 | `move-object` | 12x | `Move { kind: Object, dst, src }` |  |
| 0x08 | `move-object/from16` | 22x | `Move { kind: Object, dst, src }` |  |
| 0x09 | `move-object/16` | 32x | `Move { kind: Object, dst, src }` |  |
| 0x0a | `move-result` | 11x | `MoveResult { kind: Word, dst }` | must follow invoke/filled-new-array |
| 0x0b | `move-result-wide` | 11x | `MoveResult { kind: Wide, dst }` | dst is a wide pair |
| 0x0c | `move-result-object` | 11x | `MoveResult { kind: Object, dst }` |  |
| 0x0d | `move-exception` | 11x | `MoveException { dst }` | only valid at handler entry |
| 0x0e | `return-void` | 10x | `Return { kind: Void, src: none }` |  |
| 0x0f | `return` | 11x | `Return { kind: Word, src }` |  |
| 0x10 | `return-wide` | 11x | `Return { kind: Wide, src }` | src is a wide pair |
| 0x11 | `return-object` | 11x | `Return { kind: Object, src }` |  |
| 0x12 | `const/4` | 11n | `Const { dst, value: i64 }` | sign-extended 4-bit, canonicalised |
| 0x13 | `const/16` | 21s | `Const { dst, value: i64 }` | sign-extended 16-bit |
| 0x14 | `const` | 31i | `Const { dst, value: i64 }` | 32-bit bits preserved, sign-extended |
| 0x15 | `const/high16` | 21h | `Const { dst, value: i64 }` | value already shifted <<16 |
| 0x16 | `const-wide/16` | 21s | `Const { dst, value: i64 }` | wide pair, sign-extended 16-bit |
| 0x17 | `const-wide/32` | 31i | `Const { dst, value: i64 }` | wide pair, sign-extended 32-bit |
| 0x18 | `const-wide` | 51l | `Const { dst, value: i64 }` | wide pair, full 64-bit |
| 0x19 | `const-wide/high16` | 21h | `Const { dst, value: i64 }` | wide pair, value already shifted <<48 |
| 0x1a | `const-string` | 21c | `ConstString { dst, string: StringId }` | interned id, no pool index |
| 0x1b | `const-string/jumbo` | 31c | `ConstString { dst, string: StringId }` | same IR as const-string |
| 0x1c | `const-class` | 21c | `ConstClass { dst, ty: TypeId }` | lazy linking |
| 0x1d | `monitor-enter` | 11x | `Monitor { op: Enter, reg }` |  |
| 0x1e | `monitor-exit` | 11x | `Monitor { op: Exit, reg }` |  |
| 0x1f | `check-cast` | 21c | `CheckCast { reg, ty: TypeId }` | in place, no dst |
| 0x20 | `instance-of` | 22c | `InstanceOf { dst, src, ty: TypeId }` |  |
| 0x21 | `array-length` | 12x | `ArrayLength { dst, array }` |  |
| 0x22 | `new-instance` | 21c | `NewInstance { dst, ty: TypeId }` | lazy linking |
| 0x23 | `new-array` | 22c | `NewArray { dst, size, ty: TypeId }` | ty is the array type |
| 0x24 | `filled-new-array` | 35c | `FilledNewArray { ty: TypeId, regs: RegList }` | result via move-result-object, max 5 regs |
| 0x25 | `filled-new-array/range` | 3rc | `FilledNewArray { ty: TypeId, regs: RegRange }` | result via move-result-object |
| 0x26 | `fill-array-data` | 31t | `FillArrayData { array, payload: PayloadId }` | payload in side arena, no offset |
| 0x27 | `throw` | 11x | `Throw { reg }` |  |
| 0x28 | `goto` | 10t | `Goto { target: InstrIndex }` |  |
| 0x29 | `goto/16` | 20t | `Goto { target: InstrIndex }` | same IR as goto |
| 0x2a | `goto/32` | 30t | `Goto { target: InstrIndex }` | same IR as goto |
| 0x2b | `packed-switch` | 31t | `Switch { reg, payload: PayloadId }` | payload: first_key + targets as InstrIndex list |
| 0x2c | `sparse-switch` | 31t | `Switch { reg, payload: PayloadId }` | payload: sorted (key, InstrIndex) pairs |
| 0x2d | `cmpl-float` | 23x | `Compare { op: CmplFloat, dst, a, b }` | wide src pairs for double/long |
| 0x2e | `cmpg-float` | 23x | `Compare { op: CmpgFloat, dst, a, b }` | wide src pairs for double/long |
| 0x2f | `cmpl-double` | 23x | `Compare { op: CmplDouble, dst, a, b }` | wide src pairs for double/long |
| 0x30 | `cmpg-double` | 23x | `Compare { op: CmpgDouble, dst, a, b }` | wide src pairs for double/long |
| 0x31 | `cmp-long` | 23x | `Compare { op: CmpLong, dst, a, b }` | wide src pairs for double/long |
| 0x32 | `if-eq` | 22t | `Branch { cond: Eq, a, b, target: InstrIndex }` |  |
| 0x33 | `if-ne` | 22t | `Branch { cond: Ne, a, b, target: InstrIndex }` |  |
| 0x34 | `if-lt` | 22t | `Branch { cond: Lt, a, b, target: InstrIndex }` |  |
| 0x35 | `if-ge` | 22t | `Branch { cond: Ge, a, b, target: InstrIndex }` |  |
| 0x36 | `if-gt` | 22t | `Branch { cond: Gt, a, b, target: InstrIndex }` |  |
| 0x37 | `if-le` | 22t | `Branch { cond: Le, a, b, target: InstrIndex }` |  |
| 0x38 | `if-eqz` | 21t | `Branch { cond: Eqz, a, b: none, target: InstrIndex }` | compare against zero |
| 0x39 | `if-nez` | 21t | `Branch { cond: Nez, a, b: none, target: InstrIndex }` | compare against zero |
| 0x3a | `if-ltz` | 21t | `Branch { cond: Ltz, a, b: none, target: InstrIndex }` | compare against zero |
| 0x3b | `if-gez` | 21t | `Branch { cond: Gez, a, b: none, target: InstrIndex }` | compare against zero |
| 0x3c | `if-gtz` | 21t | `Branch { cond: Gtz, a, b: none, target: InstrIndex }` | compare against zero |
| 0x3d | `if-lez` | 21t | `Branch { cond: Lez, a, b: none, target: InstrIndex }` | compare against zero |
| 0x44 | `aget` | 23x | `ArrayGet { elem: Word, dst, array, index }` |  |
| 0x45 | `aget-wide` | 23x | `ArrayGet { elem: Wide, dst, array, index }` | wide dst is a pair |
| 0x46 | `aget-object` | 23x | `ArrayGet { elem: Object, dst, array, index }` |  |
| 0x47 | `aget-boolean` | 23x | `ArrayGet { elem: Boolean, dst, array, index }` |  |
| 0x48 | `aget-byte` | 23x | `ArrayGet { elem: Byte, dst, array, index }` |  |
| 0x49 | `aget-char` | 23x | `ArrayGet { elem: Char, dst, array, index }` |  |
| 0x4a | `aget-short` | 23x | `ArrayGet { elem: Short, dst, array, index }` |  |
| 0x4b | `aput` | 23x | `ArrayPut { elem: Word, src, array, index }` |  |
| 0x4c | `aput-wide` | 23x | `ArrayPut { elem: Wide, src, array, index }` | wide src is a pair |
| 0x4d | `aput-object` | 23x | `ArrayPut { elem: Object, src, array, index }` |  |
| 0x4e | `aput-boolean` | 23x | `ArrayPut { elem: Boolean, src, array, index }` |  |
| 0x4f | `aput-byte` | 23x | `ArrayPut { elem: Byte, src, array, index }` |  |
| 0x50 | `aput-char` | 23x | `ArrayPut { elem: Char, src, array, index }` |  |
| 0x51 | `aput-short` | 23x | `ArrayPut { elem: Short, src, array, index }` |  |
| 0x52 | `iget` | 22c | `InstanceGet { elem: Word, dst, object, field: FieldId }` | lazy linking |
| 0x53 | `iget-wide` | 22c | `InstanceGet { elem: Wide, dst, object, field: FieldId }` | lazy linking |
| 0x54 | `iget-object` | 22c | `InstanceGet { elem: Object, dst, object, field: FieldId }` | lazy linking |
| 0x55 | `iget-boolean` | 22c | `InstanceGet { elem: Boolean, dst, object, field: FieldId }` | lazy linking |
| 0x56 | `iget-byte` | 22c | `InstanceGet { elem: Byte, dst, object, field: FieldId }` | lazy linking |
| 0x57 | `iget-char` | 22c | `InstanceGet { elem: Char, dst, object, field: FieldId }` | lazy linking |
| 0x58 | `iget-short` | 22c | `InstanceGet { elem: Short, dst, object, field: FieldId }` | lazy linking |
| 0x59 | `iput` | 22c | `InstancePut { elem: Word, src, object, field: FieldId }` | lazy linking |
| 0x5a | `iput-wide` | 22c | `InstancePut { elem: Wide, src, object, field: FieldId }` | lazy linking |
| 0x5b | `iput-object` | 22c | `InstancePut { elem: Object, src, object, field: FieldId }` | lazy linking |
| 0x5c | `iput-boolean` | 22c | `InstancePut { elem: Boolean, src, object, field: FieldId }` | lazy linking |
| 0x5d | `iput-byte` | 22c | `InstancePut { elem: Byte, src, object, field: FieldId }` | lazy linking |
| 0x5e | `iput-char` | 22c | `InstancePut { elem: Char, src, object, field: FieldId }` | lazy linking |
| 0x5f | `iput-short` | 22c | `InstancePut { elem: Short, src, object, field: FieldId }` | lazy linking |
| 0x60 | `sget` | 21c | `StaticGet { elem: Word, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x61 | `sget-wide` | 21c | `StaticGet { elem: Wide, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x62 | `sget-object` | 21c | `StaticGet { elem: Object, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x63 | `sget-boolean` | 21c | `StaticGet { elem: Boolean, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x64 | `sget-byte` | 21c | `StaticGet { elem: Byte, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x65 | `sget-char` | 21c | `StaticGet { elem: Char, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x66 | `sget-short` | 21c | `StaticGet { elem: Short, dst, field: FieldId }` | lazy linking, class init on first use |
| 0x67 | `sput` | 21c | `StaticPut { elem: Word, src, field: FieldId }` | lazy linking, class init on first use |
| 0x68 | `sput-wide` | 21c | `StaticPut { elem: Wide, src, field: FieldId }` | lazy linking, class init on first use |
| 0x69 | `sput-object` | 21c | `StaticPut { elem: Object, src, field: FieldId }` | lazy linking, class init on first use |
| 0x6a | `sput-boolean` | 21c | `StaticPut { elem: Boolean, src, field: FieldId }` | lazy linking, class init on first use |
| 0x6b | `sput-byte` | 21c | `StaticPut { elem: Byte, src, field: FieldId }` | lazy linking, class init on first use |
| 0x6c | `sput-char` | 21c | `StaticPut { elem: Char, src, field: FieldId }` | lazy linking, class init on first use |
| 0x6d | `sput-short` | 21c | `StaticPut { elem: Short, src, field: FieldId }` | lazy linking, class init on first use |
| 0x6e | `invoke-virtual` | 35c | `Invoke { kind: Virtual, method: MethodId, regs: RegList }` | lazy linking, result via move-result* |
| 0x6f | `invoke-super` | 35c | `Invoke { kind: Super, method: MethodId, regs: RegList }` | lazy linking, result via move-result* |
| 0x70 | `invoke-direct` | 35c | `Invoke { kind: Direct, method: MethodId, regs: RegList }` | lazy linking, result via move-result* |
| 0x71 | `invoke-static` | 35c | `Invoke { kind: Static, method: MethodId, regs: RegList }` | lazy linking, result via move-result* |
| 0x72 | `invoke-interface` | 35c | `Invoke { kind: Interface, method: MethodId, regs: RegList }` | lazy linking, result via move-result* |
| 0x74 | `invoke-virtual/range` | 3rc | `Invoke { kind: Virtual, method: MethodId, regs: RegRange }` | lazy linking, result via move-result* |
| 0x75 | `invoke-super/range` | 3rc | `Invoke { kind: Super, method: MethodId, regs: RegRange }` | lazy linking, result via move-result* |
| 0x76 | `invoke-direct/range` | 3rc | `Invoke { kind: Direct, method: MethodId, regs: RegRange }` | lazy linking, result via move-result* |
| 0x77 | `invoke-static/range` | 3rc | `Invoke { kind: Static, method: MethodId, regs: RegRange }` | lazy linking, result via move-result* |
| 0x78 | `invoke-interface/range` | 3rc | `Invoke { kind: Interface, method: MethodId, regs: RegRange }` | lazy linking, result via move-result* |
| 0x7b | `neg-int` | 12x | `Unary { op: NegInt, dst, src }` | wide dst/src where the type is long/double |
| 0x7c | `not-int` | 12x | `Unary { op: NotInt, dst, src }` | wide dst/src where the type is long/double |
| 0x7d | `neg-long` | 12x | `Unary { op: NegLong, dst, src }` | wide dst/src where the type is long/double |
| 0x7e | `not-long` | 12x | `Unary { op: NotLong, dst, src }` | wide dst/src where the type is long/double |
| 0x7f | `neg-float` | 12x | `Unary { op: NegFloat, dst, src }` | wide dst/src where the type is long/double |
| 0x80 | `neg-double` | 12x | `Unary { op: NegDouble, dst, src }` | wide dst/src where the type is long/double |
| 0x81 | `int-to-long` | 12x | `Unary { op: IntToLong, dst, src }` | wide dst/src where the type is long/double |
| 0x82 | `int-to-float` | 12x | `Unary { op: IntToFloat, dst, src }` | wide dst/src where the type is long/double |
| 0x83 | `int-to-double` | 12x | `Unary { op: IntToDouble, dst, src }` | wide dst/src where the type is long/double |
| 0x84 | `long-to-int` | 12x | `Unary { op: LongToInt, dst, src }` | wide dst/src where the type is long/double |
| 0x85 | `long-to-float` | 12x | `Unary { op: LongToFloat, dst, src }` | wide dst/src where the type is long/double |
| 0x86 | `long-to-double` | 12x | `Unary { op: LongToDouble, dst, src }` | wide dst/src where the type is long/double |
| 0x87 | `float-to-int` | 12x | `Unary { op: FloatToInt, dst, src }` | wide dst/src where the type is long/double |
| 0x88 | `float-to-long` | 12x | `Unary { op: FloatToLong, dst, src }` | wide dst/src where the type is long/double |
| 0x89 | `float-to-double` | 12x | `Unary { op: FloatToDouble, dst, src }` | wide dst/src where the type is long/double |
| 0x8a | `double-to-int` | 12x | `Unary { op: DoubleToInt, dst, src }` | wide dst/src where the type is long/double |
| 0x8b | `double-to-long` | 12x | `Unary { op: DoubleToLong, dst, src }` | wide dst/src where the type is long/double |
| 0x8c | `double-to-float` | 12x | `Unary { op: DoubleToFloat, dst, src }` | wide dst/src where the type is long/double |
| 0x8d | `int-to-byte` | 12x | `Unary { op: IntToByte, dst, src }` | wide dst/src where the type is long/double |
| 0x8e | `int-to-char` | 12x | `Unary { op: IntToChar, dst, src }` | wide dst/src where the type is long/double |
| 0x8f | `int-to-short` | 12x | `Unary { op: IntToShort, dst, src }` | wide dst/src where the type is long/double |
| 0x90 | `add-int` | 23x | `Binary { op: AddInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x91 | `sub-int` | 23x | `Binary { op: SubInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x92 | `mul-int` | 23x | `Binary { op: MulInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x93 | `div-int` | 23x | `Binary { op: DivInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x94 | `rem-int` | 23x | `Binary { op: RemInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x95 | `and-int` | 23x | `Binary { op: AndInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x96 | `or-int` | 23x | `Binary { op: OrInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x97 | `xor-int` | 23x | `Binary { op: XorInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x98 | `shl-int` | 23x | `Binary { op: ShlInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x99 | `shr-int` | 23x | `Binary { op: ShrInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9a | `ushr-int` | 23x | `Binary { op: UshrInt, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9b | `add-long` | 23x | `Binary { op: AddLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9c | `sub-long` | 23x | `Binary { op: SubLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9d | `mul-long` | 23x | `Binary { op: MulLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9e | `div-long` | 23x | `Binary { op: DivLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0x9f | `rem-long` | 23x | `Binary { op: RemLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa0 | `and-long` | 23x | `Binary { op: AndLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa1 | `or-long` | 23x | `Binary { op: OrLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa2 | `xor-long` | 23x | `Binary { op: XorLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa3 | `shl-long` | 23x | `Binary { op: ShlLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa4 | `shr-long` | 23x | `Binary { op: ShrLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa5 | `ushr-long` | 23x | `Binary { op: UshrLong, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa6 | `add-float` | 23x | `Binary { op: AddFloat, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa7 | `sub-float` | 23x | `Binary { op: SubFloat, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa8 | `mul-float` | 23x | `Binary { op: MulFloat, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xa9 | `div-float` | 23x | `Binary { op: DivFloat, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xaa | `rem-float` | 23x | `Binary { op: RemFloat, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xab | `add-double` | 23x | `Binary { op: AddDouble, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xac | `sub-double` | 23x | `Binary { op: SubDouble, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xad | `mul-double` | 23x | `Binary { op: MulDouble, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xae | `div-double` | 23x | `Binary { op: DivDouble, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xaf | `rem-double` | 23x | `Binary { op: RemDouble, dst, a, b }` | wide pairs for long/double, shift count is Word |
| 0xb0 | `add-int/2addr` | 12x | `Binary { op: AddInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb1 | `sub-int/2addr` | 12x | `Binary { op: SubInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb2 | `mul-int/2addr` | 12x | `Binary { op: MulInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb3 | `div-int/2addr` | 12x | `Binary { op: DivInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb4 | `rem-int/2addr` | 12x | `Binary { op: RemInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb5 | `and-int/2addr` | 12x | `Binary { op: AndInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb6 | `or-int/2addr` | 12x | `Binary { op: OrInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb7 | `xor-int/2addr` | 12x | `Binary { op: XorInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb8 | `shl-int/2addr` | 12x | `Binary { op: ShlInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xb9 | `shr-int/2addr` | 12x | `Binary { op: ShrInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xba | `ushr-int/2addr` | 12x | `Binary { op: UshrInt, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xbb | `add-long/2addr` | 12x | `Binary { op: AddLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xbc | `sub-long/2addr` | 12x | `Binary { op: SubLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xbd | `mul-long/2addr` | 12x | `Binary { op: MulLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xbe | `div-long/2addr` | 12x | `Binary { op: DivLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xbf | `rem-long/2addr` | 12x | `Binary { op: RemLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc0 | `and-long/2addr` | 12x | `Binary { op: AndLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc1 | `or-long/2addr` | 12x | `Binary { op: OrLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc2 | `xor-long/2addr` | 12x | `Binary { op: XorLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc3 | `shl-long/2addr` | 12x | `Binary { op: ShlLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc4 | `shr-long/2addr` | 12x | `Binary { op: ShrLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc5 | `ushr-long/2addr` | 12x | `Binary { op: UshrLong, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc6 | `add-float/2addr` | 12x | `Binary { op: AddFloat, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc7 | `sub-float/2addr` | 12x | `Binary { op: SubFloat, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc8 | `mul-float/2addr` | 12x | `Binary { op: MulFloat, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xc9 | `div-float/2addr` | 12x | `Binary { op: DivFloat, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xca | `rem-float/2addr` | 12x | `Binary { op: RemFloat, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xcb | `add-double/2addr` | 12x | `Binary { op: AddDouble, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xcc | `sub-double/2addr` | 12x | `Binary { op: SubDouble, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xcd | `mul-double/2addr` | 12x | `Binary { op: MulDouble, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xce | `div-double/2addr` | 12x | `Binary { op: DivDouble, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xcf | `rem-double/2addr` | 12x | `Binary { op: RemDouble, dst, a: dst, b: src }` | canonicalised to 3-operand form |
| 0xd0 | `add-int/lit16` | 22s | `BinaryLit { op: AddInt, dst, src, lit: i16 }` |  |
| 0xd1 | `rsub-int` | 22s | `BinaryLit { op: RsubInt, dst, src, lit: i16 }` | lit - src, not src - lit |
| 0xd2 | `mul-int/lit16` | 22s | `BinaryLit { op: MulInt, dst, src, lit: i16 }` |  |
| 0xd3 | `div-int/lit16` | 22s | `BinaryLit { op: DivInt, dst, src, lit: i16 }` |  |
| 0xd4 | `rem-int/lit16` | 22s | `BinaryLit { op: RemInt, dst, src, lit: i16 }` |  |
| 0xd5 | `and-int/lit16` | 22s | `BinaryLit { op: AndInt, dst, src, lit: i16 }` |  |
| 0xd6 | `or-int/lit16` | 22s | `BinaryLit { op: OrInt, dst, src, lit: i16 }` |  |
| 0xd7 | `xor-int/lit16` | 22s | `BinaryLit { op: XorInt, dst, src, lit: i16 }` |  |
| 0xd8 | `add-int/lit8` | 22b | `BinaryLit { op: AddInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xd9 | `rsub-int/lit8` | 22b | `BinaryLit { op: RsubInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xda | `mul-int/lit8` | 22b | `BinaryLit { op: MulInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xdb | `div-int/lit8` | 22b | `BinaryLit { op: DivInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xdc | `rem-int/lit8` | 22b | `BinaryLit { op: RemInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xdd | `and-int/lit8` | 22b | `BinaryLit { op: AndInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xde | `or-int/lit8` | 22b | `BinaryLit { op: OrInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xdf | `xor-int/lit8` | 22b | `BinaryLit { op: XorInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xe0 | `shl-int/lit8` | 22b | `BinaryLit { op: ShlInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xe1 | `shr-int/lit8` | 22b | `BinaryLit { op: ShrInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |
| 0xe2 | `ushr-int/lit8` | 22b | `BinaryLit { op: UshrInt, dst, src, lit: i16 }` | 8-bit lit sign-extended to i16 in IR |

## Custom fused variants, not frontend input

0xe3-0xee `add-lit-if-*` (12), 0xef-0xf0 `iget-if-eqz/nez`,
0xf1 `iget-return`, 0xf2-0xf3 `sget-if-eqz/nez`, 0xf4 `sget-return`,
0xf5 `const-return`. These are interpreter-internal fusions. In IR terms
they are not kinds: they are what a later fusion pass may produce from
`BinaryLit`+`Branch`, field load+`Branch`, field load+`Return`, `Const`+`Return`.
Spec rule: frontends never emit them, the canonical IR never contains
them, and any fusion lives downstream of the IR so dex and smali inputs
stay comparable. If fusion is kept, it needs its own operand-shape table
and must preserve try-range and handler semantics of both halves.

## Coverage check

Reproduce the count from the enum, do not trust this file:

```sh
grep -cE '^\s+[A-Z][A-Za-z0-9]+ = 0x' crates/dalvikvm-ir/src/opcode.rs   # 194 collapsed variants
python3 scripts/gen-opcode-table.py --check   # 256 rows, all values
```

Checklist state: 218 of 218 standard mnemonics mapped, 6 modern
mnemonics, 19 fused classified, 9 unused rejected, 4 internal remap
values, 3 payloads arena-only, 4 modern kinds in the frozen `Op`
(35 kinds total: 31 plus 4).
