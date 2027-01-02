# Compatibility

Coverage is partial, and this page is the honest map.
dalvikvm runs real dex-packaged developer tools end to end,
and it fails by name outside the surface it implements.
Both halves of that sentence are the product. There is no
host JVM and no Android framework underneath: the class
library it supports is native Rust code inside the VM.

This page is a rough map, not a promise that every method
in a listed package works. Work has mostly been driven by
real programs, so coverage is deep where those programs
needed it and thin elsewhere. If a program hits something
unimplemented, the VM says so by name instead of faking a
result. That error is the honest answer, and a bug report
with a small repro is welcome.

## Proven on real tools

These dex-packaged developer tools are the supported
workload. The versions below are the ones actually tested;
other versions and other tools may work, but they are not
promised and can fail by name on an unimplemented native.

| Tool | State |
| --- | --- |
| ECJ 3.27.0 | Compiles Java source to class files; 383-class app compile, frozen output byte-identical in gate runs. Needs the `ecj.jar` container form (classes.dex plus parser and message resources), or bare dex with its resources directory on the classpath. |
| D8 8.2.47 | Dexes class files; frozen output byte-identical in gate runs. Slow, no JIT. |
| R8 8.2.47 | Shrinks and optimizes with a keep rule. On dev, valid dex, not byte-identical to host JVM output, shrinking decisions differ; about 88s on the full app at `-Xmx96m`. Beta.3 release notes record byte-identical frozen artefacts for its tested R8 workload; the dev gate workload differs. |
| apksigner 0.9 | Signs and verifies APKs, v1, v2 and v3. Full app build signed and verified end to end. Bare dex without its help resources cannot print help; signing itself works. |
| manifest-merger 32.5.3 | Merges Android manifests, byte-identical to the JVM oracle on tested inputs. XML gaps below apply. |
| Kotlin 2.0.21 (tried, not a proven tool) | Hello plus data class, lambdas, when, templates and ranges, compiled with kotlinc 2.0.21 and dexed with D8 8.2.47, output byte-identical to the JVM oracle, zero unimplemented hits. Kotlin reflect not tried; coroutines surface is covered at fixture scope below. |

The frozen gate is the discipline behind this table. ECJ,
D8, signing and merger outputs matched recorded references
on tested inputs; R8 produced valid dex that differed from
host JVM output. Zero unimplemented-native hits were
recorded in those gate runs. Proven means that exact
version and workload, not every input. Tried, for Kotlin,
means the listed workload matched the JVM oracle;
Kotlin reflection was not tried; coroutines are covered at fixture scope below.

A full Android app build was proven end to end: ECJ
compiled 383 classes, D8 and R8 each produced a dex, and
both APKs signed and verified (v1, v2 and v3). That is the
strongest single claim on this page, and it is still a
claim about those tools on that workload, not about
Android apps in general. There is no Android framework to
run an app's UI code against.

Everything else is explicitly out of scope for now: no
JNI, no Android framework, no GUI, headless only. This is
not a JDK or ART replacement. New surface is added when a
supported tool needs it, not to chase general JDK breadth.

## Tested libraries

Real libraries dexed and run against a JVM oracle.
Proven means the workload listed, not the whole library:

| Library | State |
| --- | --- |
| ZXing core 3.5.3 | QR, Code128, Code39, EAN13, DataMatrix, PDF417 and Aztec encode and decode, identical to the JVM. Raw pixels only, no BufferedImage, AWT, camera or Android paths. |
| Gson 2.11 | Nested objects, SerializedName, transient, enums, nulls, generics, Unsafe allocation. Values exact, field order differs (dex sorted, JVM declaration). |
| OkHttp | HTTP, TLS and async, SAN and hostname verification, wrong-host and self-signed rejected. |
| Guava 33.4.8 | Collections, cache and concurrency workloads identical to the JVM. Known gap: atomic field updater caller-access check for a private field of another guest class, not a host escape. |
| Jsoup 1.24.1 | HTML parse, selectors and cleaning identical to the JVM. |
| Protobuf, Moshi, Kotlin coroutines | Integrated with behavior fixtures for the surface they needed: calendar and date formatting, reflection and generic method types, TreeMap and map dispatch, LockSupport permits, scheduled executors. Fixture scope only. |


> [!WARNING]
> The sandbox is beta and is NOT guaranteed secure. No security audit, escapes may exist, and it must not be the only protection for hostile code. Use an OS container, a VM, or a low-privilege user. In-process sandbox is policy, not OS isolation. Process sandbox worker is same-user: Linux Landlock, seccomp and namespaces are best-effort and may be unavailable (check the isolation line), macOS is Unix-basic only, Windows is Job Object limits only with file and network deny in-process only and per-file-size and open-file OS limits unavailable-windows.


## Formats

DEX 035, 037, 038 and 039 load; other DEX versions are
rejected. The header checksum is verified and the tables
are validated at load time, so malformed input fails by
name before execution. On dev, smali text assembles in
memory and jar/apk containers contribute dex and smali
entries and resources. In beta.1 there is no smali input,
and containers contribute their `.dex` entries. JVM
`.class` files do not load, by design, on either.

