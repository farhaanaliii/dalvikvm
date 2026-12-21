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
- `java.util`: collections (lists, maps, sets, queues, navigable
  sets and maps, views and wrappers, `Collections.newSetFromMap`,
  empty and singleton collections), Arrays, Collections, Objects,
  Properties, Random, UUID, BitSet, Calendar and TimeZone, streams,
  spliterators and Optionals, Base64 (including MIME encoding), and zip entries.
  `Iterable.forEach` interleaves iterator and consumer calls like
  the JDK, including self-returning cursor iterators.
- `java.math`: BigInteger, BigDecimal, MathContext.
- `java.text`: date, number, message, and choice formatting.
- `java.io` and `java.nio`: files, streams, readers and writers,
  buffers with correct byte order on views, charset encode/decode,
  and `java.nio.file` basics including `Path.of` and
  `Files.readString`/`writeString`/`lines`.
- `java.net`: URL, HttpURLConnection (including chunked and
  fixed-length streaming modes), sockets, ServerSocket with backlog
  and accept timeout, InetAddress.
- `java.util.regex`: Pattern and Matcher, with the limits below.
- `java.security` and `javax.crypto`: message digests (MD5, SHA-1,
  SHA-224/256/384/512), HMAC, AES in ECB/CBC with PKCS5 or no padding,
  RSA PKCS#1 v1.5 signing and verification, PBKDF2, X.509 parsing,
  SecureRandom, Base64. MessageDigest, Mac, Signature and Cipher all
  stream: update calls process input into bounded state instead of
  buffering the whole message. `java.util.Base64` is covered under
  `java.util` above.
- `java.util.concurrent`: atomics, CountDownLatch,
  ConcurrentHashMap (including newKeySet views), ConcurrentLinkedQueue,
  ConcurrentSkipListSet and ConcurrentSkipListMap, TimeUnit
  conversions, basic Semaphore and ArrayBlockingQueue (blocking
  acquire/put/take throw instead of blocking), synchronous
  CompletableFuture and executor helpers, ReentrantLock with
  Condition.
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
There are 75 of them, 438 tests in total across all suites. See
`tests/README.md` for how the tiers work.

That testing catches a lot, but it is not proof of full JDK parity.
Plenty of methods have never been exercised by a real program yet.

## Known limitations

- Regex backreferences and lookarounds do not work. The engine is a
  finite automaton, so patterns using them fail visibly instead of
  matching wrong.
- Crypto algorithm coverage is narrow and fails visibly outside it:
  Cipher is AES ECB/CBC only (no DES, ChaCha20, GCM or CTR), Mac is
  HMAC only, Signature is RSA PKCS#1 v1.5 only (no ECDSA or PSS).
  KeyGenerator still generates real OS-random keys for DES, DESede,
  ARCFOUR, ChaCha20 and Blowfish with correct lengths and DES parity,
  because the encoded key material is usable outside the VM, but
  Cipher cannot encrypt with those keys here.
- `HashMap` iterates in insertion order. The Java spec does not
  define an order, but it can differ from what a JDK prints.
- XML limits: no XPath (`javax.xml.xpath` is not implemented), no
  XSLT stylesheet compilation (identity transform only), no DTD
  validation or XML Schema validation (the validating flag is stored
  but no validation runs), and no XInclude processing. Attribute
  order is document order, which can differ from a JDK print.
- No JIT, and bytecode runs one thread at a time. Correctness first,
  speed second.
- This is a headless bytecode runner, not an Android emulator. No
  GUI, no Android framework beyond small pieces like `android.util.Log`.
