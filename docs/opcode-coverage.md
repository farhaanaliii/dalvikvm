# Opcode coverage

Every standard Dalvik mnemonic maps into the canonical IR. The mapping is total, not sampled: if a dex file contains a standard instruction, the frontend has a defined lowering for it, and the interpreter has a defined execution for the IR kind it becomes.

## The numbers

| Fact | Value |
| --- | --- |
| Standard mnemonics mapped | 218 of 218 |
| Custom fused variants | 19, classified as non-input |
| Modern kinds in the frozen opcode set | 4 |
| Unused opcode values | 0xfc and 0xfd, rejected by frontends |

Fused variants are internal interpreter optimizations. They never appear in input, so a dex or smali program cannot depend on them, and they can change without breaking anyone's bytecode.

## Canonicalisation at the frontend

Many dex opcodes are encoding variants of one operation: move, move-wide and move-object; const in four widths; goto in three widths; two-address arithmetic forms. The frontend collapses each family into one IR kind with final operand values. The interpreter never asks which spelling the input used, which keeps the hot loop small and the semantics in one place.

## Raw opcode access

The builder exposes a raw opcode escape hatch validated against the same central opcode table. Unknown opcodes, bad operand shapes, wrong auxiliary kinds and invalid register use are rejected by name. Switch, fill-array and call-site payloads have no raw path; the typed helpers cover them, and the raw path says so instead of guessing.

## What coverage does not mean

Opcode coverage is about instructions, not the class library. A program can use only covered opcodes and still call a native method that is not implemented yet. That failure is named at the call site, and [Compatibility](compatibility.md) maps that surface. Keeping the two apart is what makes both claims checkable.

The opcode-by-opcode table lives in the repository [opcode-coverage.md](https://github.com/farhaanaliii/dalvikvm/blob/main/docs/ir-spec/opcode-coverage.md).

## Checking a mnemonic

The repository table maps every standard mnemonic to its IR kind. If your dex contains a standard instruction, it lowers; if execution then hits an unimplemented native, that is class-library coverage, named separately, not an opcode gap.
