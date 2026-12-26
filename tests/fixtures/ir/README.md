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

## Status on dev fe2b10c

The smali frontend exists as a minimal slice and hello executes.
`tests/ir_fixtures.rs` runs the corpus against the real frontend
through the public `dalvikvm::parse_smali`:

- Positive: Hello and Invoke lower today. Arithmetic and Fields pin
  the unsupported binary mnemonic gap (`add-int`, `add-int/lit8`).
  Control and Exceptions pin the unsupported try/catch directive gap.
  A gap closing fails the pin, then the pin moves to clean lowering.
- Hostile: UndefinedLabel, BadDescriptor, UnterminatedString,
  UnknownOpcode, and TryWithoutHandler fail cleanly with the defect
  named. DuplicateMethod, RegisterOverflow, and WidePairOverflow are
  accepted today. That is a named frontend gap, pinned as accepted so
  the fix is visible, not faked as clean failure.
- Hello end to end: expected stdout `"hello"`, actual stdout
  `"hello\n"`, stderr empty, exit success. Exact.

Op coverage: 31 of 35. The four uncovered ops are the modern
dex-only family, `InvokePolymorphic`, `InvokeCustom`,
`ConstMethodHandle`, `ConstMethodType`, which have no smali frontend
mnemonic on this base. Operand vocabulary is 13 variants on this
base; the fixtures use 9, the missing four are `ProtoRef`,
`CallSiteRef`, `MethodHandleRef`, `Lit64`, tied to the same modern
family plus wide consts.

Temporary duplication, exact reason it stays: `tests/ir_fixtures.rs`
carries duplicated `OPS` and `OPERANDS` string lists, updated to the
35 Op and 13 Operand variants on this base, because `src/lib.rs`
declares `pub(crate) mod ir`. An external test crate cannot import
the real `Op` and `Operand` enums. Required follow-up, not
nice-to-have: when the IR surface becomes importable from tests,
replace both lists with the real enums and delete the copies. The
harness stays a thin corpus validator: it calls the public frontend
and compares outcomes, it never decodes opcodes or duplicates
frontend logic. A probe file used while shaping this lane was folded
into the harness and deleted; no scaffolding lands.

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
- Hello has no checked-in dex counterpart and no assembler runs in
  the test suite, so the Hello pair is smali against `.expected-ir`
  plus exact execution. Assembling a Hello dex is author-only
  regeneration, like behavior fixtures.

Corpus, in order:

1. Seed pairs from this directory as the frontend grows: each
   positive `.smali` that lowers gets a dex counterpart checked in
   beside it, diffed the same way. Hello first once an author-side
   assembler run is available.
2. Existing behavior fixtures: the checked-in `.dex` files under
   `tests/fixtures/` are the dex side. Hand-write the smali twin for
   the smallest first, as done for IntegerMinMax, then one per
   opcode family the positive set does not already cover through a
   real program (switch payloads, tries, annotations, debug locals,
   filled-new-array range forms).
3. Hostile dex: reuse `tests/dex_corpus_fuzz.rs` mutations. A mutated
   dex either fails cleanly in the dex frontend or produces a
   Program that passes `Program::validate`. Never a panic, never an
   out-of-range id.
4. Scale check, heavy gate only (not this lane): one large real dex
   through both frontends where a smali form exists, IR equality plus
   validate, timed separately per frontend. Performance loss outside
   normal spread blocks integration, with before and after numbers
   from the same test in the packet.

Rules for the corpus: fixtures are checked in, tests need no
assembler, no JDK, and no network. Regeneration is author-only, like
behavior fixtures. A pair that cannot be made equal is a named gap
in the packet, not a normalization rule added to the harness.
