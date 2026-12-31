# Compatibility

dalvikvm runs dex bytecode and implements the Java class library it
supports as native Rust code. There is no host JVM and no Android
framework underneath.

This page is a rough map, not a promise that every method in a listed
package works. If a program hits something unimplemented, the VM says
so by name instead of faking a result. That error is the honest
answer, and a bug report with a small repro is welcome.

Failure semantics for missing surface are exact, never silent success:

- An unimplemented native method, constructor, or interface default
  with no body throws `java.lang.UnsatisfiedLinkError` naming the
  class, method, and full signature. It never returns null, 0, or
  void success.
- A missing static field throws `java.lang.NoSuchFieldError` naming
  the class and field.
- A failing class initializer surfaces as
  `ExceptionInInitializerError`, and the class stays erroneous.
- `--report-unimplemented` still records and summarizes every hit.
- The allowlist of intentional silent exceptions is empty. Any future
  entry is one exact method identity with a stated reason, listed
  here, and still counted in the report.

## Input formats

Dex and smali run: single files, archives containing `.dex`
or `.smali` entries, and directories of `.dex` and `.smali`
files, mixed freely on one classpath. Directory and archive
entries load in sorted order, duplicate classes keep the first
definition, and loading caps (100,000 archive entries, 1,024
loaded units, 256 MiB each, 512 MiB total) are policy limits,
not format limits; README Command-Line Interface is the central
statement. Embedded smali via `dalvikvm::smali!` uses that same
frontend; README Use as a Library is the central statement.
Smali is a minimal frontend slice: unsupported
directives and mnemonics fail by name, several classes
per file is a local extension. Try/catch ranges, class,
field, method, and parameter annotations, parameter
names, referenced payloads, and debug info lower into
the IR; dex parameter annotations read into the same
aligned IR home; parameter annotations reach reflection
through `Method.getParameterAnnotations` and
`Constructor.getParameterAnnotations`, and constructor
annotations through the `Constructor` annotation methods.
Static field initial values, including method handle and
method type values, and method handle and method type
annotation values have typed IR homes from both frontends.
`const-method-handle`, `const-method-type`,
`invoke-polymorphic`, and `invoke-custom` run: bootstrap
methods returning a call site with a target handle, and
`LambdaMetafactory` sites with captured arguments, execute;
unsupported shapes fail by name. A `.smali`
class argument and `.class` or `.java` classpath entries
fail by name with usage.

## Supported tools

These dex-packaged developer tools are the supported workload. The
versions below are the ones actually tested; other versions and other
tools may work, but they are not promised and can fail by name on an
unimplemented native.

| Tool | Version tested | Proven | Limits |
| :--- | :--- | :--- | :--- |
| ECJ | 3.27.0 | Compiles Java to class files; 383-class app compile, output identical in gate runs | Needs the `ecj.jar` container form (classes.dex plus parser and message resources), or bare dex with its resources directory on the classpath |
| D8 | 8.2.47 | Dexes classes; gate dex output byte-identical across runs | Slow, no JIT; see README benchmarks |
| R8 | 8.2.47 | Shrinks and optimizes with a keep rule; full-app dex valid, signs and verifies | Output is not byte-identical to host JVM output, shrinking decisions differ; about 88s on the full app at `-Xmx96m` |
| apksigner | 0.9 dex form | Signs and verifies APKs, v1, v2, and v3 | Bare dex without its help resources cannot print help; signing itself works |
| manifest-merger | 32.5.3 | Merges manifests, output byte-identical to the JVM oracle on tested inputs | XML gaps below apply: no XPath, XSLT, validation, or XInclude |

Class definitions in dex files with 512 or more classes parse on
worker threads: `--threads <n>` / `--threads=<n>` (1 to 64, honored
exactly, 1 is fully sequential) wins over `DALVIKVM_THREADS=<n>`,
which wins over the automatic count of OS cores capped at 4.
Smaller dex always parses sequentially. More threads use more CPU
and can cut load wall time on large dex; memory stays roughly
flat. A refused worker spawn under resource pressure falls back to
sequential parsing for that share. Class order, output, and the
first parse error are identical at every thread count. Guest
execution itself stays serialized by the interpreter lock; this
only parallelizes dex loading.

