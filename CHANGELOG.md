# Changelog

## [Unreleased]

Since 0.2.0-beta.1, on dev only; no version, tag, or release
yet. The library surface was rebuilt into a supported narrow
facade and the workspace split into five lockstep crates,
none published to crates.io. 759 tests pass on dev.

- Public API safety: `Vm::shutdown` and `Drop` join guest
  threads, daemon included; shutdown is idempotent and
  terminal. `execute_method` returns a typed `ExecuteError`:
  guest exceptions and host traps (sandbox, budget, shutdown)
  are distinct values, never panics for embedders.
- DexFile boundary: parsed dex is immutable and inspectable
  without a `Vm` (`class_names`, `find_class`, `get_field`,
  `get_method`); interned ids, class objects, and static
  slots live in each Vm's own runtime state, so one parsed
  dex shared across Vms shares no runtime state.
- Workspace crates: `dalvikvm-ir`, `dalvikvm-dex`, and
  `dalvikvm-smali` split out under the `dalvikvm` runtime,
  and the command line binary is its own `dalvikvm-cli`
  package. All five version in lockstep at the beta.1
  version with `publish = false`; parsers pull no TLS,
  regex, or timezone dependencies.
- Facade: `Vm::builder()` (dex, properties, heap/stack
  limits, execution budget, captured stdout, sandbox
  limits) returns a boxed `Vm`; `run_main` and `call_static`
  through the narrow `Value` type (primitives, `String`,
  `Null`; no heap ids cross, mismatch fails by name before
  guest code runs). Cargo features: `default = ["smali"]`,
  `default-features = false` drops the smali crate.
- Sandbox: process isolation worker with OS limits and a
  scrubbed environment, Linux Landlock/seccomp/namespaces,
  Windows Job Object limits with honest unavailable-windows
  naming for file and network restriction. Beta, not
  guaranteed secure, same user account.
- Examples and docs: nine standalone examples including
  `sandbox_limits`; CI gates docs changes and runs the
  feature matrix and every example.

## [0.2.0-beta.1] - 2026-12-28

First beta of the 0.2 line, still a prerelease, not stable.
Compared with 0.1.0-beta.3, the core was rebuilt around one
canonical Program IR: dex and smali are two frontends into the
same IR and only the IR executes. Embedders can build that IR
with the fluent builder, direct structs, the `smali!` macro or
raw opcodes. Method handles, call sites and lambdas run, and
parameter annotations reach reflection. 684 tests pass,
including 126 behavior fixtures. Frozen supported tools
(ECJ 3.27.0, D8/R8 8.2.47, apksigner 0.9, manifest-merger
32.5.3) produce byte-identical artefacts with zero
unimplemented hits. No dex writer, no smali writer, no JIT.

- Canonical IR: dex and smali lower into one immutable
  `dalvikvm::ir::Program` with interned ids, instruction-index
  branches, typed annotations, debug info and try/catch. The
  interpreter executes IR only; there is no separate dex or
  smali execution path to drift apart.
- Front doors: fluent `ProgramBuilder`, direct
  `ClassDef`/`MethodDef` structs, `dalvikvm::smali!` embedding
  a smali string literal, and validated raw opcodes through
  `MethodBuilder::raw`. Examples cover each door with exact
  expected output.
- Smali input: a `.smali` file on the classpath runs through
  the smali frontend into the same IR; unsupported directives
  and mnemonics fail by name. Classpath entries mix freely:
  directories and archives load their `.dex` and `.smali`
  entries in sorted order, duplicate classes keep the first
  definition, and central loading caps fail over-cap inputs
  by name before they are read whole.
- Invoke and reflection: method handles, method types, call
  sites, lambda bootstraps and static annotation values have
  typed IR homes from both frontends. Parameter annotations
  and parameter names reach reflection.
- Hardening: annotation nesting is depth-capped, differential
  fuzz covers truncation, injection and mutation families,
  and vague error messages now name the unsupported feature.
- Install and docs: one-command installers for Linux and
  Windows verify SHA256 against a published manifest before
  installing, with a version pin that skips the manifest.
  The website and docs are generated from one markdown
  source, including a complete 256-value opcode table.
- Performance and size: dex operands decode once for
  predecode, zip directory lookup is cached, startup no
  longer builds the VM for `--version`/`--help`, symbols are
  stripped, and unused/duplicate dependencies were removed.
  The Linux x86_64 release binary is about 10.0 MB.

