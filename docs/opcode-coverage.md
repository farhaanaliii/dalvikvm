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
and the raw opcode path are unreleased. Beta.3 executes dex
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
| Modern unused values | 0xfc and 0xfd, rejected by frontends |
| Values 0xf6-0xf9 | No standard mnemonic; not claimed as input |

The arithmetic: the standard range 0x00 to 0xe2 holds 227
values, of which 218 are mnemonics and 9 are unused. The 19
fused variants occupy internal values 0xe3 to 0xf5 and are
not input. Four modern mnemonics sit at 0xfa, 0xfb, 0xfe
and 0xff, with 0xfc and 0xfd unused and 0xf6 to 0xf9
unclaimed. That accounts for all 256 opcode byte values,
with nothing dropped and nothing double-counted. The
interpreter's opcode enum has 237 variants: 218 standard
plus 19 fused.

You can reproduce the count from the source instead of
trusting this page: count the opcode enum variants in
`src/opcode.rs`, then count those at or below 0xe2. The
repository table shows the exact commands.

## Modern mnemonics

Dex 038 and later define four mnemonics outside the
standard range. Each has a frozen IR kind:

| Opcode | Mnemonic | IR kind |
| --- | --- | --- |
| 0xfa | `invoke-polymorphic` | `InvokePolymorphic`, method and proto ids plus registers |
| 0xfb | `invoke-custom` | `InvokeCustom`, call-site id plus registers |
| 0xfe | `const-method-handle` | `ConstMethodHandle`, destination plus handle id |
| 0xff | `const-method-type` | `ConstMethodType`, destination plus proto id |

These run, not just lower: bootstrap methods returning a
call site with a target handle, and `LambdaMetafactory`
sites with captured arguments, execute. Unsupported shapes
fail by name. Opcode values 0xfc and 0xfd are unused:
frontends reject them, they have no IR kind.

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

The opcode-by-opcode table lives in the repository
[opcode-coverage.md](https://github.com/farhaanaliii/dalvikvm/blob/main/docs/ir-spec/opcode-coverage.md).
It maps every standard mnemonic to its dex format, IR kind
and operand shape, with notes where a shape is easy to get
wrong: wide pairs named by their first register,
`move-result` valid only after an invoke or
filled-new-array, `move-exception` only at handler entry,
check-cast in place with no destination.

If your dex contains a standard instruction, it lowers. If
execution then hits an unimplemented native, that is
class-library coverage, named separately, not an opcode
gap.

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
