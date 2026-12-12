# AGENTS.md

dalvikvm is a standalone Dalvik bytecode runtime in Rust. It executes
`classes.dex`, `.jar`, and `.apk` inputs without a host JVM or Android
runtime. The Java class-library surface is implemented as native Rust code.

## Commands

- Build: `cargo build --release`
- Run: `target/release/dalvikvm -cp classes.dex com.example.Main`
- Test all: `cargo test --release --tests`
- Test one suite: `cargo test --release --test behavior`
- Check: `cargo check --release`
- Lint: `cargo clippy --release --all-targets`

Examples in `examples/` do not currently compile against the library API.
Do not treat example failures as regressions from an unrelated change, and
do not fix them inside an unrelated commit.

## Repository map

- `src/main.rs`: command-line entry point
- `src/lib.rs`: public library surface
- `src/dex.rs`: DEX parsing
- `src/opcode.rs`: opcode definitions and predecoding
- `src/interp.rs`: register interpreter and dispatch
- `src/vm.rs`: heap, classes, fields, garbage collection, invocation
- `src/native.rs`, `src/native/`: Java class-library natives by package
- `src/threading.rs`: guest thread support
- `tests/behavior.rs`: end-to-end fixtures diffed against JDK output
- `tests/fixtures/`: fixture `.java`, checked-in `.dex`, `.expected`
- `tests/native_test.rs`, `tests/native_fixes.rs`: direct native-call tests
- `tests/vm_test.rs`, `tests/unimplemented_native_test.rs`: VM-level pins
- `scripts/regenerate_fixtures.py`: fixture regeneration, authors only

## Architecture notes

- This is a general bytecode runtime. Do not add application-specific or
  tool-specific hacks, names, fixtures, or special cases. External programs
  may expose bugs; fix the general semantics and name fixtures by API or
  bytecode shape.
- Field storage has multiple homes: declared slots, overflow storage, and
  collection state. Equality, hashing, copying, and reflection must see all
  of them.
- Removing a materialize or sync step changes semantics. Audit every reader
  of the previously synced state first.
- Predecoding also walks switch and fill-array payload words, which decode as
  fake instructions with huge register operands. Clamp derived sizes to the
  declared register count.
- Unimplemented behavior must fail visibly or be documented as unimplemented.
  Never return a plausible-looking wrong result. Known gaps include regex
  backreferences/lookarounds and `MathContext.hashCode`.

## Code style

- Match the conventions of the file being edited.
- `PascalCase` types, `snake_case` functions and variables.
- Self-documenting code; comments only where logic cannot explain itself,
  except mandatory safety invariants beside `unsafe` code.
- Strict contracts: access schema-guaranteed values directly. No fallback
  defaults, dual-key fallback chains, redundant coercions, or swallowed
  errors. Missing required data fails fast.
- Configuration comes from the environment as-is; do not add code defaults
  for paths, hosts, ports, or credentials.
- Opening braces stay on the declaration line. Blank lines separate logical
  groups, not every statement.
- Prefer modifying existing files over adding new ones. Ask before adding a
  dependency.

## Testing

- Every correctness fix needs a regression test that fails without the fix.
- New behavioral coverage belongs in `tests/behavior.rs` first. Direct-call
  tests pin one native contract; they do not prove the interpreter path.
- Never hand-edit fixture `.dex` or `.expected` files. Regenerate fixtures
  with `scripts/regenerate_fixtures.py`; see `tests/fixtures/README.md`.
- Performance changes need an A/B on the same workload, plus the full test
  suite. Small synthetic benchmarks alone do not prove a performance claim.
  Revert candidates with no measured gain.

## Boundaries

- Ask before starting JIT work, changing the public library API, adding a
  dependency, or changing repository visibility or releases.
- Do not commit verification artefacts, benchmark logs, reports, or secrets.
- `README.md` describes the project. It is not a progress log.
- `CONTRIBUTING.md` and `tests/README.md` hold contributor-facing detail;
  keep this file limited to what an agent needs before editing.

## Commits

- Work on a branch; never commit directly to `main`.
- Small, focused commits, one concern each, tree building and tested.
- Commit subjects use a short prefix such as `fix:`, `perf:`, `test:`, or
  `docs:`, followed by a plain description of the change.