Everything else is explicitly out of scope for now: no JNI, no Android
framework, no GUI, headless only. This is not a JDK or ART replacement.
New surface is added when a supported tool needs it, not to chase
general JDK breadth.

## What is covered

Work so far has mostly been driven by real programs, so coverage is
deep where those programs needed it and thin elsewhere:

- `java.lang`: Object, Class, String, StringBuilder, wrappers,
  Thread, ThreadLocal and InheritableThreadLocal (initialValue,
  withInitial, childValue inheritance), Enum, Math, reflection
  including generic type graphs: field and class signatures parse
  into ParameterizedType, TypeVariable, WildcardType, and
  GenericArrayType with structural equals and hashCode,
  getGenericSuperclass, getGenericInterfaces, and getTypeParameters
  answer for dex and native classes, Class shape predicates
  (isInterface, isEnum, isAnnotation, isRecord, isSynthetic,
  isAnonymousClass, isMemberClass), getRecordComponents, and
  getEnumConstants in declaration order are real, generic method
  return and parameter types and type parameters parse from dex
  signatures, and Method.invoke wraps target exceptions in
  InvocationTargetException. `sun.misc.Unsafe.allocateInstance`
  allocates without a constructor; offset-based Unsafe access
  (objectFieldOffset and staticFieldOffset tokens, get/put and
  volatile/ordered variants, compareAndSwap and compareAndExchange,
  getAndAdd and getAndSet, array base and scale, fences) reads and
  writes the same field and array storage as reflection. Raw
  memory access by address is not implemented and fails by name.
  `Iterable.iterator` resolves through the interface, and
  `Runnable.run` on a dex subclass of a native Runnable runs the
  receiver's own virtual run.
- `java.util`: collections (lists, maps, sets, queues, navigable
  sets and maps, views and wrappers, `Collections.newSetFromMap`,
  empty and singleton collections), Arrays, Collections, Objects,
  Properties, Random, UUID, BitSet, Calendar and TimeZone, streams
  (lazy object and primitive pipelines with short-circuit terminals,
  the operated-upon rule, and the Collectors family), spliterators
  and Optionals, Base64 (including MIME encoding), HexFormat
  (lower/upper case formatHex and parseHex), and zip entries.
  Parallel streams run sequentially under the GIL and keep encounter
  order where the JDK guarantees it.
  `Iterable.forEach` interleaves iterator and consumer calls like
  the JDK, including self-returning cursor iterators.
- `java.math`: BigInteger, BigDecimal, MathContext.
- `java.time`: LocalDate, LocalTime, LocalDateTime, ZonedDateTime,
  OffsetDateTime, Instant, Duration, Period, ZoneId and ZoneOffset
  (UTC, fixed offsets, and named IANA zones through the tz database,
  including DST gap and overlap resolution), Year, YearMonth,
  MonthDay, DayOfWeek, Month, ChronoUnit and ChronoField,
  TemporalAdjusters, ISO WeekFields, and DateTimeFormatter patterns
  plus ISO parsing with STRICT, SMART, and LENIENT resolution.
  `java.sql.Date` valueOf and toLocalDate are covered. Clock,
  OffsetTime, zone rules transitions, and non-English formatter
  locales are not implemented.
- `java.text`: date, number, message, and choice formatting.
  DateFormat calendar and timezone setters are real and stay in
  step with each other. GregorianCalendar stores its Gregorian
  change date, but field conversion stays proleptic Gregorian, so
  dates before the cutover can differ from a JDK.
- `java.io` and `java.nio`: files, streams, readers and writers,
  buffers with correct byte order on views, charset encode/decode
  (all six `StandardCharsets`, `Charset.forName`/`isSupported`,
  `String.getBytes` and `String(byte[], ...)` charset forms),
  `System.console()` with the host terminal state (null when piped,
  UTF-8 charset, reflective `Console.encoding()`), and
  `java.nio.file` basics including `Path.of` and
  `Files.readString`/`writeString`/`lines`. `Console.readPassword`
  reads a line but does not disable terminal echo.
