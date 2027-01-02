# Canonical IR fixtures

One central form: the dex frontend and the smali frontend both emit the
same canonical Program IR (`Op`, `Operand`, `Insn`, `Payload`, `Try`,
`Program::validate` in `src/ir/mod.rs`). No dex writer, no smali
printer. These fixtures pin that shape so a frontend cannot invent a
second form.

Each positive fixture is a pair:

- `<Name>.smali`: the smali source, one class, each fixture proving a
  distinct shape. No duplicate cases.
- `<Name>.expected-ir`: the canonical IR the smali frontend must emit.
  Targets are instruction indexes, references are symbolic, payloads
  are lifted out of the instruction stream. The last `result` line is
  the observable outcome.

Hostile fixtures live in `hostile/`: `<Name>.smali` plus `<Name>.error`
naming the defect category. The frontend must fail cleanly with an
error naming the defect: no panic, no partial Program.

Status on dev `fe2b10c`: the smali frontend exists as a minimal slice
and hello executes. `Hello.dex` is checked in beside `Hello.smali` as
its dex counterpart, assembled at authoring time only; tests need no
assembler, JDK, or network. The harness diffs both frontends on
canonical shape (class, methods, registers/ins/outs/tries, resolved
references, code word counts) and byte-identical stdout `"hello\n"`.
Byte-equal `Program` diff is blocked exactly by `pub(crate) mod ir` in
`src/lib.rs`: an external test crate cannot name `Program`, `Op`, or
`Operand`. Shape plus stdout is the strongest reachable level today.

`ModernOps` covers InvokePolymorphic, InvokeCustom, ConstMethodHandle,
and ConstMethodType, taking corpus Op coverage to 35 of 35 and Operand
coverage to 12 of 13 (Lit64 alone uncovered). The smali frontend
supports none of those four mnemonics yet; the harness pins the exact
unsupported-mnemonic error per op as a named gap.

Temporary duplication, required follow-up: `crates/dalvikvm-cli/tests/it/ir_fixtures.rs`
carries duplicated `OPS` and `OPERANDS` string lists (35 and 13)
because `pub(crate) mod ir` blocks importing the real enums. Those
lists must be replaced by importing the real `Op` and `Operand` enums
when the IR surface becomes importable from tests. That replacement is
a required follow-up, not a nice-to-have, and the string lists must
not survive it.

## Dex equal-diff corpus plan

Goal: for the same program, dex frontend IR equals smali frontend IR
as a `Program` value. Any difference is a frontend bug, never a
formatting difference to normalize away in the test.

First seed pair landed: `corpus/IntegerMinMax.smali` against the
checked-in `tests/fixtures/IntegerMinMaxBehavior.dex`. The harness
compares the canonical shape both frontends land on (class, super,
access, methods with proto, registers, ins, outs, tries, and the
resolved field and method reference set) and executes both, stdout
byte-identical to `IntegerMinMaxBehavior.expected`. Named gaps in
that pair, pinned with numbers:

- Instruction word count differs, dex 54 against smali 56 in `main`,
  because the dex form uses `const/high16` for `Integer.MIN_VALUE`
  and the smali seed uses `const`.
- `const/high16` through the smali frontend executes as 0 today:
  `min(const/high16 -0x80000000, 0x7fffffff)` printed `0`, not
  `-2147483648`. Frontend bug, named here, not worked around in src
  by this tests-only lane.
- Byte-equal `Program` diff is blocked exactly: `Program` and the
  enums are `pub(crate)`, so tests compare the canonical shape and
  observable execution until the IR surface is importable.

Corpus, in order:

1. Seed pairs from this directory: assemble each positive `.smali` to dex
   with the reference assembler at fixture-authoring time, check the dex
   in beside the pair, and diff both frontends against `.expected-ir`.
   Hello is done: `Hello.dex` sits beside the pair and the harness diffs both frontends.
2. Existing behavior fixtures: the checked-in `.dex` files under
   `tests/fixtures/` are the dex side. Hand-write the smali twin for
   the smallest first, as done for IntegerMinMax, then one per
   opcode family the positive set does not already cover through a
   real program (switch payloads, tries, annotations, debug locals,
   filled-new-array range forms).
3. Hostile dex: reuse `tests/it/dex_corpus_fuzz.rs` mutations. A mutated
   dex either fails cleanly in the dex frontend or produces a
   Program that passes `Program::validate`. Never a panic, never an
   out-of-range id.
4. Scale check, heavy gate only (not this lane): one large real dex
   through both frontends where a smali form exists, IR equality plus
   validate, timed separately per frontend. Performance loss outside
   normal spread blocks integration, with before and after numbers
   from the same test in the packet.

Rules for the corpus: fixtures are checked in, tests need no assembler,
no JDK, and no network. Regeneration is author-only, like behavior
fixtures. A pair that cannot be made equal is a named gap in the packet,
not a normalization rule added to the harness.

## Dex counterparts and audit pins

Arithmetic, Control, Fields, Invoke, and Exceptions each have a
checked-in `.dex` beside the smali pair, assembled author-time only;
tests need no assembler, JDK, or network. Invoke lowers through the
smali frontend onto the same canonical shape as its dex, code words
6 and 12 on both sides. The other four pin named frontend gaps with
exact errors: Arithmetic `add-int`, Fields `add-int/lit8`, Control and
Exceptions unsupported directives (switch payloads, catchall). Dex
shapes and word counts are pinned exact in the harness, so a frontend
fix flips the gap pin into a shape diff. None of the five has a main
method, so stdout is the empty string on both sides, byte-identical
and exact; the `result` lines remain the execution spec.

Hostile audit pins in `hostile/`: MoveResultPlacement,
MoveExceptionNotHandlerFirst, DuplicateClass, DuplicateMember, and
DuplicateInterface are accepted today and pinned as named gaps with
their accepted shape numbers. CatchAllNotLast and
PayloadVariantMismatch fail cleanly today only because try and payload
directives are unsupported; the exact errors are pinned and directive
support flips them to defect checks. Every pin demands the same end
state: clean error naming the defect, no panic, no partial Program.
