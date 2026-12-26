# Canonical IR fixtures

One central form: the dex frontend and the smali frontend both emit the
same canonical Program IR (Stage 1 types on `feat/ir-core`: `Op`,
`Operand`, `Insn`, `Payload`, `Try`, `Program::validate`). No dex writer,
no smali printer. These fixtures pin that shape from the smali side so a
frontend cannot invent a second form.

Each positive fixture is a pair:

- `<Name>.smali`: the smali source, one class, each fixture proving a
  distinct shape. No duplicate cases.
- `<Name>.expected-ir`: the canonical IR the smali frontend must emit,
  in Stage 1 vocabulary. Targets are instruction indexes, references are
  symbolic, payloads are lifted out of the instruction stream. The last
  `result` line is the observable outcome once execution reads the IR.

Hostile fixtures live in `hostile/`: `<Name>.smali` plus `<Name>.error`
naming the defect category. The frontend must fail cleanly with an error
naming the defect: no panic, no partial Program.

Status on this branch (cut from dev `532ec84`, before the IR types land
there): there is no smali frontend and no IR execution yet, so end-to-end
hello execution is blocked, stated plainly.

Integration dependency, explicit: this branch is based on dev `532ec84`
and its vocabulary comes from `feat/ir-core` `739a1db` (Stage 1 canonical
Program IR spec and types), which is not on dev yet. Landing order
matters: `feat/ir-core` must land on dev before or with this branch, and
the `.expected-ir` notation may need to change with the Stage 1 shape
when it lands. Do not land this branch against a different IR shape
without rechecking every `.expected-ir` file against it.

Temporary duplication, required follow-up: `tests/ir_fixtures.rs` carries
duplicated `OPS` and `OPERANDS` string lists because dev has no `ir`
module to import. Those lists must be replaced by importing the real
`Op` and `Operand` enums when the IR lands on dev. That replacement is a
required follow-up at integration time, not a nice-to-have, and the
string lists must not survive it. `tests/ir_fixtures.rs` validates
the corpus itself today: pairing, canonical vocabulary, target ranges,
register bounds, label resolution, hostile defect presence, and full
`Op` coverage across the positive set. When the frontend lands, the same
pairs become direct frontend diffs and the hostile categories become
error assertions, with no fixture rewrite.

## Dex equal-diff corpus plan

Goal: for the same program, dex frontend IR equals smali frontend IR,
byte for byte as a `Program` value. Any difference is a frontend bug,
never a formatting difference to normalize away in the test.

Corpus, in order:

1. Seed pairs from this directory: assemble each positive `.smali` to dex
   with the reference assembler at fixture-authoring time, check the dex
   in beside the pair, and diff both frontends against `.expected-ir`.
   Hello first, it is the smallest end-to-end shape.
2. Existing behavior fixtures: the checked-in `.dex` files under
   `tests/fixtures/` (126 at plan time) are the dex side. Disassemble a
   rotating subset to smali at authoring time, check that smali in under
   `tests/fixtures/ir/corpus/`, and diff. Start with the smallest:
   `ArrayAccessBehavior`, `ArrayStoreBehavior`, `StringsBehavior`,
   then one per opcode family the positive set does not already cover
   through a real program (switch payloads, tries, annotations, debug
   locals, filled-new-array range forms).
3. Hostile dex: reuse `tests/dex_corpus_fuzz.rs` mutations. A mutated dex
   either fails cleanly in the dex frontend or produces a Program that
   passes `Program::validate`. Never a panic, never an out-of-range id.
4. Scale check, heavy gate only (not this lane): one large real dex
   through both frontends where a smali form exists, IR equality plus
   validate, timed separately per frontend. Performance loss outside
   normal spread blocks integration, with before and after numbers from
   the same test in the packet.

Rules for the corpus: fixtures are checked in, tests need no assembler,
no JDK, and no network. Regeneration is author-only, like behavior
fixtures. A pair that cannot be made equal is a named gap in the packet,
not a normalization rule added to the harness.