- `java.net`: URL, HttpURLConnection (including chunked and
  fixed-length streaming modes), sockets, ServerSocket with backlog
  and accept timeout, InetAddress, IDN punycode conversion,
  ProxySelector with the direct proxy. `javax.net` and
  `javax.net.ssl`: SocketFactory, SSLSocketFactory, SSLContext,
  TrustManagerFactory with a default X509TrustManager verifying
  chains against bundled Mozilla roots, guest trust managers called
  back before application data, SSLSocket client TLS 1.2/1.3 with
  session peer certificates, protocol, and cipher suite; a failed
  handshake closes the socket and its streams. X.509 subject/issuer
  alternative names parse for hostname verification, and
  SSLParameters HTTPS endpoint identification is enforced against
  SANs. Client
  certificates, custom trust stores, and TLS server sockets fail by
  name. HttpsURLConnection is not implemented.
- `java.util.regex`: Pattern and Matcher, with the limits below.
- `java.security` and `javax.crypto`: message digests (MD5, SHA-1,
  SHA-224/256/384/512), HMAC, AES in ECB/CBC with PKCS5 or no padding,
  RSA key pair generation, RSA/ECB/PKCS1Padding encryption and
  decryption, X.509 and PKCS#8 key encoding round-trips through
  KeyFactory with malformed material rejected, RSA PKCS#1 v1.5
  signing and verification, PBKDF2, X.509 parsing,
  SecureRandom, Base64. MessageDigest, Mac, Signature and Cipher all
  stream: update calls process input into bounded state instead of
  buffering the whole message. `java.util.Base64` is covered under
  `java.util` above.
- `java.util.concurrent`: atomics (including update, accumulate,
  compareAndExchange, LongAdder, LongAccumulator, the atomic arrays,
  and the atomic field updaters),
  CountDownLatch, CyclicBarrier, Phaser (parties, arrival, phase
  advance, deregistration, termination, tiered parents),
  ConcurrentHashMap (null keys and values rejected, replace and
  remove(K,V), mappingCount, and the search, reduce, and forEach
  bulk operations run sequentially in entry order; including
  newKeySet views and the Map compute family; recursive update
  from a remapping callback is rejected, and compute atomicity
  holds under the interpreter lock except when the callback
  blocks or is preempted, where a concurrent update can be
  overwritten by the outer write), ConcurrentLinkedQueue,
  CopyOnWriteArrayList and CopyOnWriteArraySet with snapshot iterators,
  ConcurrentSkipListSet and ConcurrentSkipListMap, TimeUnit
  conversions, Semaphore, ArrayBlockingQueue,
  LinkedBlockingQueue, PriorityBlockingQueue, DelayQueue, and
  SynchronousQueue handoff between guest threads (blocking
  acquire, put, take, and timed offer and poll wait with the
  interpreter lock released; a SynchronousQueue offer to a pool
  queue still cannot hand off to a pool worker), bounded executor
  pools (fixed,
  single, cached capped at 128 workers, scheduled, work-stealing
  and ForkJoinPool including the common pool) whose workers are
  guest threads serialized by the interpreter lock, so tasks leave
  the caller thread but never run in parallel with other guest
  code; FutureTask and ScheduledFutureTask result, exception cause,
  cancel, getDelay, shutdown, shutdownNow, awaitTermination,
  rejection policies, delayed schedule, the queue object a pool is
  built with (getQueue identity, prefilled tasks, direct queue
  mutation), and ThreadFactory for ThreadPoolExecutor,
  ScheduledThreadPoolExecutor, and the Executors variants are real,
  including the scheduled pool policy flags
  (removeOnCancel, executeExistingDelayedTasksAfterShutdown, and
  continueExistingPeriodicTasksAfterShutdown). LockSupport park,
  parkNanos, parkUntil, and unpark carry the real one-permit
  semantics: unpark before park leaves the permit, and a parked
  thread wakes on unpark, interrupt, or timeout. The ForkJoinPool
  worker factory is unimplemented, periodic
  schedule (scheduleAtFixedRate, scheduleWithFixedDelay) is
  unimplemented and throws visibly, CompletableFuture stages stay
  inline on the caller thread, and parallel stream operations stay
  sequential; a non-daemon pool that is never shut down keeps the
  CLI alive, as in Java. ReentrantLock with Condition and
  ReentrantReadWriteLock read and write views with hold counts.