Modern dex forms run: `const-method-handle`,
`const-method-type`, `invoke-polymorphic` and
`invoke-custom`, including bootstrap methods returning a
call site with a target handle and `LambdaMetafactory`
sites with captured arguments. Unsupported shapes fail by
name. Desugared input is normal input: synthetic backport
classes from a low min-api dex execute as ordinary dex
code, with no special-casing of synthetic class names.

## What is covered, by package

- **`java.lang`**: Object, Class, String, StringBuilder,
  wrappers, Thread, Enum, Math, reflection basics.
  Parameter annotations reach reflection through
  `Method.getParameterAnnotations` and
  `Constructor.getParameterAnnotations`, from both dex and
  smali input.

- **`java.util`**: collections (lists, maps, sets, queues,
  navigable sets and maps, views and wrappers,
  `Collections.newSetFromMap`, empty and singleton
  collections), Arrays, Collections, Objects, Properties,
  Random with the exact JDK sequence, UUID, BitSet,
  Calendar and TimeZone, streams (lazy object and primitive
  pipelines with short-circuit terminals, the operated-upon
  rule, and the Collectors family), spliterators and
  Optionals, Base64 including MIME encoding, HexFormat,
  and zip entries. Parallel streams run sequentially under
  the global lock and keep encounter order where the JDK
  guarantees it. Core maps and sets are backed by native
  Rust collection state, not simulated heap objects.

- **`java.math`**: BigInteger, BigDecimal, MathContext,
  with JDK scale and rounding behaviour.

- **`java.time`**: LocalDate, LocalTime, LocalDateTime,
  ZonedDateTime, OffsetDateTime, Instant, Duration, Period,
  ZoneId and ZoneOffset (UTC, fixed offsets, and named IANA
  zones through the tz database, including DST gap and
  overlap resolution), Year, YearMonth, MonthDay,
  DayOfWeek, Month, ChronoUnit and ChronoField,
  TemporalAdjusters, ISO WeekFields, and DateTimeFormatter
  patterns plus ISO parsing with STRICT, SMART and LENIENT
  resolution. Clock, OffsetTime, zone rules transitions and
  non-English formatter locales are not implemented.

- **`java.text`**: date, number, message and choice
  formatting.

- **`java.io` and `java.nio`**: files, streams, readers and
  writers, buffers with correct byte order on views,
  charset encode and decode, `System.console()` with the
  host terminal state (null when piped), and
  `java.nio.file` basics including `Path.of` and
  `Files.readString`, `writeString` and `lines`.
  `Console.readPassword` reads a line but does not disable
  terminal echo.

- **`java.net`**: URL, HttpURLConnection including chunked
  and fixed-length streaming modes, sockets, ServerSocket
  with backlog and accept timeout, InetAddress.

- **`java.util.regex`**: Pattern and Matcher, with the
  limits below.

- **`java.security` and `javax.crypto`**: message digests
  (MD5, SHA-1, SHA-224/256/384/512), HMAC, AES in ECB/CBC
  with PKCS5 or no padding, RSA key pair generation,
  RSA/ECB/PKCS1Padding encryption and decryption, X.509 and
  PKCS#8 key encoding round-trips through KeyFactory with
  malformed material rejected, RSA PKCS#1 v1.5 signing and
  verification, PBKDF2, X.509 parsing, SecureRandom.
  MessageDigest, Mac, Signature and Cipher all stream:
  update calls process input into bounded state instead of
  buffering the whole message.

- **`java.util.concurrent`**: atomics including update,
  accumulate, compareAndExchange, LongAdder and
  LongAccumulator; CountDownLatch, CyclicBarrier, Phaser;
  ConcurrentHashMap with the Map compute family and bulk
  operations running sequentially in entry order;
  ConcurrentLinkedQueue, CopyOnWriteArrayList with snapshot
  iterators, ConcurrentSkipListSet and Map, TimeUnit,
  Semaphore, the blocking queues including SynchronousQueue
  handoff between guest threads, bounded executor pools
  (fixed, single, cached, scheduled, work-stealing and
  ForkJoinPool including the common pool), FutureTask and
  ScheduledFutureTask, rejection policies, ThreadFactory,
  ReentrantLock with Condition and ReentrantReadWriteLock.
  Pool workers are guest threads serialized by the global
  lock, so tasks leave the caller thread but never run in
  parallel with other guest code. Periodic schedule
  (`scheduleAtFixedRate`, `scheduleWithFixedDelay`) is
  unimplemented and throws visibly, the ForkJoinPool worker
  factory is unimplemented, and CompletableFuture stages
  stay inline on the caller thread.

- **XML**: `javax.xml.parsers` (DocumentBuilderFactory,
  DocumentBuilder, SAXParserFactory, SAXParser),
  `org.w3c.dom` with live NodeList and NamedNodeMap and
  real mutation, clone and import, `org.xml.sax` handlers
  including lexical and declaration handlers, and
  `javax.xml.transform` identity serialization. Parsing is
  namespace-aware when configured and tracks line and
  column. External entities and external DTD subsets are
  never fetched; an EntityResolver may supply the content,
  otherwise external entities are skipped. Entity expansion
  and element nesting are bounded.