## [0.1.0-beta.3] - 2026-12-26

Third beta, still a prerelease, not stable. Since beta.2: hostile
input hardening for dex, zip, and XML, parallel class-def parsing
with a `--threads` control, real executor pool worker threads and a
real `Phaser`, clippy clean across all targets, and five
differential fuzz families (crypto, NIO, streams, concurrent,
dates) diffed against a real JDK. 508 tests pass, including 126
behavior fixtures. Frozen supported tools (ECJ 3.27.0, D8/R8
8.2.47, apksigner 0.9, manifest-merger 32.5.3) produce
byte-identical artefacts with zero unimplemented hits. Known gaps
unchanged in kind: no JIT, guest bytecode still runs one thread at
a time under the GIL, parallel streams run sequentially,
`CompletableFuture` runs inline, periodic scheduling is
unimplemented and fails visibly.

- Hostile input hardening: dex materialization budget, zip64
  bounds, a 512 MB zip entry cap, XML attribute, entity, and
  ATTLIST expansion charges, DOM append fixes, an ATTLIST meta
  cache, and a ResourceBundle zip entry cap. 2,788 deterministic
  mutations that previously produced timeouts and panics now fail
  cleanly. Residual bounds are named in the code: a few quadratic
  paths remain on adversarial shapes, legit zip entries over
  512 MB are refused, and the ResourceBundle disk path is still
  uncapped.

- Dex files with 512 or more class defs parse class defs on
  bounded workers over immutable shared bytes, merging in class
  index order with first error by index. `--threads <n>` (or
  `DALVIKVM_THREADS=<n>`, arg wins) controls the count: 1 is fully
  sequential, explicit 1 to 64 is honored exactly, above 64 fails
  plainly, and the default caps at 4. Below 512 class defs parsing
  is always sequential, and a refused thread spawn falls back to
  sequential parsing with identical output.

- Executor pools now run tasks on real guest worker threads
  instead of inline: shutdown, `shutdownNow`, rejection policies,
  cancel, exception causes, scheduled delay, ForkJoin and the
  common pool, worker replacement, and queue identity and capacity
  semantics. `Phaser` is a real implementation (parties, arrivals,
  phase, termination, parents, `onAdvance`) instead of a no-op
  returning 0, which had let a chunked-digest caller read a digest
  array before its workers wrote it.

- Differential fuzz round 2, five families, each with JDK-diffed
  behavior fixtures: crypto (`HexFormat`, RSA), NIO (buffers,
  `FileChannel`, memory mapping, directory streams, path
  relativize), streams (lazy pipeline, collectors, `Optional`,
  comparators), concurrent, and dates (`java.time` core plus
  legacy date fixes).

- Breaking for embedders: `CallbackTarget::Dex` now holds a
  reference (`Dex(&'static CallbackDexTarget)`) instead of an
  owned value, shrinking the enum from 216 to 16 bytes. Code
  constructing or matching that variant needs updating.

- Clippy is clean across all targets with no blanket
  allow/expect added. Windows CI passes: the file-not-found
  behavior test now normalizes host OS error wording, which
  differs between Windows and Linux in both the JDK and this VM.

## [0.1.0-beta.2] - 2026-12-22

Second beta, still a prerelease, not stable. Since beta.1: XML support
(DOM, SAX, identity serialization) with manifest-merger 32.5.3 merging
byte-identical to the JVM oracle on tested inputs, one native dispatch
route replacing the direct/generic split, String, map, and io method
work, and a supported-tools matrix in COMPATIBILITY.md stating exact
tested versions and limits. Latest quiet Linux gate, steps separate:
ECJ 3.107s, D8 22.571s, apksigner sign 0.141s. Known gaps: no JIT,
guest threads serialized, XPath/XSLT/validation/XInclude missing,
regex backreferences and lookarounds unsupported, crypto narrow.

- Unimplemented natives now fail visibly instead of succeeding
  silently. A missing method, constructor, or interface default
  throws `UnsatisfiedLinkError` naming class, method, and signature;
  a missing static field throws `NoSuchFieldError`; inherited
  natives resolve to the declaring ancestor body, receiver unchanged.
  The silent exception allowlist is empty.
  `--report-unimplemented` recording and summary are unchanged.
  Programs that relied on a missing native returning null, 0, or
  void now stop with a named error instead of producing wrong or
  empty output with a success exit.