- `javax.lang.model`: SourceVersion constants and valueOf.
- XML: `javax.xml.parsers` (DocumentBuilderFactory, DocumentBuilder,
  SAXParserFactory, SAXParser), `org.w3c.dom` (Document, Element,
  Attr, Text, Comment, CDATASection, DocumentType, live NodeList and
  NamedNodeMap, real mutation, clone and import), `org.xml.sax`
  (ContentHandler, Attributes, InputSource, Locator, lexical and
  declaration handlers, DefaultHandler and DefaultHandler2), and
  `javax.xml.transform` identity serialization (TransformerFactory,
  Transformer, DOMSource, StreamSource, SAXSource, StreamResult,
  DOMResult, SAXResult, OutputKeys). Parsing is namespace-aware when
  configured, tracks line and column, and honors the factory flags
  for comments, element-content whitespace, entity expansion and
  coalescing. External entities and external DTD subsets are never
  fetched; an EntityResolver may supply the content, otherwise
  external entities are skipped. Entity expansion and element
  nesting are bounded.
- `android.util.Log`: the logging calls, routed to plain output.

## How it is tested

Behavior fixtures in `tests/fixtures/` are small Java programs run
both on dalvikvm and on a real JDK, with output diffed byte for byte.
There are 127 of them, 737 tests in total across all suites. See
`tests/README.md` for how the tiers work.

That testing catches a lot, but it is not proof of full JDK parity.
Plenty of methods have never been exercised by a real program yet.

## Known limitations

- Regex backreferences and lookarounds do not work. The engine is a
  finite automaton, so patterns using them fail visibly instead of
  matching wrong. Atomic groups compile as non-capturing groups;
  a pattern whose match depends on refusing to backtrack into the
  group can differ from a JDK.
- Crypto algorithm coverage is narrow and fails visibly outside it:
  Cipher is AES ECB/CBC and RSA/ECB/PKCS1Padding only (no DES,
  ChaCha20, GCM, CTR or RSA OAEP/NoPadding), KeyPairGenerator is RSA
  only, Mac is
  HMAC only, Signature is RSA PKCS#1 v1.5 only (no ECDSA or PSS).
  KeyGenerator still generates real OS-random keys for DES, DESede,
  ARCFOUR, ChaCha20 and Blowfish with correct lengths and DES parity,
  because the encoded key material is usable outside the VM, but
  Cipher cannot encrypt with those keys here.
- `HashMap` iterates in insertion order. The Java spec does not
  define an order, but it can differ from what a JDK prints.
- `Class.getDeclaredFields` order is dex field order, which is
  sorted, not source declaration order. Dex does not record
  declaration order, so reflective serializers emit fields in dex
  order; JSON object key order can differ from a JDK run while the
  values are identical.
- `List.subList` is a backed view: mutations through the view write
  through to the owner list. Iterator and listIterator mutation on a
  view, concurrent-modification detection, and the
  `RandomAccessSubList` class name are unproven.
- `Class.getMethod` coverage is bounded by the native overload
  table. A real native method absent from the table reports
  `NoSuchMethodException` instead of an invented `Method`; table
  coverage is the bound.
- Some exception message texts differ from a JDK while the type and
  throw site match: the `NullPointerException` message is Android
  style (the JDK 17 helpful message needs local variable info dex
  does not carry), the `ClassCastException` message lacks JDK module
  text, and the `PatternSyntaxException` message comes from the Rust
  regex crate.
- XML limits: no XPath (`javax.xml.xpath` is not implemented;
  `XPathFactory.newInstance` throws `UnsatisfiedLinkError` naming
  the method), no XSLT stylesheet compilation (identity transform
  only), no DTD validation or XML Schema validation (the validating
  flag is stored but no validation runs), and no XInclude
  processing. Attribute order is document order, which can differ
  from a JDK print.
- No JIT, and bytecode runs one thread at a time. Correctness first,
  speed second.
- This is a headless bytecode runner, not an Android emulator. No
  GUI, no Android framework beyond small pieces like `android.util.Log`.
