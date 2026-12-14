# Compatibility

dalvikvm runs dex bytecode and implements the Java class library it
supports as native Rust code. There is no host JVM and no Android
framework underneath.

This page is a rough map, not a promise that every method in a listed
package works. Unimplemented native methods are tracked by name; run
with `--report-unimplemented` (or `DALVIKVM_REPORT_UNIMPLEMENTED=1`)
to see each one as it is first hit, plus a counted summary on exit.
By default an unimplemented call returns a neutral value (void, or 0)
so real programs that touch a minor missing method can finish, which
means a missing method can also produce a silently wrong result. The
report is how you tell the difference, and a bug report with a small
repro is welcome.

## What is covered

Work so far has mostly been driven by real programs, so coverage is
deep where those programs needed it and thin elsewhere:

- `java.lang`: Object, Class, String, StringBuilder, wrappers,
  Thread, Enum, Math and StrictMath, `java.lang.ref` references,
  reflection basics.
- `java.util`: collections (lists, maps, sets, queues, views and
  wrappers), Arrays, Collections, Objects, Properties, Random, UUID,
  BitSet, Calendar and TimeZone, Base64, streams and Optionals,
  `java.util.function` interfaces, `java.util.zip` and
  `java.util.jar` reading, `java.util.logging` basics.
- `java.math`: BigInteger, BigDecimal, MathContext.
- `java.text`: date, number, message, and choice formatting.
- `java.io` and `java.nio`: files, streams, readers and writers,
  buffers, and `java.nio.file` basics.
- `java.net`: URL, HttpURLConnection (including the `sun.net.www`
  implementation class), sockets, InetAddress.
- `java.util.regex`: Pattern and Matcher, with the limits below.
- `java.security` and `javax.crypto`: message digests, HMAC, AES,
  RSA verification, X.509 parsing, SecureRandom.
- `java.util.concurrent`: atomics, CountDownLatch,
  ConcurrentLinkedQueue, executors, Phaser basics, ReentrantLock and
  ReentrantReadWriteLock with Condition.
- `android.util.Log`: the logging calls, routed to plain output.

## How it is tested

Behavior fixtures in `tests/fixtures/` are small Java programs run
both on dalvikvm and on a real JDK, with output diffed byte for byte.
There are 48 of them, plus unit, direct-call, CLI, and security
regression tests, more than 300 tests in total. See
`tests/README.md` for how the tiers work.

That testing catches a lot, but it is not proof of full JDK parity.
Plenty of methods have never been exercised by a real program yet.

## Known limitations

- Regex backreferences and lookarounds do not work. The engine is a
  finite automaton, so patterns using them fail visibly instead of
  matching wrong.
- `MathContext.hashCode()` is not implemented.
- `HashMap` iterates in insertion order. The Java spec does not
  define an order, but it can differ from what a JDK prints.
- No JIT, and bytecode runs one thread at a time. Correctness first,
  speed second.
- Executors run submitted tasks synchronously on the submitting
  thread. Shutdown state and rejection are real, but there is no
  worker pool, and `awaitTermination` on an executor that was never
  shut down returns false instead of blocking for the timeout.
- `Phaser` phase methods return 0 without tracking phases, and
  `java.util.logging.Logger` level checks report not-loggable. Both
  keep programs running; neither matches JDK semantics yet.
- This is a headless bytecode runner, not an Android emulator. No
  GUI, no Android framework beyond small pieces like `android.util.Log`.