- Fixed `Writer.append` for `OutputStreamWriter`, `FileWriter`,
  `BufferedWriter`, and `PrintWriter` receivers. All three overloads
  now reach the writer body instead of falling through unimplemented,
  which previously let manifest-merger's CLI exit successfully with
  a 0-byte merged manifest. The CLI now writes output byte-identical
  to the JVM oracle on tested inputs.

- Proven missing bodies added where the visible-failure flip exposed
  them, each with a JDK-diffed behavior fixture: zip streams, typed
  buffers and `BufferedReader.read`, enum constants and `valueOf`,
  throwable cause and message, text grouping, legacy util types,
  primitive stream iterators, concurrent queue and `FutureTask`,
  security providers, `Console` with real terminal state, and the
  `Map.compute` family (`compute`, `computeIfAbsent`,
  `computeIfPresent`, `merge`) for every registered Map receiver.
  Dex subclasses of `Writer`, `Reader`, `InputStream`, and
  `OutputStream` now receive base convenience calls through their
  guest overrides.

- XML support: a hand-written namespace-aware XML 1.0 parser core
  (elements, attributes, text, comments, CDATA, processing
  instructions, internal entities, DOCTYPE with ATTLIST defaults,
  encoding declarations, line and column tracking) behind
  `javax.xml.parsers`, `org.w3c.dom`, `org.xml.sax`, and
  `javax.xml.transform` identity serialization. DOM nodes are heap
  objects, so node identity, live NodeList and NamedNodeMap views,
  mutation, clone, import and adopt work through the existing GC.
  External entities and external DTD subsets are never fetched; an
  EntityResolver may supply content, otherwise external entities are
  skipped and reported. Entity expansion and nesting are bounded, and
  malformed input throws SAXParseException with line and column.
  Six behavior fixtures cover parse, mutation, SAX, serialization,
  hostile input, and factory configuration against JDK 17 output.
  XPath, XSLT stylesheet compilation, DTD and Schema validation, and
  XInclude are not implemented and fail visibly.

- Gaps found running a large real-world dex program end to end:
  SAX factory features now reach the parser and reader, the Xerces
  `disallow-doctype-decl` and `load-external-dtd` features are
  recognized with JDK defaults and the disallow fatal error, XML
  exception `getMessage` and `toString` answer real messages, and
  empty namespace URIs normalize to null. `TreeMap.descendingMap`
  returns a live reversed view, `SortedMap.comparator` answers the
  stored comparator, `Comparator.reversed`, `nullsFirst` and
  `nullsLast` wrap arbitrary comparators, `Stream.flatMap` and
  `Collectors.mapping` work, the `toSet` collector collapses
  duplicates, `CharBuffer` gains allocate, wrap, get, put, append,
  read, duplicate and slice, `Reader.read(CharBuffer)` advances the
  buffer position, and `Reader` and `CharBuffer` carry their
  `Readable` parents. Behavior fixtures for collections, streams,
  buffers, strings and XML cover each fix against JDK 17 output.

- Native dispatch is now one route. Resolution chooses the declaring identity, registration maps it to exactly one body (an exact registered body or the package body), and the resolved native target carries that body plus its validation proof. Invocation runs the body through the single `NativeCall` ABI with no registry lookup and no route discovery. The direct-versus-generic split, receiver-exact gate, and handler routing are deleted. Collection, map, set, list, deque, and iterator bodies absorbed the dex callback, view sync, and unmodifiable fallbacks the old second route carried, so subclass and view receivers keep their semantics through the same body.

- `ByteBuffer.put`, `putShort`, `putInt`, `putLong`, and `ShortBuffer.put` (relative and absolute) now run as registered bodies through the one native route. Profile showed 94,048 `ShortBuffer.put` and 89,872 `ByteBuffer.put` generic calls in the D8 stage.

- `Arrays.copyOf` (two-argument overloads) now runs as a registered body through the one native route. Profile at the stream slice showed 57,965 generic calls in the D8 stage.

