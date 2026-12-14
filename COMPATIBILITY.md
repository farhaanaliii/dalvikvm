# Compatibility

dalvikvm runs dex bytecode and implements the Java class library it
supports as native Rust code. There is no host JVM and no Android
framework underneath.

This page is a rough map, not a promise that every method in a listed
package works. If a program hits something unimplemented, the VM says
so by name instead of faking a result. That error is the honest
answer, and a bug report with a small repro is welcome.

## What is covered

Work so far has mostly been driven by real programs, so coverage is
deep where those programs needed it and thin elsewhere:

- `java.lang`: Object, Class, String, StringBuilder, wrappers,
  Thread, Enum, Math, reflection basics.
- `java.util`: collections (lists, maps, sets, queues, views and
  wrappers), Arrays, Collections, Objects, Properties, Random, UUID,
  BitSet, Calendar and TimeZone, streams and Optionals, Base64
  (including MIME encoding), and zip entries.
- `java.math`: BigInteger, BigDecimal, MathContext.
- `java.text`: date, number, message, and choice formatting.
- `java.io` and `java.nio`: files, streams, readers and writers,
  buffers, and `java.nio.file` basics.
- `java.net`: URL, HttpURLConnection (including chunked and
  fixed-length streaming modes), sockets, ServerSocket with backlog
  and accept timeout, InetAddress.
- `java.util.regex`: Pattern and Matcher, with the limits below.
- `java.security` and `javax.crypto`: message digests, HMAC, AES,
  RSA signing and verification, X.509 parsing, SecureRandom.
  `java.util.Base64` is covered under `java.util` above.
- `java.util.concurrent`: atomics, CountDownLatch,
  ConcurrentLinkedQueue, ReentrantLock with Condition.
- `android.util.Log`: the logging calls, routed to plain output.

## How it is tested

Behavior fixtures in `tests/fixtures/` are small Java programs run
both on dalvikvm and on a real JDK, with output diffed byte for byte.
There are 48 of them, 361 tests in total across all suites. See
`tests/README.md` for how the tiers work.

That testing catches a lot, but it is not proof of full JDK parity.
Plenty of methods have never been exercised by a real program yet.

## Known limitations

- Regex backreferences and lookarounds do not work. The engine is a
  finite automaton, so patterns using them fail visibly instead of
  matching wrong.
- `HashMap` iterates in insertion order. The Java spec does not
  define an order, but it can differ from what a JDK prints.
- No JIT, and bytecode runs one thread at a time. Correctness first,
  speed second.
- This is a headless bytecode runner, not an Android emulator. No
  GUI, no Android framework beyond small pieces like `android.util.Log`.
