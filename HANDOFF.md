# dalvikvm ECJ/D8 task — handoff report

Date: 2026-10-02. Written so another AI (or a future session) can continue without
redoing the investigation. Farhan's instruction: do NOT clean up anything
(temp files, debug examples, test artifacts) until he asks.

## 1. Objective

Make Farhan's Rust Dalvik VM (`~/workspace/android/dalvikvm`) execute the
ECJ / D8 / apksigner artifacts from `kosei-toolchain`, then wire desktop
kosei (`~/workspace/android/kosei`) to use that `dalvikvm` binary, ending
with a complete non-Android Kosei APK build. One `.patch` file per changed
repo at the end. Follow `~/AGENTS.md` coding rules (PascalCase classes,
snake_case vars/methods, minimal DRY, no AI slop).

Rust commands need: `export PATH="$HOME/.cargo/bin:$PATH"`

## 2. Repos and environment

- `~/workspace/android/dalvikvm` — private GitHub repo, imported via GitHub
  MCP (NOT a git clone). Local git init 2026-10-01, baseline commit `0e0dd46`.
  No remote configured. All VM fixes are uncommitted working-tree changes.
- `~/workspace/android/kosei` — public repo, real git clone. Draft desktop
  resolver edits uncommitted in `src/kosei/constants.py`, `src/kosei/dalvikvm.py`.
- `~/workspace/android/kosei-toolchain` — clean.
- Toolchain (installed): `~/.kosei/toolchain/` contains `ecj.jar` (embeds DEX,
  1057 classes), `d8.dex`, `apksigner.dex`, `android.jar` (26 MB),
  `android.classes.jar` (5 MB), `debug.pk8`, `debug.x509.pem`.
- `ecj.jar` is used as `-cp` (the VM loads its embedded DEX). `d8.dex` /
  `apksigner.dex` are passed as the DEX file directly.

## 3. What works right now

- `d8 --version` → prints `D8 8.2.2-dev`. D8 also runs its real compilation
  pipeline on a 7.3 MB input (slow interpreter, no crashes). A small-dex-input
  hang is still open.
- `apksigner version` → prints `0.9`. Signing phase hits a suspected VM
  register-handling bug in the `new-instance` → `invoke-direct <init>` →
  `invoke-static` chain (`RandomAccessFile.<init>` was implemented, but null
  still reaches `DataSources.asDataSource`).
- ECJ: starts, parses args, builds classpath, and compiles **single-threaded**
  without NPEs or hangs. It now reports *real compiler diagnostics* instead
  of crashing — but `Hello.java` still does not compile (see §6 blocker).

## 4. VM fixes implemented (all uncommitted in dalvikvm working tree)

`src/native.rs` (+2199/-251 lines), `src/interp.rs`, `src/vm.rs`,
`src/dex.rs`, `src/main.rs`, `src/opcode.rs`:

- Arity-aware `invoke_instance_method` (name-only resolution was corrupting
  D8's obfuscated arg-parsing lambdas).
- `String.lastIndexOf`/`indexOf` shorty-based dispatch (primitive-char vs
  String overloads were mixed up → NPEs in ECJ arg parsing).
- `StringTokenizer`, `String.<init>` variants, `codePointAt`/`charCount`,
  `replaceAll`.
- `ArrayList.remove(int)` as native; `ArrayList.toArray(T[])` now fills the
  caller-provided array (was always allocating).
- `ArrayList.addAll`, `ArrayDeque`, `ByteBuffer` natives.
- `Charset.decode(ByteBuffer)`, `CharBuffer.array()`, `CharBuffer.remaining()`.
- `Collections.EMPTY_LIST`/`EMPTY_SET`/`EMPTY_MAP` synthesized statics
  (EMPTY_SET/MAP are ArrayList-shaped — review for correctness later).
- `Class.getClassLoader()`, `System.getProperty(key, default)`,
  `File.pathSeparator`, correct `Math.ceil`/`floor` wide reconstruction,
  `Collections.synchronizedList` return width.
- `RandomAccessFile`: constructors, `length()`, `seek()`, `getFilePointer()`,
  `close()`, `setLength()`.
- `ResourceBundle.getBundle/getString/getKeys` (reads `.properties` from jars
  on `java.class.path`), `java.text.MessageFormat.format` (`{n}` replacement).
- `File.getCanonicalPath` via `std::fs::canonicalize`.
- `format_arg()`: converts `ArrayData::Char` to Rust String (fixes `[C@…`
  garbage in ECJ diagnostic output).
- Opt-in Dalvik fault reporter: `DALVIKVM_PRINT_EX=1` prints exception type,
  detail message, Dalvik frames, register dump, disassembly. KEEP (no cleanup).
- **CharOperation natives** (`org/eclipse/jdt/core/compiler/CharOperation`):
  `lastIndexOf(C[C)I`, `lastIndexOf(C[CI)I`, `indexOf(C[C)I`, `indexOf(C[CI)I`,
  `indexOf([C[CZI)I`, `subarray([CII)[C`, `subarray([[CII)[[C`,
  `equals([C[C)Z`, each signature-checked. Dispatched from `interp.rs`
  *before* DEX resolution (these methods have DEX code, so the normal
  `is_native_class` path never fires for them). Reason: the interpreter
  mis-executes this class's char[] loops (root cause not isolated); natives
  are correct and faster.

## 5. Key discoveries (do not rediscover)

1. **ECJ must run single-threaded.** The VM does not execute Java threads, so
   ECJ's `ProcessTaskManager` waits forever. Fix: pass
   `-Djdt.compiler.useSingleThread=true`
   (sets `batchCompiler.useSingleThread`; verified in ECJ 3.27.0 source).
   Kosei's ECJ invocation will need this flag added.
2. **`String.lastIndexOf` shorty bug** was the original ECJ arg-parsing NPE.
3. **"The public type X must be defined in its own file"** was caused by
   `CharOperation.lastIndexOf/subarray` mis-execution → `CompilationUnit`
   computed a wrong `mainTypeName`. Fixed by the CharOperation natives (§4).
4. **ECJ diagnostic messages** use `ResourceBundle` +
   `MessageFormat` with **1-based** placeholders (`{1}`, not `{0}`). The VM's
   `MessageFormat` only substitutes `{n}` when the arg is a recognized
   `DalvikObject::String`; ECJ's `String[]` args arrive as
   `Instance("Ljava/lang/String;")` objects, so you see raw `{1}` plus
   `Ljava/lang/String;@xxxx` garbage and a `REPORT` prefix (leftover debug
   marker in `format_arg`). To read the real message, pipe stderr through
   `cat -A` and look at the `REPORT…` line.
5. `d8.dex`/`apksigner.dex` run directly; `ecj.jar` runs via `-cp` with main
   class `org.eclipse.jdt.internal.compiler.batch.Main`.

## 6. Current blocker (exact state)

ECJ now reports genuine compiler errors for a trivial `Hello.java`:

```
The type {0} cannot be resolved. It is indirectly referenced from required .class files
```

Repro (test file at `/tmp/d8test/src/Hello.java`, recreated 2026-10-02 —
note `/tmp` is wiped on VM replacement, recreate as needed):

```bash
cd /tmp/d8test && rm -rf out && mkdir -p out
~/workspace/android/dalvikvm/target/release/dalvikvm \
  -Djdt.compiler.useSingleThread=true \
  -cp ~/.kosei/toolchain/ecj.jar \
  org.eclipse.jdt.internal.compiler.batch.Main \
  -proc:none -16 \
  -cp ~/.kosei/toolchain/android.classes.jar \
  -d out -sourcepath src src/Hello.java
```

Same result with `android.jar` (26 MB) instead of `android.classes.jar`.
Passing `-bootclasspath <jar>` instead aborts earlier:
`IllegalArgumentException` in `Main.validateClasspathOptions`
(`DALVIKVM_PRINT_EX=1` shows the trace). Hypothesis: ECJ needs a real
bootclasspath (the Android runtime on-device); the VM sets no
`sun.boot.class.path`, and the classes in `android*.jar` reference types
ECJ cannot resolve from `-cp` alone. Next step: investigate
`Main.validateClasspathOptions` / `handleBootclasspath` in
`/tmp/ecjsrc` (ECJ 3.27.0 sources, re-downloaded 2026-10-02 — also in /tmp,
will vanish on VM replacement; re-fetch from Maven Central if needed).

## 7. Kosei desktop wiring (draft, uncommitted, untested)

`src/kosei/dalvikvm.py` resolves the VM binary in order:
`/system/bin/dalvikvm` → `/apex/com.android.art/bin/dalvikvm` →
`$DALVIKVM` → `~/.kosei/dalvikvm` → `PATH`, with a clear error when missing.
ECJ/D8/signing go through `_require_vm()`. Kosei's ECJ command:

```
dalvikvm -Djava.io.tmpdir=<tmp> -Xmx256m -cp <toolchain>/ecj.jar
  org.eclipse.jdt.internal.compiler.batch.Main
  -proc:none -16 -cp <android.classes.jar:generated:libs>
  -d <classes> -sourcepath <src> <sources...>
```

Still to do: add `-Djdt.compiler.useSingleThread=true`, verify end-to-end,
resolve Linux `aapt2`/`zipalign` availability (no OpenJDK workarounds —
implement via the VM per Farhan's constraint).

## 8. Promised follow-ups (Farhan's words)

- After D8 produces output: run an **interpreter-speed optimization round**.
- One WhatsApp update per completed Dalvik VM/Android fix (not batched).
  Note: main chat cannot inject into the WhatsApp side chat; since 2026-10-02
  these go to the main chat.
- Deliver one `.patch` per changed repo at completion
  (`git diff` in dalvikvm; `git diff` in kosei).
- Farhan offered to log into ChatGPT etc. via the Muse app browser when the
  task reaches a real stop — tell him when it does.

## 9. Debug/leftover notes for the next AI

- `DALVIKVM_PRINT_EX=1` — Dalvik fault reporter (keep).
- `examples/` contains many `check_*.rs`, `dis*.rs`, `dump*.rs` diagnostic
  tools from the investigation — do not delete (no-cleanup rule).
- `examples/findstr.rs` deleted (was already gone before the no-cleanup
  instruction surfaced; `DALVIKVM_DBG_EX/_FILE/_THROW` blocks removed in the
  same earlier pass).
- ECJ 3.27.0 sources: `/tmp/ecjsrc` (ephemeral). Key files:
  `org/eclipse/jdt/internal/compiler/batch/Main.java`,
  `.../batch/CompilationUnit.java`, `.../lookup/CompilationUnitScope.java`,
  `org/eclipse/jdt/core/compiler/CharOperation.java`,
  `org/eclipse/jdt/internal/compiler/problem/ProblemReporter.java`.
- The `([C[CZI)I` `indexOf` native uses ASCII-only `toLowerCase`; fine for
  now, revisit if case-insensitive matching misbehaves.
- `equals` native only supports `([C[C)Z`; other overloads fall back to DEX
  execution (may be broken — watch for it).