- `java.util.stream` and `Spliterator` handler arms (103 arms, 1603 lines) moved out of the giant `java.util` invoke match into a cold helper (`stream_invoke`), dispatched at the end of the hot match so shared `Stream`/`BaseStream`/`Collection` arms keep priority. Invoke is now about 5,776 lines. No body changed.

- `java.util.jar.Attributes`, `java.util.Random`, and `android.util.Log` handler arms (23 arms, 273 lines) moved out of the giant `java.util` invoke match into cold helpers (`jar_invoke`, `random_invoke`). Shared map arms for `Attributes` stay in the hot match ahead of the dispatch. No body changed.

- `java.util.Locale` and `ResourceBundle` handler arms (10 arms, 114 lines) moved out of the giant `java.util` invoke match into a cold helper (`locale_invoke`). No body changed.

- `java.util.Calendar`, `GregorianCalendar`, `Date`, and `TimeZone` handler arms (26 arms, 544 lines) moved out of the giant `java.util` invoke match into a cold helper (`calendar_invoke`), so the hot match carries one dispatch arm. No body changed; unknown methods still fall through to `None`.

- More registered bodies: `Integer`
  `numberOfLeadingZeros`, `numberOfTrailingZeros`, `bitCount`, and
  `highestOneBit`; `IdentityHashMap` and `ConcurrentHashMap`
  `containsKey`; `LinkedList` and `ArrayDeque` `getFirst` and
  `getLast`; `LinkedList.remove()`; `TreeSet` and
  `ConcurrentSkipListSet` no-arg constructors; `EnumSet` and
  `ConcurrentSkipListSet` `size` and `isEmpty`. Each shares the
  existing package body.

- The next eight repeated method names are named once as
  `METHOD_*` constants beside the first tier: `get`, `remove`,
  `add`, `forEach`, `clear`, `accept`, `put`, and `close`, 310
  match and dispatch sites in all. The one guest-string `"get"`
  (an HTTP request method in a net test) keeps its literal.

- `Integer.compare`, `Byte.compare`, and `Short.compare` handler
  arms now call the shared `integer_compare` registered body
  instead of repeating it. The bodies were identical (same arg
  slots, same `i32` comparison).

- `java.util.Optional`, `OptionalInt`, `OptionalLong`, and
  `OptionalDouble` handler arms (328 lines) moved out of the giant
  `java.util` invoke match into a cold helper (`optional_invoke`),
  so the hot match carries one dispatch arm at the same position.
  No body changed; unknown methods still fall through to `None`.

- `java.util.regex.Pattern` and `Matcher` handler arms (21 arms,
  659 lines) moved out of the giant `java.util` invoke match into a
  cold helper (`regex_invoke`), so the hot match carries one
  dispatch arm at the same position. No body changed; unknown
  methods still fall through to `None`.

- Four more handler arms share their direct-dispatch body:
  `AtomicReference.get`, `BitSet.get`, `Arrays.asList`, and
  `Arrays.equals`. The remaining direct/handler pairs keep separate
  bodies where semantics differ (multi-overload `valueOf`,
  `Object.equals`, `Character.isWhitespace`, string search
  overloads, receiver-checked setters).

- `java.util.jar.Manifest` and `java.util.UUID` handler arms moved
  out of the giant `java.util` invoke match into cold helpers
  (`manifest_invoke`, `uuid_invoke`, 393 lines), so the hot match
  carries one dispatch arm each. No body changed.

- The ten most repeated method names are named once as `METHOD_*`
  constants beside the `FIELD_*` keys: `toString`, `equals`,
  `hashCode`, `size`, `isEmpty`, `iterator`, `compareTo`, `valueOf`,
  `hasNext`, and `next`, 506 sites in all. The two `size` field
  sites in `java.io` keep their literal.

- Known native classes and their direct parents now live in one
  typed registry (`src/native/registry.rs`): 542 entries naming each
  class once with its parents, replacing the separate known-class
  list and the parent match. `Class.forName` gating and hierarchy
  walks read the same entries, so they cannot drift apart.

