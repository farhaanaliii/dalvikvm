<!-- Generated from docs-src/opcode-coverage.md by scripts/render-docs.py. Edit the template, not this file. -->

# Opcode coverage

Every standard Dalvik mnemonic in opcode range 0x00 to 0xe2
maps into the canonical IR: 218 mnemonics, covered by 31 IR
kinds plus 4 modern kinds, 35 kinds total. The mapping is
total, not sampled: if a dex file contains a standard
instruction, the frontend has a defined lowering for it,
and the interpreter has a defined execution for the IR kind
it becomes. Quickened odex opcodes are not standard input
and are not claimed.

This is dev surface: the canonical IR, the smali frontend
and the raw opcode path are unreleased. The beta.3 release executes dex
through the same interpreter core without exposing the IR,
so instruction coverage there is a property of the binary,
not an API.

## The numbers

| Fact | Value |
| --- | --- |
| Standard mnemonics mapped | 218 of 218 |
| IR kinds covering them | 31 |
| Modern kinds in the frozen opcode set | 4 |
| IR kinds total | 35 |
| Custom fused variants | 19, classified as non-input |
| Unused in standard range | 0x3e-0x43, 0x73, 0x79, 0x7a: 9 values, rejected by frontends |
| Modern mnemonics | 6 at 0xfa-0xff, covered by 4 IR kinds |
| Values 0xf6-0xf9 | Internal modern remap in the interpreter; not dex input |

The arithmetic: the standard range 0x00 to 0xe2 holds 227
values, of which 218 are mnemonics and 9 are unused. The 19
fused variants occupy internal values 0xe3 to 0xf5 and are
not input. Six modern mnemonics sit at 0xfa to 0xff, and
0xf6 to 0xf9 are the interpreter's internal remap values
for the modern kinds, not dex input. That accounts for all
256 opcode byte values, with nothing dropped and nothing
double-counted. The interpreter's opcode enum has 194
variants, collapsed by width family.

You can reproduce the count from the source instead of
trusting this page: the complete table below is generated
by `scripts/gen-opcode-table.py` from the repository
opcode table and `src/opcode.rs`, and `--check` fails if
it drifts.

## Modern mnemonics

Dex 038 and later define six mnemonics outside the
standard range. Four frozen IR kinds cover them:

| Opcode | Mnemonic | IR kind |
| --- | --- | --- |
| 0xfa | `invoke-polymorphic` | `InvokePolymorphic`, method and proto ids plus registers |
| 0xfb | `invoke-polymorphic/range` | `InvokePolymorphic`, register range form |
| 0xfc | `invoke-custom` | `InvokeCustom`, call-site id plus registers |
| 0xfd | `invoke-custom/range` | `InvokeCustom`, register range form |
| 0xfe | `const-method-handle` | `ConstMethodHandle`, destination plus handle id |
| 0xff | `const-method-type` | `ConstMethodType`, destination plus proto id |

These run, not just lower: bootstrap methods returning a
call site with a target handle, and `LambdaMetafactory`
sites with captured arguments, execute. Unsupported shapes
fail by name. Values 0xf6 to 0xf9 are internal remap
values in the interpreter enum, not dex input.

## Canonicalisation at the frontend

Many dex opcodes are encoding variants of one operation,
and the frontend collapses each family into one IR kind
with final operand values:

- Move, move-wide and move-object in three widths each
  become one `Move` kind with a width tag.
- Const in four widths and shifts, and const-wide in four,
  become one `Const` with the value already sign-extended
  or shifted. Const-string and const-string/jumbo become
  one `ConstString`.
- Goto in three widths becomes one `Goto` to an instruction
  index.
- Two-address arithmetic forms become the three-operand
  `Binary` shape, destination named twice.
- Literal forms, lit8 and lit16, become `BinaryLit` with
  the literal already sign-extended. Reverse-subtract keeps
  its meaning: literal minus register, not the reverse.
- Return, move-result, field access and array access
  variants become one kind each with a width or element tag
  in the auxiliary word.

The interpreter never asks which spelling the input used,
which keeps the hot loop small and the semantics in one
place. A smali program and a dex program using different
spellings of the same operation produce the same IR, which
is what makes the two frontends comparable at all.

## Payloads are not instructions

Packed-switch, sparse-switch and fill-array-data payloads
share opcode byte 0x00 with idents 0x0100, 0x0200 and
0x0300. They are not `nop` and not instructions: frontends
consume them into the per-method payload arena, referenced
by `PayloadId`, and they never appear in the IR stream.
Switch targets inside payloads are instruction indexes,
converted by the frontend. A payload ident with no
referencing instruction, or a reference landing
mid-payload, is a frontend error, rejected by name.

## Fused variants are not input

The 19 fused variants at 0xe3 to 0xf5 are interpreter
internal optimizations: add-literal-and-branch forms,
field-load-and-branch forms, field-load-and-return, and
const-and-return. In IR terms they are not kinds. They are
what a downstream fusion pass may produce from a
`BinaryLit` plus `Branch`, a field load plus `Branch`, a
field load plus `Return`, or a `Const` plus `Return`, and
any fusion must preserve the try-range and handler
semantics of both halves.

They never appear in input, so a dex or smali program
cannot depend on them, and they can change without breaking
anyone's bytecode. Frontends never emit them and the
canonical IR never contains them. Quickened odex opcodes
(`*-quick`, `execute-inline` and friends) are likewise not
input: a frontend that meets one rejects it or de-quickens
it to the standard mnemonic first. Quickening is a runtime
cache concern, not a program format.

## Raw opcode access