- **`javax.lang.model`**: SourceVersion constants and
  valueOf. **`android.util.Log`**: the logging calls, routed
  to plain output.

The exhaustive per-class inventory lives in the repository
[COMPATIBILITY.md](https://github.com/farhaanaliii/dalvikvm/blob/main/COMPATIBILITY.md),
the same source GitHub readers see. This page is the
summary a new user needs before relying on the VM.

## Failure semantics

Missing surface fails exactly, never as silent success:

- An unimplemented native method, constructor or interface
  default with no body throws `java.lang.UnsatisfiedLinkError`
  naming the class, method and full signature. It never
  returns null, 0 or void success.
- A missing static field throws `java.lang.NoSuchFieldError`
  naming the class and field.
- A failing class initializer surfaces as
  `ExceptionInInitializerError`, and the class stays
  erroneous.
- `--report-unimplemented` records and summarizes every
  hit, deduplicated, so a hot missing method does not flood
  output.
- The allowlist of intentional silent exceptions is empty.
  Any future entry would be one exact method identity with a
  stated reason, listed here, and still counted in the
  report.

## Known gaps

- Beta software. Expect missing surface, named when you
  hit it. Pin the version or revision you tested.

- No JIT. The interpreter is the execution engine, and
  guest threads are serialized by a global lock (one guest
  thread executing bytecode at a time). Correctness first,
  speed second: whole-program tools stay far behind a host
  JVM or ART.

- Partial class library. Unsupported methods fail by name
  with the full signature. `Class.getMethod` coverage is
  bounded by the native overload table: a real native
  method absent from the table reports
  `NoSuchMethodException` instead of an invented `Method`.

- Regex backreferences and lookarounds are unsupported.
  The engine is a finite automaton, so patterns using them
  fail visibly instead of matching wrong.

- Crypto surface is narrow and fails visibly outside it:
  Cipher is AES ECB/CBC and RSA/ECB/PKCS1Padding only (no
  DES, ChaCha20, GCM, CTR or RSA OAEP/NoPadding),
  KeyPairGenerator is RSA only, Mac is HMAC only, Signature
  is RSA PKCS#1 v1.5 only (no ECDSA or PSS). ECB leaks
  plaintext patterns and CBC here is not authenticated
  encryption; do not design new security protocols around
  the available surface. KeyGenerator still generates real
  OS-random keys for DES, DESede, ARCFOUR, ChaCha20 and
  Blowfish with correct lengths, because the encoded key
  material is usable outside the VM, but Cipher cannot
  encrypt with those keys here.

- XML gaps: no XPath (`XPathFactory.newInstance` throws
  `UnsatisfiedLinkError` naming the method), no XSLT
  stylesheet compilation (identity transform only), no DTD
  or XML Schema validation (the validating flag is stored
  but no validation runs), and no XInclude processing.
  External entity fetching is off. Attribute order is
  document order, which can differ from a JDK print.

- `HashMap` iterates in insertion order. The Java spec
  does not define an order, but it can differ from what a
  JDK prints. `List.subList` is a backed view with
  write-through; iterator mutation on a view,
  concurrent-modification detection and the
  `RandomAccessSubList` class name are unproven.

- Some exception message texts differ from a JDK while the
  type and throw site match: the `NullPointerException`
  message is Android style, the `ClassCastException`
  message lacks JDK module text, and the
  `PatternSyntaxException` message comes from the Rust
  regex crate.

- Parallel streams run sequentially. CompletableFuture
  completes inline. Executor tasks never run in parallel
  with other guest code.

- Not an Android emulator. No GUI, no Android framework
  beyond small pieces like `android.util.Log`, no JNI, and
  no guest native libraries.

## How it is tested

Behavior fixtures are small Java programs run both on
dalvikvm and on a real JDK, with output diffed byte for
byte. There are 126 of them, 759 tests in total on dev across behavior, unit, integration and
hostile-input security suites; beta.1 shipped with 684 and beta.3 with 508.
Fixture coverage includes arbitrary-precision mathematics,
crypto, concurrency, reflection, streams, NIO, regex and
text formatting with daylight saving calculations.

That testing catches a lot, but it is not proof of full JDK
parity. Plenty of methods have never been exercised by a
real program yet, and the proven-tools table is proof for
the covered workloads, not a promise that every tool or
every input works.

## How to read a failure

An `UnsatisfiedLinkError` naming a class, method and
signature means that exact native is not implemented yet.
It does not mean your program is wrong. A small repro dex
plus that error name, and the `-version` banner of the
binary you ran, is the most useful bug report this project
can receive, because coverage grows exactly where real
programs hit the edge. Run with `--report-unimplemented`
first if the program can continue past the first miss; the
counted summary is the full list of what your workload
needs.

## How this page stays honest

Proven means a real tool ran end to end and its output
matched the recorded reference. Tried means a workload ran
and matched an oracle. Everything else is a gap until a
workload proves it, and gaps fail by name at the call site
instead of returning a plausible wrong answer.