- Top cross-file field names are named once as `FIELD_*` constants
  beside the synthetic keys: `value`, `name`, `pos`, `buf`,
  `closed`, `count`, `path`, `value_high`, `cursor`, `time_low`,
  `time_high`, `out`, `in`, `comparator`, `ordinal`, `pattern`,
  `target`, `key`, `detailMessage`, `declaringClass`, `encoded`,
  `first`, `pos_hi`, `tz_id`, `socket_handle`, `done`, `method`,
  `modifiers`, `charset`, `parameterTypes`, `raw_offset`, `after`,
  `is_err`, `alive`, and `url`, 879 field sites in all. Non-field sites keep their literals: method names
  (`Enum.name`, `Stream.count`, `Pattern.pattern`, and similar) and
  annotation element lookups for `"value"`.

- Handler arms that duplicated a direct-dispatch body now call it:
  45 arms across primitives (value getters, `compare`/`compareTo`,
  rotates, `isNaN`/`isInfinite`, `Character` helpers), `Object` and
  `System` basics, `Objects`, `Collections.emptyList`/`emptySet`/
  `emptyMap`, map entry `getKey`/`getValue`, and buffer
  `capacity`/`remaining`/`hasRemaining` plus the `position`/`limit`
  getter branches. Only arms identical to the direct body moved;
  multi-overload `valueOf` arms, `Object.equals` (the direct body
  throws on a null receiver, the handler does not), and
  `Character.isWhitespace` (the handler also accepts U+001C to
  U+001F) keep their own bodies.

- Verbatim handler arms merged into or-patterns: 33 groups across
  zip (`Deflater`/`Inflater` `setInput`, `needsInput`, `finished`),
  primitives (`Integer`/`Byte`/`Short.compare`, float and double
  bit conversions), `Optional` family presence, `Date`/`Calendar`
  time, security `getEncoded`/`getAlgorithm`, reflect accessors,
  atomics, `Enum`/`SourceVersion`, and similar pairs now share one
  body each instead of identical copies. No body changed.

- Native parent table completed for every registered class: the
  remaining 92 classes with real parents and 41 Object-only classes
  now name them explicitly, the 18 parent types they reference
  (for example `Enumeration`, `Checksum`, `KeySpec`,
  `CompletionStage`, `Parcelable`) are registered, the bogus
  `java/nio/Charset` registry entry is gone, and the synthetic
  `Consumer$Collect` is registered with its `Consumer` parent.
  Only `Object` and root interfaces have no parent entry, and a
  table test pins that exact list.

- Interpreter errors are structured (`VmError`): the message and the
  fault report travel separately, the report attaches once at the
  innermost frame through a flag instead of a marker searched in the
  message string, and display renders it once. A guest message that
  happens to contain the old marker text no longer suppresses the
  report. `DecodedInsn` lays its hot fields out first, type-check
  cache misses outline cold, and invoke dispatch carries the
  profiling choice as a compile-time constant.

- Small methods containing integer/long division or remainder
  now run on the frameless tiny path instead of falling
  back to a full frame. Division by zero throws
  `ArithmeticException`, matching the general path. The tiny
  register file is rooted during allocation so a GC triggered by
  `new-instance` cannot sweep ids held only in tiny registers.
  The interpreter loop now compiles in a profiling and a
  non-profiling copy, so the hot copy carries no per-instruction
  profiling branches, and a pending heap-space error surfaces at
  the next GC poll (loop backedge or invoke) instead of being
  checked on every instruction.

- Structural cleanup: zero-reference public helpers and dead
  diagnostics removed, native field helpers shared from one place,
  wide-slot accessor names aligned, and synthetic field keys named
  once as constants. Docs now talk about tools in dex form
  (`ecj.dex`, `d8.dex`, `r8.dex`, `apksigner.dex`).
  `ResourceBundle.getBundle` now also reads `.properties` from
  classpath directories, so `ecj.dex` plus its resources directory
  prints its version and compiles. `CharSequence.isEmpty` now
  follows the default method (`length() == 0` on the receiver)
  instead of reading builder state, which reported every `String`
  and `CharBuffer` as empty, and buffer classes carry their
  `Comparable` (and for `CharBuffer`, `CharSequence`) parents.
  Native parent table completed for every registered exception
  and error, the channel, stream, concurrent and security
  interface chains, collection wrappers, and common concrete
  classes (`Properties`, `BitSet`, `Optional`, atomics), so
  catch matching and `instanceof` walk the real hierarchy. A
  table test now pins every registered throwable to a parent
  entry.

- ECJ, D8, R8, and apksigner now build a full Android app end to end
  under dalvikvm: ECJ compiles the app, D8 and R8 each produce a dex,
  and both APKs sign and verify. The R8 full-app dex is valid but not
  byte-identical to host JVM output.

