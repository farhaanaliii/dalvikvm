# Behavior fixtures

Each fixture is a triple of files in this directory, named after a single
public Java class with a `main` method:

| File | What it is |
|---|---|
| `<Name>.java` | The source program. Provenance only - it is never compiled or run by the test suite. It exists so a reader can see exactly what the fixture tests and so the fixture can be regenerated. |
| `<Name>.dex` | The program compiled once with `javac` and dexed once with D8. This is the artifact the VM actually executes under test. |
| `<Name>.expected` | The program's stdout, captured once by running it on a real JDK. The JDK is the oracle: this file is never hand-written or edited to match the VM. |

## How the tests consume a fixture

`crates/dalvikvm-cli/tests/it/behavior.rs` runs each fixture through one shared helper:

```rust
fn check(name: &str) {
    let expected = std::fs::read_to_string(dir.join(format!("{name}.expected"))).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
        .arg("-cp").arg(dir.join(format!("{name}.dex"))).arg(name).output().unwrap();
    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected);
}
```

So `cargo test` is fully self-contained: no JDK, no Android toolchain, no
network. It runs the dalvikvm binary on the checked-in `.dex` and diffs its
stdout byte-for-byte against the JDK-captured `.expected`.

## Regenerating fixtures (authors only)

Regeneration is a manual, one-time step when a fixture is created or its
source changes. `cargo test` never does it.

Toolchain used for every committed fixture:

- JDK 17 (`javac` + `java`)
- Android build-tools 34.0.0 (`d8`)
- D8 flag: `--min-api 21`

The script `scripts/regenerate_fixtures.py` performs the whole recipe. It
reads two environment variables (both required, no defaults):

- `JDK_HOME` - root of the JDK 17 install
- `ANDROID_BUILD_TOOLS` - the build-tools 34.0.0 directory containing `d8`

```sh
export JDK_HOME=/path/to/jdk17
export ANDROID_BUILD_TOOLS=/path/to/android-sdk/build-tools/34.0.0
python3 scripts/regenerate_fixtures.py            # all fixtures
python3 scripts/regenerate_fixtures.py NumbersBehavior   # one fixture
```

Per fixture it runs `javac -d <tmp> <Name>.java`, then
`d8 --min-api 21 --output <tmp>` over the class files, renames the resulting
`classes.dex` to `<Name>.dex`, and runs `java -cp <tmp> <Name>` to capture
`<Name>.expected`.

After regenerating, run `cargo test -p dalvikvm-cli --test it behavior::`: a regenerated fixture
must still pass against the current VM. If `.expected` changes for an
unchanged `.java`, the JDK/toolchain changed, not the VM - investigate
before committing.

## D8 backport caveat

At `--min-api 21`, D8 desugars newer Java APIs into synthetic backport
classes in the output dex (for example Java 11 `String` methods such as
`strip`, `isBlank`, and `repeat` become `$$ExternalSyntheticBackport`
calls). Programs using those APIs therefore behave exactly as they would
on a real min-api-21 Android runtime. Do not chase diffs in that area as
VM bugs, and prefer APIs that exist at API 21 when writing fixtures.

## Adding a new fixture

1. Write `tests/fixtures/<Name>Behavior.java`: one public class named after
   the file, a `main` that prints deterministic, labeled lines (no timing,
   no unseeded randomness, no host-specific paths). Wrap expected-exception
   cases so the exception class name is printed instead of crashing the
   program.
2. Add one entry to `crates/dalvikvm-cli/tests/it/behavior.rs`:
   `#[test] fn <name>_behavior() { check("<Name>Behavior"); }`
3. Run `scripts/regenerate_fixtures.py <Name>Behavior` with the environment
   above to produce the `.dex` and `.expected`.
4. Run `cargo test -p dalvikvm-cli --test it behavior::`. The fixture must pass as generated.
   If a line diverges, that is a VM bug: do not edit `.expected` and
   do not quietly drop the line - fix the VM until the line passes. If
   the fix is out of scope for the current change, say in the fixture
   source comment which lines are held out and why, and treat restoring
   them as follow-up work, not a permanent state.