The builder exposes a raw opcode escape hatch,
`MethodBuilder::raw`, validated against the same central
opcode table. Its opcode numbers are the 35 IR kind
numbers, not Dalvik opcode bytes: if you want the
instruction a Dalvik mnemonic lowers to, find its IR kind
in the repository table and use that kind's number, with
the sub-operation and operand shape the table assigns.

Unknown opcodes, bad operand shapes, wrong auxiliary kinds
and invalid register use are rejected by name. Switch,
fill-array and call-site payloads have no raw path; the
typed helpers cover switch and fill-array, call sites are
not builder-constructible yet, and the raw path says so
instead of guessing. The full raw contract is in
[IR builder](ir-builder.md).

## Checking a mnemonic



The complete table below maps every opcode byte value to
its mnemonic, category, dex format, IR kind and operand
shape, with a smali example and notes where a shape is
easy to get wrong: wide pairs named by their first
register, `move-result` valid only after an invoke or
filled-new-array, `move-exception` only at handler entry,
check-cast in place with no destination. Use the filter
above the table to search by mnemonic, value, format or IR
kind.

If your dex contains a standard instruction, it lowers. If
execution then hits an unimplemented native, that is
class-library coverage, named separately, not an opcode
gap.

## Complete opcode table

All 256 opcode byte values. Generated from the repository
opcode table and `src/opcode.rs`; do not edit by hand, run
`scripts/gen-opcode-table.py`.

<!-- opcode-table:begin generated by scripts/gen-opcode-table.py -->