- Hot map and iterator calls dispatch directly: `putIfAbsent` and
  `computeIfAbsent` on the concrete map classes, `IdentityHashMap.put`,
  and `LinkedHashSet`/`TreeSet` iterators no longer go through the
  generic native path. GC root unpinning is O(1) for nested native
  loops instead of scanning and shifting the pin list per element.

- GC now marks declared fields by their reference mask instead of
  treating every declared slot as an object id, and guest field stores
  are verified against the declared field type at bake time. Primitive
  field values no longer root unrelated heap objects, so large live
  graphs are retained at their real size.
- Native loops that hold guest objects across guest callbacks pin them
  as GC roots, so a heavily allocating callback cannot collect the
  iterator or element the native loop is still using.
- Dex-defined collection delegation now resolves the exact `Object`
  signatures for `Map.get`/`put`/`remove`, so primitive overloads on a
  guest map subclass cannot shadow them during `computeIfAbsent`,
  `putIfAbsent` and `replaceAll`.
- Iterator `remove` on a set removes the exact slot the iterator
  returned, so removing a map entry whose value mutated since the
  entry set was built no longer misses and loops forever.
- `List.sort` and `Collections.sort` sort dex-defined lists through
  their own `get`/`set`, so primitive-specialized guest lists are no
  longer silently left unsorted.
- Map view mutations write through: `removeIf`, `removeAll`,
  `retainAll` and `clear` on `entrySet`, `keySet` and `values` views
  now update the backing map instead of only the view.
- `Spliterator` support: collections, iterables and streams produce
  spliterators with characteristics, size estimates, `tryAdvance`,
  `forEachRemaining` and `trySplit`; `StreamSupport.stream` and
  `Spliterators.iterator` drain guest-defined spliterators through
  their own `tryAdvance`. `Stream.onClose` and `isParallel` are
  implemented.

- Object representation is smaller: iterator flags pack into one
  slot, collection hash caches box their cold payload, and cached
  string metadata packs into one word per heap slot. A collection
  state drops from 240 to 208 bytes and per-slot string metadata
  from 16 to 8 bytes, so large programs use less host memory.
- Heap accounting now models Java object sizes instead of Rust
  representation overhead, and interned strings, class objects and
  the valueOf cache are weak caches pruned by GC instead of roots.
  Large programs whose live set fits the heap limit no longer OOM
  from inflated accounting or ever-growing interned-string roots.
- Ensuring a collection state no longer invalidates its hash cache
  when the kind is unchanged; only real mutations do.
- Set and map lookups with a large collection key first try an
  identity scan, avoiding a full collection hash when the same
  object is already present.
- List hash prefix caching keeps per-length prefix hashes, so
  append, truncate-last, and edits near the tail reuse the cached
  prefix before the edited index.
- Heuristic object hashing reuses cached string hashes instead of
  recomputing them.
- List hash caching no longer snapshots and compares the whole prefix
  on every miss. A prefix version tracks append-only growth, so hashing
  a growing list only folds the appended tail.
- Direct dispatch now covers more hot general JDK calls: collection and iterator
  interface queries on native-backed receivers, primitive `compare`/`rotate`/`isNaN` helpers,
  `String.substring`, `BitSet.set`, deque `poll`/`peek`, sorted set
  `add`, and buffer `remaining`/`capacity`/`position`/`limit`.
  Sorted sets reject `null` with `NullPointerException` on this path,
  matching `TreeSet` and `ConcurrentSkipListSet`.

- Fixed `java.util.jar.Manifest` and `Attributes` map views recursing
  until the stack overflowed. Dex-defined Map delegation now applies
  only when `entrySet` itself resolves to dex code, so native-backed
  receivers (including dex subclasses of `HashMap` that inherit the
  native `entrySet`) use their native collection state, and the jar
  classes are allocated under their canonical descriptors.
  `Attributes` keys are stored as `Attributes.Name` objects with
  case-insensitive equality and hashing, so `putValue(String, ...)`
  and `getValue(Name)` (and the reverse) find each other.
- Removed the embedded apksigner help texts from the VM. Resources now
  load only from the classpath package, like every other tool: a
  packaged apksigner dex prints its own help, a bare dex without the
  help resources fails honestly instead of being masked by
  tool-specific content inside a general dex VM.