| Value | Mnemonic | Category | Format | Operands / IR kind | Example | Note |
| --- | --- | --- | --- | --- | --- | --- |
| 0x00 | `nop` | standard | 10x | `Nop {}` | `nop` | payload idents 0x0100/0200/0300 are not nop, see payloads |
| 0x01 | `move` | standard | 12x | `Move { kind: Word, dst, src }` | `move v0, v1` |  |
| 0x02 | `move/from16` | standard | 22x | `Move { kind: Word, dst, src }` | `move/from16 v0, v1` |  |
| 0x03 | `move/16` | standard | 32x | `Move { kind: Word, dst, src }` | `move/16 v0, v1` |  |
| 0x04 | `move-wide` | standard | 12x | `Move { kind: Wide, dst, src }` | `move-wide v0, v1` | dst/src are wide pairs |
| 0x05 | `move-wide/from16` | standard | 22x | `Move { kind: Wide, dst, src }` | `move-wide/from16 v0, v1` | dst/src are wide pairs |
| 0x06 | `move-wide/16` | standard | 32x | `Move { kind: Wide, dst, src }` | `move-wide/16 v0, v1` | dst/src are wide pairs |
| 0x07 | `move-object` | standard | 12x | `Move { kind: Object, dst, src }` | `move-object v0, v1` |  |
| 0x08 | `move-object/from16` | standard | 22x | `Move { kind: Object, dst, src }` | `move-object/from16 v0, v1` |  |
| 0x09 | `move-object/16` | standard | 32x | `Move { kind: Object, dst, src }` | `move-object/16 v0, v1` |  |
| 0x0a | `move-result` | standard | 11x | `MoveResult { kind: Word, dst }` | `move-result v0` | must follow invoke/filled-new-array |
| 0x0b | `move-result-wide` | standard | 11x | `MoveResult { kind: Wide, dst }` | `move-result-wide v0` | dst is a wide pair |
| 0x0c | `move-result-object` | standard | 11x | `MoveResult { kind: Object, dst }` | `move-result-object v0` |  |
| 0x0d | `move-exception` | standard | 11x | `MoveException { dst }` | `move-exception v0` | only valid at handler entry |
| 0x0e | `return-void` | standard | 10x | `Return { kind: Void, src: none }` | `return-void` |  |
| 0x0f | `return` | standard | 11x | `Return { kind: Word, src }` | `return v0` |  |
| 0x10 | `return-wide` | standard | 11x | `Return { kind: Wide, src }` | `return-wide v0` | src is a wide pair |
| 0x11 | `return-object` | standard | 11x | `Return { kind: Object, src }` | `return-object v0` |  |
| 0x12 | `const/4` | standard | 11n | `Const { dst, value: i64 }` | `const/4 v0, 0x1` | sign-extended 4-bit, canonicalised |
| 0x13 | `const/16` | standard | 21s | `Const { dst, value: i64 }` | `const/16 v0, 0x1` | sign-extended 16-bit |
| 0x14 | `const` | standard | 31i | `Const { dst, value: i64 }` | `const v0, 0x1` | 32-bit bits preserved, sign-extended |
| 0x15 | `const/high16` | standard | 21h | `Const { dst, value: i64 }` | `const/high16 v0, 0x1` | value already shifted <<16 |
| 0x16 | `const-wide/16` | standard | 21s | `Const { dst, value: i64 }` | `const-wide/16 v0, 0x1` | wide pair, sign-extended 16-bit |
| 0x17 | `const-wide/32` | standard | 31i | `Const { dst, value: i64 }` | `const-wide/32 v0, 0x1` | wide pair, sign-extended 32-bit |
| 0x18 | `const-wide` | standard | 51l | `Const { dst, value: i64 }` | `const-wide v0, 0x1` | wide pair, full 64-bit |
| 0x19 | `const-wide/high16` | standard | 21h | `Const { dst, value: i64 }` | `const-wide/high16 v0, 0x1` | wide pair, value already shifted <<48 |
| 0x1a | `const-string` | standard | 21c | `ConstString { dst, string: StringId }` | `const-string v0, "hello"` | interned id, no pool index |
| 0x1b | `const-string/jumbo` | standard | 31c | `ConstString { dst, string: StringId }` | `const-string/jumbo v0, "hello"` | same IR as const-string |
| 0x1c | `const-class` | standard | 21c | `ConstClass { dst, ty: TypeId }` | `const-class v0, Ljava/lang/String;` | lazy linking |
| 0x1d | `monitor-enter` | standard | 11x | `Monitor { op: Enter, reg }` | `monitor-enter v0` |  |
| 0x1e | `monitor-exit` | standard | 11x | `Monitor { op: Exit, reg }` | `monitor-exit v0` |  |
| 0x1f | `check-cast` | standard | 21c | `CheckCast { reg, ty: TypeId }` | `check-cast v0, Ljava/lang/String;` | in place, no dst |
| 0x20 | `instance-of` | standard | 22c | `InstanceOf { dst, src, ty: TypeId }` | `instance-of v0, v1, Ljava/lang/String;` |  |
| 0x21 | `array-length` | standard | 12x | `ArrayLength { dst, array }` | `array-length v0, v1` |  |
| 0x22 | `new-instance` | standard | 21c | `NewInstance { dst, ty: TypeId }` | `new-instance v0, Ljava/lang/String;` | lazy linking |
| 0x23 | `new-array` | standard | 22c | `NewArray { dst, size, ty: TypeId }` | `new-array v0, v1, Ljava/lang/String;` | ty is the array type |
| 0x24 | `filled-new-array` | standard | 35c | `FilledNewArray { ty: TypeId, regs: RegList }` | `filled-new-array {v0, v1}, Ljava/lang/String;` | result via move-result-object, max 5 regs |
| 0x25 | `filled-new-array/range` | standard | 3rc | `FilledNewArray { ty: TypeId, regs: RegRange }` | `filled-new-array/range {v0 .. v1}, Ljava/lang/String;` | result via move-result-object |
| 0x26 | `fill-array-data` | standard | 31t | `FillArrayData { array, payload: PayloadId }` | `fill-array-data v0, :payload` | payload in side arena, no offset |
| 0x27 | `throw` | standard | 11x | `Throw { reg }` | `throw v0` |  |
| 0x28 | `goto` | standard | 10t | `Goto { target: InstrIndex }` | `goto :target` |  |
| 0x29 | `goto/16` | standard | 20t | `Goto { target: InstrIndex }` | `goto/16 :target` | same IR as goto |
| 0x2a | `goto/32` | standard | 30t | `Goto { target: InstrIndex }` | `goto/32 :target` | same IR as goto |
| 0x2b | `packed-switch` | standard | 31t | `Switch { reg, payload: PayloadId }` | `packed-switch v0, :payload` | payload: first_key + targets as InstrIndex list |
| 0x2c | `sparse-switch` | standard | 31t | `Switch { reg, payload: PayloadId }` | `sparse-switch v0, :payload` | payload: sorted (key, InstrIndex) pairs |
| 0x2d | `cmpl-float` | standard | 23x | `Compare { op: CmplFloat, dst, a, b }` | `cmpl-float v0, v1, v2` | wide src pairs for double/long |
| 0x2e | `cmpg-float` | standard | 23x | `Compare { op: CmpgFloat, dst, a, b }` | `cmpg-float v0, v1, v2` | wide src pairs for double/long |
| 0x2f | `cmpl-double` | standard | 23x | `Compare { op: CmplDouble, dst, a, b }` | `cmpl-double v0, v1, v2` | wide src pairs for double/long |
| 0x30 | `cmpg-double` | standard | 23x | `Compare { op: CmpgDouble, dst, a, b }` | `cmpg-double v0, v1, v2` | wide src pairs for double/long |
| 0x31 | `cmp-long` | standard | 23x | `Compare { op: CmpLong, dst, a, b }` | `cmp-long v0, v1, v2` | wide src pairs for double/long |
| 0x32 | `if-eq` | standard | 22t | `Branch { cond: Eq, a, b, target: InstrIndex }` | `if-eq v0, v1, :target` |  |
| 0x33 | `if-ne` | standard | 22t | `Branch { cond: Ne, a, b, target: InstrIndex }` | `if-ne v0, v1, :target` |  |
| 0x34 | `if-lt` | standard | 22t | `Branch { cond: Lt, a, b, target: InstrIndex }` | `if-lt v0, v1, :target` |  |
| 0x35 | `if-ge` | standard | 22t | `Branch { cond: Ge, a, b, target: InstrIndex }` | `if-ge v0, v1, :target` |  |
| 0x36 | `if-gt` | standard | 22t | `Branch { cond: Gt, a, b, target: InstrIndex }` | `if-gt v0, v1, :target` |  |
| 0x37 | `if-le` | standard | 22t | `Branch { cond: Le, a, b, target: InstrIndex }` | `if-le v0, v1, :target` |  |
| 0x38 | `if-eqz` | standard | 21t | `Branch { cond: Eqz, a, b: none, target: InstrIndex }` | `if-eqz v0, :target` | compare against zero |
| 0x39 | `if-nez` | standard | 21t | `Branch { cond: Nez, a, b: none, target: InstrIndex }` | `if-nez v0, :target` | compare against zero |
| 0x3a | `if-ltz` | standard | 21t | `Branch { cond: Ltz, a, b: none, target: InstrIndex }` | `if-ltz v0, :target` | compare against zero |
| 0x3b | `if-gez` | standard | 21t | `Branch { cond: Gez, a, b: none, target: InstrIndex }` | `if-gez v0, :target` | compare against zero |
| 0x3c | `if-gtz` | standard | 21t | `Branch { cond: Gtz, a, b: none, target: InstrIndex }` | `if-gtz v0, :target` | compare against zero |
| 0x3d | `if-lez` | standard | 21t | `Branch { cond: Lez, a, b: none, target: InstrIndex }` | `if-lez v0, :target` | compare against zero |
| 0x3e | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x3f | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x40 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x41 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x42 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x43 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x44 | `aget` | standard | 23x | `ArrayGet { elem: Word, dst, array, index }` | `aget v0, v1, v2` |  |
| 0x45 | `aget-wide` | standard | 23x | `ArrayGet { elem: Wide, dst, array, index }` | `aget-wide v0, v1, v2` | wide dst is a pair |
| 0x46 | `aget-object` | standard | 23x | `ArrayGet { elem: Object, dst, array, index }` | `aget-object v0, v1, v2` |  |
| 0x47 | `aget-boolean` | standard | 23x | `ArrayGet { elem: Boolean, dst, array, index }` | `aget-boolean v0, v1, v2` |  |
| 0x48 | `aget-byte` | standard | 23x | `ArrayGet { elem: Byte, dst, array, index }` | `aget-byte v0, v1, v2` |  |
| 0x49 | `aget-char` | standard | 23x | `ArrayGet { elem: Char, dst, array, index }` | `aget-char v0, v1, v2` |  |
| 0x4a | `aget-short` | standard | 23x | `ArrayGet { elem: Short, dst, array, index }` | `aget-short v0, v1, v2` |  |
| 0x4b | `aput` | standard | 23x | `ArrayPut { elem: Word, src, array, index }` | `aput v0, v1, v2` |  |
| 0x4c | `aput-wide` | standard | 23x | `ArrayPut { elem: Wide, src, array, index }` | `aput-wide v0, v1, v2` | wide src is a pair |
| 0x4d | `aput-object` | standard | 23x | `ArrayPut { elem: Object, src, array, index }` | `aput-object v0, v1, v2` |  |
| 0x4e | `aput-boolean` | standard | 23x | `ArrayPut { elem: Boolean, src, array, index }` | `aput-boolean v0, v1, v2` |  |
| 0x4f | `aput-byte` | standard | 23x | `ArrayPut { elem: Byte, src, array, index }` | `aput-byte v0, v1, v2` |  |
| 0x50 | `aput-char` | standard | 23x | `ArrayPut { elem: Char, src, array, index }` | `aput-char v0, v1, v2` |  |
| 0x51 | `aput-short` | standard | 23x | `ArrayPut { elem: Short, src, array, index }` | `aput-short v0, v1, v2` |  |
| 0x52 | `iget` | standard | 22c | `InstanceGet { elem: Word, dst, object, field: FieldId }` | `iget v0, v1, Lx;->field:I` | lazy linking |
| 0x53 | `iget-wide` | standard | 22c | `InstanceGet { elem: Wide, dst, object, field: FieldId }` | `iget-wide v0, v1, Lx;->field:I` | lazy linking |
| 0x54 | `iget-object` | standard | 22c | `InstanceGet { elem: Object, dst, object, field: FieldId }` | `iget-object v0, v1, Lx;->field:I` | lazy linking |
| 0x55 | `iget-boolean` | standard | 22c | `InstanceGet { elem: Boolean, dst, object, field: FieldId }` | `iget-boolean v0, v1, Lx;->field:I` | lazy linking |
| 0x56 | `iget-byte` | standard | 22c | `InstanceGet { elem: Byte, dst, object, field: FieldId }` | `iget-byte v0, v1, Lx;->field:I` | lazy linking |
| 0x57 | `iget-char` | standard | 22c | `InstanceGet { elem: Char, dst, object, field: FieldId }` | `iget-char v0, v1, Lx;->field:I` | lazy linking |
| 0x58 | `iget-short` | standard | 22c | `InstanceGet { elem: Short, dst, object, field: FieldId }` | `iget-short v0, v1, Lx;->field:I` | lazy linking |
| 0x59 | `iput` | standard | 22c | `InstancePut { elem: Word, src, object, field: FieldId }` | `iput v0, v1, Lx;->field:I` | lazy linking |
| 0x5a | `iput-wide` | standard | 22c | `InstancePut { elem: Wide, src, object, field: FieldId }` | `iput-wide v0, v1, Lx;->field:I` | lazy linking |
| 0x5b | `iput-object` | standard | 22c | `InstancePut { elem: Object, src, object, field: FieldId }` | `iput-object v0, v1, Lx;->field:I` | lazy linking |
| 0x5c | `iput-boolean` | standard | 22c | `InstancePut { elem: Boolean, src, object, field: FieldId }` | `iput-boolean v0, v1, Lx;->field:I` | lazy linking |
| 0x5d | `iput-byte` | standard | 22c | `InstancePut { elem: Byte, src, object, field: FieldId }` | `iput-byte v0, v1, Lx;->field:I` | lazy linking |
| 0x5e | `iput-char` | standard | 22c | `InstancePut { elem: Char, src, object, field: FieldId }` | `iput-char v0, v1, Lx;->field:I` | lazy linking |
| 0x5f | `iput-short` | standard | 22c | `InstancePut { elem: Short, src, object, field: FieldId }` | `iput-short v0, v1, Lx;->field:I` | lazy linking |
| 0x60 | `sget` | standard | 21c | `StaticGet { elem: Word, dst, field: FieldId }` | `sget v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x61 | `sget-wide` | standard | 21c | `StaticGet { elem: Wide, dst, field: FieldId }` | `sget-wide v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x62 | `sget-object` | standard | 21c | `StaticGet { elem: Object, dst, field: FieldId }` | `sget-object v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x63 | `sget-boolean` | standard | 21c | `StaticGet { elem: Boolean, dst, field: FieldId }` | `sget-boolean v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x64 | `sget-byte` | standard | 21c | `StaticGet { elem: Byte, dst, field: FieldId }` | `sget-byte v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x65 | `sget-char` | standard | 21c | `StaticGet { elem: Char, dst, field: FieldId }` | `sget-char v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x66 | `sget-short` | standard | 21c | `StaticGet { elem: Short, dst, field: FieldId }` | `sget-short v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x67 | `sput` | standard | 21c | `StaticPut { elem: Word, src, field: FieldId }` | `sput v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x68 | `sput-wide` | standard | 21c | `StaticPut { elem: Wide, src, field: FieldId }` | `sput-wide v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x69 | `sput-object` | standard | 21c | `StaticPut { elem: Object, src, field: FieldId }` | `sput-object v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x6a | `sput-boolean` | standard | 21c | `StaticPut { elem: Boolean, src, field: FieldId }` | `sput-boolean v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x6b | `sput-byte` | standard | 21c | `StaticPut { elem: Byte, src, field: FieldId }` | `sput-byte v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x6c | `sput-char` | standard | 21c | `StaticPut { elem: Char, src, field: FieldId }` | `sput-char v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x6d | `sput-short` | standard | 21c | `StaticPut { elem: Short, src, field: FieldId }` | `sput-short v0, Lx;->field:I` | lazy linking, class init on first use |
| 0x6e | `invoke-virtual` | standard | 35c | `Invoke { kind: Virtual, method: MethodId, regs: RegList }` | `invoke-virtual {v0, v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x6f | `invoke-super` | standard | 35c | `Invoke { kind: Super, method: MethodId, regs: RegList }` | `invoke-super {v0, v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x70 | `invoke-direct` | standard | 35c | `Invoke { kind: Direct, method: MethodId, regs: RegList }` | `invoke-direct {v0, v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x71 | `invoke-static` | standard | 35c | `Invoke { kind: Static, method: MethodId, regs: RegList }` | `invoke-static {v0, v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x72 | `invoke-interface` | standard | 35c | `Invoke { kind: Interface, method: MethodId, regs: RegList }` | `invoke-interface {v0, v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x73 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x74 | `invoke-virtual/range` | standard | 3rc | `Invoke { kind: Virtual, method: MethodId, regs: RegRange }` | `invoke-virtual/range {v0 .. v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x75 | `invoke-super/range` | standard | 3rc | `Invoke { kind: Super, method: MethodId, regs: RegRange }` | `invoke-super/range {v0 .. v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x76 | `invoke-direct/range` | standard | 3rc | `Invoke { kind: Direct, method: MethodId, regs: RegRange }` | `invoke-direct/range {v0 .. v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x77 | `invoke-static/range` | standard | 3rc | `Invoke { kind: Static, method: MethodId, regs: RegRange }` | `invoke-static/range {v0 .. v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x78 | `invoke-interface/range` | standard | 3rc | `Invoke { kind: Interface, method: MethodId, regs: RegRange }` | `invoke-interface/range {v0 .. v1}, Lx;->method(I)V` | lazy linking, result via move-result* |
| 0x79 | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x7a | `unused` | unused | - | none | `rejected by frontends` | no mnemonic, no IR kind |
| 0x7b | `neg-int` | standard | 12x | `Unary { op: NegInt, dst, src }` | `neg-int v0, v1` | wide dst/src where the type is long/double |
| 0x7c | `not-int` | standard | 12x | `Unary { op: NotInt, dst, src }` | `not-int v0, v1` | wide dst/src where the type is long/double |
| 0x7d | `neg-long` | standard | 12x | `Unary { op: NegLong, dst, src }` | `neg-long v0, v1` | wide dst/src where the type is long/double |
| 0x7e | `not-long` | standard | 12x | `Unary { op: NotLong, dst, src }` | `not-long v0, v1` | wide dst/src where the type is long/double |
| 0x7f | `neg-float` | standard | 12x | `Unary { op: NegFloat, dst, src }` | `neg-float v0, v1` | wide dst/src where the type is long/double |
| 0x80 | `neg-double` | standard | 12x | `Unary { op: NegDouble, dst, src }` | `neg-double v0, v1` | wide dst/src where the type is long/double |
| 0x81 | `int-to-long` | standard | 12x | `Unary { op: IntToLong, dst, src }` | `int-to-long v0, v1` | wide dst/src where the type is long/double |
| 0x82 | `int-to-float` | standard | 12x | `Unary { op: IntToFloat, dst, src }` | `int-to-float v0, v1` | wide dst/src where the type is long/double |
| 0x83 | `int-to-double` | standard | 12x | `Unary { op: IntToDouble, dst, src }` | `int-to-double v0, v1` | wide dst/src where the type is long/double |
| 0x84 | `long-to-int` | standard | 12x | `Unary { op: LongToInt, dst, src }` | `long-to-int v0, v1` | wide dst/src where the type is long/double |
| 0x85 | `long-to-float` | standard | 12x | `Unary { op: LongToFloat, dst, src }` | `long-to-float v0, v1` | wide dst/src where the type is long/double |
| 0x86 | `long-to-double` | standard | 12x | `Unary { op: LongToDouble, dst, src }` | `long-to-double v0, v1` | wide dst/src where the type is long/double |
| 0x87 | `float-to-int` | standard | 12x | `Unary { op: FloatToInt, dst, src }` | `float-to-int v0, v1` | wide dst/src where the type is long/double |
| 0x88 | `float-to-long` | standard | 12x | `Unary { op: FloatToLong, dst, src }` | `float-to-long v0, v1` | wide dst/src where the type is long/double |
| 0x89 | `float-to-double` | standard | 12x | `Unary { op: FloatToDouble, dst, src }` | `float-to-double v0, v1` | wide dst/src where the type is long/double |
| 0x8a | `double-to-int` | standard | 12x | `Unary { op: DoubleToInt, dst, src }` | `double-to-int v0, v1` | wide dst/src where the type is long/double |
| 0x8b | `double-to-long` | standard | 12x | `Unary { op: DoubleToLong, dst, src }` | `double-to-long v0, v1` | wide dst/src where the type is long/double |
| 0x8c | `double-to-float` | standard | 12x | `Unary { op: DoubleToFloat, dst, src }` | `double-to-float v0, v1` | wide dst/src where the type is long/double |
| 0x8d | `int-to-byte` | standard | 12x | `Unary { op: IntToByte, dst, src }` | `int-to-byte v0, v1` | wide dst/src where the type is long/double |
| 0x8e | `int-to-char` | standard | 12x | `Unary { op: IntToChar, dst, src }` | `int-to-char v0, v1` | wide dst/src where the type is long/double |
| 0x8f | `int-to-short` | standard | 12x | `Unary { op: IntToShort, dst, src }` | `int-to-short v0, v1` | wide dst/src where the type is long/double |
| 0x90 | `add-int` | standard | 23x | `Binary { op: AddInt, dst, a, b }` | `add-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x91 | `sub-int` | standard | 23x | `Binary { op: SubInt, dst, a, b }` | `sub-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x92 | `mul-int` | standard | 23x | `Binary { op: MulInt, dst, a, b }` | `mul-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x93 | `div-int` | standard | 23x | `Binary { op: DivInt, dst, a, b }` | `div-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x94 | `rem-int` | standard | 23x | `Binary { op: RemInt, dst, a, b }` | `rem-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x95 | `and-int` | standard | 23x | `Binary { op: AndInt, dst, a, b }` | `and-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x96 | `or-int` | standard | 23x | `Binary { op: OrInt, dst, a, b }` | `or-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x97 | `xor-int` | standard | 23x | `Binary { op: XorInt, dst, a, b }` | `xor-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x98 | `shl-int` | standard | 23x | `Binary { op: ShlInt, dst, a, b }` | `shl-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x99 | `shr-int` | standard | 23x | `Binary { op: ShrInt, dst, a, b }` | `shr-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9a | `ushr-int` | standard | 23x | `Binary { op: UshrInt, dst, a, b }` | `ushr-int v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9b | `add-long` | standard | 23x | `Binary { op: AddLong, dst, a, b }` | `add-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9c | `sub-long` | standard | 23x | `Binary { op: SubLong, dst, a, b }` | `sub-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9d | `mul-long` | standard | 23x | `Binary { op: MulLong, dst, a, b }` | `mul-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9e | `div-long` | standard | 23x | `Binary { op: DivLong, dst, a, b }` | `div-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0x9f | `rem-long` | standard | 23x | `Binary { op: RemLong, dst, a, b }` | `rem-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa0 | `and-long` | standard | 23x | `Binary { op: AndLong, dst, a, b }` | `and-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa1 | `or-long` | standard | 23x | `Binary { op: OrLong, dst, a, b }` | `or-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa2 | `xor-long` | standard | 23x | `Binary { op: XorLong, dst, a, b }` | `xor-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa3 | `shl-long` | standard | 23x | `Binary { op: ShlLong, dst, a, b }` | `shl-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa4 | `shr-long` | standard | 23x | `Binary { op: ShrLong, dst, a, b }` | `shr-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa5 | `ushr-long` | standard | 23x | `Binary { op: UshrLong, dst, a, b }` | `ushr-long v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa6 | `add-float` | standard | 23x | `Binary { op: AddFloat, dst, a, b }` | `add-float v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa7 | `sub-float` | standard | 23x | `Binary { op: SubFloat, dst, a, b }` | `sub-float v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa8 | `mul-float` | standard | 23x | `Binary { op: MulFloat, dst, a, b }` | `mul-float v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xa9 | `div-float` | standard | 23x | `Binary { op: DivFloat, dst, a, b }` | `div-float v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xaa | `rem-float` | standard | 23x | `Binary { op: RemFloat, dst, a, b }` | `rem-float v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xab | `add-double` | standard | 23x | `Binary { op: AddDouble, dst, a, b }` | `add-double v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xac | `sub-double` | standard | 23x | `Binary { op: SubDouble, dst, a, b }` | `sub-double v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xad | `mul-double` | standard | 23x | `Binary { op: MulDouble, dst, a, b }` | `mul-double v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xae | `div-double` | standard | 23x | `Binary { op: DivDouble, dst, a, b }` | `div-double v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xaf | `rem-double` | standard | 23x | `Binary { op: RemDouble, dst, a, b }` | `rem-double v0, v1, v2` | wide pairs for long/double, shift count is Word |
| 0xb0 | `add-int/2addr` | standard | 12x | `Binary { op: AddInt, dst, a: dst, b: src }` | `add-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb1 | `sub-int/2addr` | standard | 12x | `Binary { op: SubInt, dst, a: dst, b: src }` | `sub-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb2 | `mul-int/2addr` | standard | 12x | `Binary { op: MulInt, dst, a: dst, b: src }` | `mul-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb3 | `div-int/2addr` | standard | 12x | `Binary { op: DivInt, dst, a: dst, b: src }` | `div-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb4 | `rem-int/2addr` | standard | 12x | `Binary { op: RemInt, dst, a: dst, b: src }` | `rem-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb5 | `and-int/2addr` | standard | 12x | `Binary { op: AndInt, dst, a: dst, b: src }` | `and-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb6 | `or-int/2addr` | standard | 12x | `Binary { op: OrInt, dst, a: dst, b: src }` | `or-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb7 | `xor-int/2addr` | standard | 12x | `Binary { op: XorInt, dst, a: dst, b: src }` | `xor-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb8 | `shl-int/2addr` | standard | 12x | `Binary { op: ShlInt, dst, a: dst, b: src }` | `shl-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xb9 | `shr-int/2addr` | standard | 12x | `Binary { op: ShrInt, dst, a: dst, b: src }` | `shr-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xba | `ushr-int/2addr` | standard | 12x | `Binary { op: UshrInt, dst, a: dst, b: src }` | `ushr-int/2addr v0, v1` | canonicalised to 3-operand form |
| 0xbb | `add-long/2addr` | standard | 12x | `Binary { op: AddLong, dst, a: dst, b: src }` | `add-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xbc | `sub-long/2addr` | standard | 12x | `Binary { op: SubLong, dst, a: dst, b: src }` | `sub-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xbd | `mul-long/2addr` | standard | 12x | `Binary { op: MulLong, dst, a: dst, b: src }` | `mul-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xbe | `div-long/2addr` | standard | 12x | `Binary { op: DivLong, dst, a: dst, b: src }` | `div-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xbf | `rem-long/2addr` | standard | 12x | `Binary { op: RemLong, dst, a: dst, b: src }` | `rem-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc0 | `and-long/2addr` | standard | 12x | `Binary { op: AndLong, dst, a: dst, b: src }` | `and-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc1 | `or-long/2addr` | standard | 12x | `Binary { op: OrLong, dst, a: dst, b: src }` | `or-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc2 | `xor-long/2addr` | standard | 12x | `Binary { op: XorLong, dst, a: dst, b: src }` | `xor-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc3 | `shl-long/2addr` | standard | 12x | `Binary { op: ShlLong, dst, a: dst, b: src }` | `shl-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc4 | `shr-long/2addr` | standard | 12x | `Binary { op: ShrLong, dst, a: dst, b: src }` | `shr-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc5 | `ushr-long/2addr` | standard | 12x | `Binary { op: UshrLong, dst, a: dst, b: src }` | `ushr-long/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc6 | `add-float/2addr` | standard | 12x | `Binary { op: AddFloat, dst, a: dst, b: src }` | `add-float/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc7 | `sub-float/2addr` | standard | 12x | `Binary { op: SubFloat, dst, a: dst, b: src }` | `sub-float/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc8 | `mul-float/2addr` | standard | 12x | `Binary { op: MulFloat, dst, a: dst, b: src }` | `mul-float/2addr v0, v1` | canonicalised to 3-operand form |
| 0xc9 | `div-float/2addr` | standard | 12x | `Binary { op: DivFloat, dst, a: dst, b: src }` | `div-float/2addr v0, v1` | canonicalised to 3-operand form |
| 0xca | `rem-float/2addr` | standard | 12x | `Binary { op: RemFloat, dst, a: dst, b: src }` | `rem-float/2addr v0, v1` | canonicalised to 3-operand form |
| 0xcb | `add-double/2addr` | standard | 12x | `Binary { op: AddDouble, dst, a: dst, b: src }` | `add-double/2addr v0, v1` | canonicalised to 3-operand form |
| 0xcc | `sub-double/2addr` | standard | 12x | `Binary { op: SubDouble, dst, a: dst, b: src }` | `sub-double/2addr v0, v1` | canonicalised to 3-operand form |
| 0xcd | `mul-double/2addr` | standard | 12x | `Binary { op: MulDouble, dst, a: dst, b: src }` | `mul-double/2addr v0, v1` | canonicalised to 3-operand form |
| 0xce | `div-double/2addr` | standard | 12x | `Binary { op: DivDouble, dst, a: dst, b: src }` | `div-double/2addr v0, v1` | canonicalised to 3-operand form |
| 0xcf | `rem-double/2addr` | standard | 12x | `Binary { op: RemDouble, dst, a: dst, b: src }` | `rem-double/2addr v0, v1` | canonicalised to 3-operand form |
| 0xd0 | `add-int/lit16` | standard | 22s | `BinaryLit { op: AddInt, dst, src, lit: i16 }` | `add-int/lit16 v0, v1, 0x1` |  |
| 0xd1 | `rsub-int` | standard | 22s | `BinaryLit { op: RsubInt, dst, src, lit: i16 }` | `rsub-int v0, v1, 0x1` | lit - src, not src - lit |
| 0xd2 | `mul-int/lit16` | standard | 22s | `BinaryLit { op: MulInt, dst, src, lit: i16 }` | `mul-int/lit16 v0, v1, 0x1` |  |
| 0xd3 | `div-int/lit16` | standard | 22s | `BinaryLit { op: DivInt, dst, src, lit: i16 }` | `div-int/lit16 v0, v1, 0x1` |  |
| 0xd4 | `rem-int/lit16` | standard | 22s | `BinaryLit { op: RemInt, dst, src, lit: i16 }` | `rem-int/lit16 v0, v1, 0x1` |  |
| 0xd5 | `and-int/lit16` | standard | 22s | `BinaryLit { op: AndInt, dst, src, lit: i16 }` | `and-int/lit16 v0, v1, 0x1` |  |
| 0xd6 | `or-int/lit16` | standard | 22s | `BinaryLit { op: OrInt, dst, src, lit: i16 }` | `or-int/lit16 v0, v1, 0x1` |  |
| 0xd7 | `xor-int/lit16` | standard | 22s | `BinaryLit { op: XorInt, dst, src, lit: i16 }` | `xor-int/lit16 v0, v1, 0x1` |  |
| 0xd8 | `add-int/lit8` | standard | 22b | `BinaryLit { op: AddInt, dst, src, lit: i16 }` | `add-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xd9 | `rsub-int/lit8` | standard | 22b | `BinaryLit { op: RsubInt, dst, src, lit: i16 }` | `rsub-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xda | `mul-int/lit8` | standard | 22b | `BinaryLit { op: MulInt, dst, src, lit: i16 }` | `mul-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xdb | `div-int/lit8` | standard | 22b | `BinaryLit { op: DivInt, dst, src, lit: i16 }` | `div-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xdc | `rem-int/lit8` | standard | 22b | `BinaryLit { op: RemInt, dst, src, lit: i16 }` | `rem-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xdd | `and-int/lit8` | standard | 22b | `BinaryLit { op: AndInt, dst, src, lit: i16 }` | `and-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xde | `or-int/lit8` | standard | 22b | `BinaryLit { op: OrInt, dst, src, lit: i16 }` | `or-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xdf | `xor-int/lit8` | standard | 22b | `BinaryLit { op: XorInt, dst, src, lit: i16 }` | `xor-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xe0 | `shl-int/lit8` | standard | 22b | `BinaryLit { op: ShlInt, dst, src, lit: i16 }` | `shl-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xe1 | `shr-int/lit8` | standard | 22b | `BinaryLit { op: ShrInt, dst, src, lit: i16 }` | `shr-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xe2 | `ushr-int/lit8` | standard | 22b | `BinaryLit { op: UshrInt, dst, src, lit: i16 }` | `ushr-int/lit8 v0, v1, 0x1` | 8-bit lit sign-extended to i16 in IR |
| 0xe3 | `add-lit-if-eq` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe4 | `add-lit-if-ne` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe5 | `add-lit-if-lt` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe6 | `add-lit-if-ge` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe7 | `add-lit-if-gt` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe8 | `add-lit-if-le` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xe9 | `add-lit-if-eqz` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xea | `add-lit-if-nez` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xeb | `add-lit-if-ltz` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xec | `add-lit-if-gez` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xed | `add-lit-if-gtz` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xee | `add-lit-if-lez` | fused | internal | `BinaryLit` + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xef | `iget-if-eqz` | fused | internal | field load + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf0 | `iget-if-nez` | fused | internal | field load + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf1 | `iget-return` | fused | internal | field load + `Return` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf2 | `sget-if-eqz` | fused | internal | field load + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf3 | `sget-if-nez` | fused | internal | field load + `Branch` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf4 | `sget-return` | fused | internal | field load + `Return` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf5 | `const-return` | fused | internal | `Const` + `Return` fusion | `internal only, not input` | interpreter fusion, never frontend input |
| 0xf6 | `invoke-polymorphic` | internal | internal | modern kind remap | `internal only, not input` | interpreter remap for invoke-polymorphic, not a dex value |
| 0xf7 | `invoke-custom` | internal | internal | modern kind remap | `internal only, not input` | interpreter remap for invoke-custom, not a dex value |
| 0xf8 | `const-method-handle` | internal | internal | modern kind remap | `internal only, not input` | interpreter remap for const-method-handle, not a dex value |
| 0xf9 | `const-method-type` | internal | internal | modern kind remap | `internal only, not input` | interpreter remap for const-method-type, not a dex value |
| 0xfa | `invoke-polymorphic` | modern | 45cc | `InvokePolymorphic { method: MethodId, proto: ProtoId, regs: RegList }` | `invoke-polymorphic {v0, v1}, Ljava/lang/invoke/MethodHandle;->invoke([Ljava/lang/Object;)Ljava/lang/Object;, (I)Ljava/lang/Object;` | two pool refs, both become interned ids |
| 0xfb | `invoke-polymorphic/range` | modern | 4rcc | `InvokePolymorphic { method: MethodId, proto: ProtoId, regs: RegRange }` | `invoke-polymorphic/range {v0 .. v1}, Ljava/lang/invoke/MethodHandle;->invoke([Ljava/lang/Object;)Ljava/lang/Object;, (I)Ljava/lang/Object;` | range form of invoke-polymorphic |
| 0xfc | `invoke-custom` | modern | 35c | `InvokeCustom { call_site: CallSiteId, regs: RegList }` | `invoke-custom {v0, v1}, site(I)V, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;` | call-site item holds bootstrap method handle plus args |
| 0xfd | `invoke-custom/range` | modern | 3rc | `InvokeCustom { call_site: CallSiteId, regs: RegRange }` | `invoke-custom/range {v0 .. v1}, site(I)V, invoke-static@Lx;->boot(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;` | range form of invoke-custom |
| 0xfe | `const-method-handle` | modern | 21c | `ConstMethodHandle { dst, handle: MethodHandleId }` | `const-method-handle v0, invoke-static@Lx;->method()V` | handle kind plus field/method ref |
| 0xff | `const-method-type` | modern | 21c | `ConstMethodType { dst, proto: ProtoId }` | `const-method-type v0, (II)I` |  |

<!-- opcode-table:end -->

## What coverage does not mean

Opcode coverage is about instructions, not the class
library. A program can use only covered opcodes and still
call a native method that is not implemented yet. That
failure is named at the call site, and
[Compatibility](compatibility.md) maps that surface.
Keeping the two apart is what makes both claims checkable:
218 of 218 is an exact, reproducible count, and the class
library map is honest about being partial.

Coverage also does not mean speed. Every instruction
executes in the interpreter, with predecoding, inline
caches and tiny-method plans, and there is no JIT. A
program can be fully covered and still run far slower than
on ART or a host JVM.

And coverage does not mean the input was well-formed in
every other respect. Dex tables are validated at load,
smali directives fail by name, and IR validation rejects
bad targets and shapes, but a program that is legal
bytecode and calls missing surface still fails at the call,
by design.