- Renamed the internal hash and slot helpers to plain names
  (`src/hash.rs`, `InternalMap`, `InternalSet`, `get_slot` and
  friends). No behavior change. The Cargo `fast-release` profile name
  is unchanged.
- ECJ 3.27.0 now compiles Java successfully, D8 8.2.47 now dexes
  successfully and the output runs, and R8 8.2.47 with optimization
  and a keep rule now produces a dex whose kept `main` runs. Fixes
  on that path include
  `ConcurrentHashMap.newKeySet`,
  `InputStream.readAllBytes` and `readNBytes`,
  `System.lineSeparator`, `String.join`, `ResourceBundle` key
  enumeration, `SourceVersion`, `Integer.min`/`max`,
  `Map.replaceAll`, `Collectors.toCollection`,
  `ConcurrentSkipListSet`, and a `ByteBuffer.asShortBuffer` byte-order
  bug that byte-swapped D8 instruction words and produced invalid dex.
- Interface default resolution now picks the concrete superclass
  method and the maximally specific superinterface default, matching
  the JVM. This fixed R8 shaking out a kept `main` method.
- `Map.putIfAbsent`, `computeIfAbsent`, `computeIfPresent`, and
  `merge` on dex-defined Map implementations now delegate to the
  receiver's own `get`/`put`/`remove` instead of a native shadow map.
  Identity-keyed custom maps, like the one inside R8, keep their
  semantics.
- `Iterable.forEach` and `Iterator.forEachRemaining` now interleave
  `next()` and `accept()` instead of collecting first, so an iterator
  that returns itself as a mutable cursor is observed at each step,
  matching the JDK. Native interface defaults such as
  `Iterable.forEach` also resolve when the call site names the dex
  receiver class instead of the interface.
- `Collections.emptySet`/`emptyMap`/`emptyList` no-op mutators now
  match the JDK: `clear`, `remove(Object)`, `removeAll`, and
  `retainAll` succeed without effect, while `add`/`put` still throw
  `UnsupportedOperationException`. Wrapping an empty collection in
  `unmodifiableSet` still throws on `clear`. `Collection.retainAll`
  is implemented.
- Wider JDK surface, all general semantics with behavior fixtures:
  collection `equals`/`hashCode` across wrappers and views,
  `Collections.newSetFromMap` honoring its backing map, navigable
  set/map operations, descending iterators, `Path.of` and
  `Files.readString`/`writeString`/`lines`, charset encode/decode,
  radix `Integer.toString`/`Long.toString`, `String.compareTo`
  UTF-16 ordering, `Character` code point helpers, `TimeUnit`
  conversions, basic `Semaphore` and `ArrayBlockingQueue`, and
  synchronous `CompletableFuture` and executor helpers. Blocking
  acquire/put/take still throw instead of blocking.

## [0.1.0-beta.1] - 2026-12-17

First beta. This is a prerelease, not a stable release: performance is
not fixed yet and known gaps below apply.

- Runs dex on Windows and Linux. No JDK, no Android runtime, no
  emulator. An .apk, or a .jar packaged with classes.dex inside,
  works on the classpath because the dex inside it runs; a normal
  Java .jar of JVM .class files does not.
- Single-threaded interpreter, no JIT. Also usable as a Rust library
  if you want to embed it and run dex from your own program.
- Prebuilt archives for linux-x64, linux-arm64, and windows-x64 are
  attached to the prerelease, each with a .sha256 checksum file.
- The large ECJ and D8 workloads used for benchmarking are
  dex-packaged developer tools. Other tools may hit unimplemented
  natives, which fail by name.
- Known gaps: regex backreferences and lookarounds are not supported,
  HashMap iteration order is insertion order, JDK breadth is thin
  outside the tested programs, cryptography coverage is narrower than
  a full JDK, and the VM is headless only. See README.md and
  COMPATIBILITY.md for the full list.
- Performance gap, stated plainly: in the latest Windows retest of
  this code, ECJ takes 6.711s, D8 takes 36.281s, and apksigner sign
  takes 0.172s, each step timed separately. The D8 step is still
  slower than the 31.422s measured on the earlier pre-safety build.
  Closing that gap is the main blocker for a stable release.
