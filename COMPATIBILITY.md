# Runtime Compatibility & API Coverage

This document outlines the standard library APIs, framework classes, and native subsystems implemented in `dalvikvm`. The runtime kernel is implemented entirely in Rust without bindings to a host JRE or Android framework.

## Core Language (`java.lang.*`)

- Object & Classes:
  - `java.lang.Object`: Canonical reference identity, `equals`, `hashCode`, monitor synchronization (`wait`, `notify`, `notifyAll`), `getClass`, and zero-overhead `clone`.
  - `java.lang.Class`: Canonical heap instance cache ensuring reference equality (`==`), `getName`, `getSimpleName`, `getSuperclass`, `getInterfaces`, `isArray`, `isPrimitive`, `isAssignableFrom`, `isInstance`, `getModifiers`, `forName` validation, and resource loading via `getResourceAsStream`.
- Primitive Wrappers & Caching:
  - `Byte`, `Short`, `Character`, `Integer`, `Long`, `Float`, `Double`, `Boolean`.
  - Java-mandated caching ranges (-128 to 127 for integers, full boolean and ASCII char caching).
  - Parsing overloads (`parseInt`, `parseLong`, `parseDouble`, `parseFloat`, `parseByte`, `parseShort`, `parseBoolean`).
  - Bit manipulation (`numberOfLeadingZeros`, `numberOfTrailingZeros`, `bitCount`, `reverse`, `reverseBytes`).
  - JDK-matching `FloatingDecimal` string formatting, subnormal floating-point handling, `ulp`, and `nextUp`.
- String & Sequences:
  - `java.lang.String`: Full MUTF-8 support, index bounds validation, character extraction (`charAt`, `getChars`), substringing, case conversion, trimming, splitting, pattern replacement, formatted strings (`String.format`), and region matching (`regionMatches`).
  - `java.lang.StringBuilder` and `java.lang.StringBuffer`: High-capacity dynamic buffers, `append` overloads with FastNative routing, `insert` at arbitrary indices with bounds enforcement, `delete`, `reverse`, `setLength`, and `setCharAt`.
- System & Environment:
  - `java.lang.System`: Native `arraycopy` for primitive and reference arrays, `currentTimeMillis`, `nanoTime`, `identityHashCode`, `getProperty`, `setProperty`, `lineSeparator`, `mapLibraryName`, `loadLibrary` contract handling (`UnsatisfiedLinkError` on missing libraries), and `getSecurityManager` stubs.
  - `java.lang.Thread`: Lifecycle state tracking (`start`, `sleep`, `join`, `interrupt`, `isAlive`), current thread discovery, and naming.
  - `java.lang.ThreadLocal`: Per-thread storage isolation.
  - `java.lang.Enum`: Generic constant parsing (`Enum.valueOf`), ordinal values, and user-defined enum superclass method inheritance.
  - `java.lang.Math`: Transcendentals, trigonometry, hyperbolic functions, rounding modes, sign operations, square root, cube root, and JDK-exact pseudorandom generation.

## Arbitrary-Precision Math (`java.math.*`)

- BigInteger:
  - Full large-integer arithmetic: addition, subtraction, multiplication, division, remainder, and simultaneous `divideAndRemainder`.
  - Modular arithmetic: `mod`, `modPow`, and `modInverse` with coprime validation.
  - Bitwise operations: `and`, `or`, `xor`, `not`, `andNot`, `testBit`, `setBit`, `clearBit`, `flipBit`, `getLowestSetBit`, `bitLength`, and `bitCount`.
  - Bit shifting: positive and negative displacement shifts (`shiftLeft`, `shiftRight`).
  - Number conversions: `intValue`, `longValue`, `floatValue`, `doubleValue`, `intValueExact`, `longValueExact`, and two's-complement byte arrays (`toByteArray`).
  - String parsing and formatting across all radices (2 through 36).
- BigDecimal & MathContext:
  - Exact arbitrary-precision arithmetic with automatic scale tracking.
  - Division with explicit rounding modes and precision limits.
  - Scale manipulation: `setScale`, `scaleByPowerOfTen`, `movePointLeft`, `movePointRight`, and `stripTrailingZeros`.
  - Rounding modes: `UP`, `DOWN`, `CEILING`, `FLOOR`, `HALF_UP`, `HALF_DOWN`, `HALF_EVEN`, and `UNNECESSARY`.
  - String representations: standard `toString`, unscaled `toPlainString`, and scientific `toEngineeringString`.
  - `MathContext`: Predefined contexts (`DECIMAL32`, `DECIMAL64`, `DECIMAL128`, `UNLIMITED`) and custom precision specifications.

## Text Formatting & Localization (`java.text.*`)

- Date & Time Formatting:
  - `SimpleDateFormat` and `DateFormat`: Pattern compilation (`yyyy`, `MM`, `dd`, `HH`, `mm`, `ss`, `EEE`, `zzz`), timezone localization, parsing (`parse`), and round-trip formatting (`format`).
  - `DateFormatSymbols`: Localized weekday names, short weekdays, month names, short months, era strings, and zone strings.
- Numeric Formatting:
  - `DecimalFormat` and `NumberFormat`: Numeric pattern compilation with prefix/suffix literals, digit padding, zero placement, grouping separators, percent scaling, and exponential notation.
  - `DecimalFormatSymbols`: Localized decimal separators, grouping separators, currency symbols, and infinity/NaN representations.
- Message & Choice Formatting:
  - `MessageFormat`: Pattern substitution with variable arguments, format elements, and quote escaping.
  - `ChoiceFormat`: Range-based formatting over double intervals.
- Calendar & Time Zones:
  - `java.util.Calendar` and `java.util.GregorianCalendar`: Field mutations (`add`, `roll`, `set`, `get`), leap year calculations, day-of-week, day-of-year, and epoch conversions.
  - `java.util.TimeZone`: Complete IANA time zone database support via `chrono-tz`, historical and seasonal daylight saving time (DST) calculations, raw offset queries, and custom GMT offset IDs.

## Collections & Utilities (`java.util.*`)

- High-Performance Native State:
  - Maps: `HashMap`, `LinkedHashMap`, `TreeMap`, `EnumMap`, and `IdentityHashMap`.
  - Sets: `HashSet`, `LinkedHashSet`, `TreeSet`, and `EnumSet`.
  - Bucket-indexed native state with automatic write-drift repair and Java-consistent key hashing (`object_hash`).
- Linear Structures:
  - `ArrayList`, `LinkedList`, `ArrayDeque`, `Vector`, `Stack`, and `PriorityQueue`.
- Views & Wrappers:
  - Live synchronized wrappers (`Collections.synchronizedList`, `synchronizedMap`, `synchronizedSet`).
  - Live unmodifiable wrappers (`Collections.unmodifiableList`, `Collections.unmodifiableMap`, `Collections.unmodifiableSet`) rejecting mutations with `UnsupportedOperationException`.
  - Sublists (`subList`), key sets (`keySet`), values collections (`values`), and entry sets (`entrySet`) with write-through mutation and iterator removal.
- Algorithms & Utilities:
  - `Collections`: Binary search, sorting, reverse, shuffle, min, max, frequency, copy, and disjoint checks.
  - `Arrays`: Sorting (dual-pivot primitive and TimSort object algorithms), binary search, filling, equality, deep equality, hash codes, and conversion to fixed-size lists (`Arrays.asList`).
  - `Objects`: Null-safe equality, hashing, string conversion, and `requireNonNull` checks.
  - `Properties`: Format parser handling line continuations, escape sequences (including unicode `\\uXXXX`), colon, equals, and whitespace delimiters, with standard load and store operations.
  - `Random`: High-frequency pseudorandom generator reproducing exact JDK linear congruential generator sequences.
  - `UUID`: RFC 4122 version 4 generation, string parsing, and raw 128-bit component extraction.
  - `BitSet`: Arbitrary-length bit vectors with bitwise logical operations (`and`, `or`, `xor`, `andNot`), intersections, and cardinality counts.

## Streams & Functional Interfaces (`java.util.stream.*`, `java.util.function.*`)

- Stream Pipelines:
  - Reference streams (`Stream<T>`) and primitive specializations (`IntStream`, `LongStream`, `DoubleStream`).
  - Intermediate operations: `filter`, `map`, `mapToInt`, `mapToLong`, `mapToDouble`, `flatMap`, `distinct`, `sorted`, `peek`, `limit`, and `skip`.
  - Terminal operations: `forEach`, `toArray`, `reduce`, `collect`, `min`, `max`, `count`, `anyMatch`, `allMatch`, `noneMatch`, `findFirst`, and `findAny`.
- Collectors:
  - `toList`, `toSet`, `joining` (with custom delimiters, prefixes, and suffixes), `groupingBy`, and `counting`.
- Optionals:
  - `Optional`, `OptionalInt`, `OptionalLong`, `OptionalDouble` with `isPresent`, `ifPresent`, `filter`, `map`, `flatMap`, `orElse`, `orElseGet`, and `orElseThrow`.

## Modern File System & NIO (`java.nio.*`, `java.nio.file.*`)

- NIO File Operations:
  - `java.nio.file.Files`: `readAllBytes`, `readAllLines`, `write`, `copy`, `delete`, `deleteIfExists`, `exists`, `notExists`, `isDirectory`, `isRegularFile`, `size`, `list`, and `createDirectories`.
  - `java.nio.file.Path` and `Paths`: Path normalization, component resolution, relative path resolution, name queries, parent resolution, and path prefix/suffix checks.
- Buffer Manipulation:
  - `ByteBuffer`, `CharBuffer`, `ShortBuffer`, `IntBuffer`, `LongBuffer`, `FloatBuffer`, `DoubleBuffer`.
  - Direct allocation and byte-array wrapping.
  - Endianness handling (`ByteOrder.BIG_ENDIAN`, `ByteOrder.LITTLE_ENDIAN`).
  - Buffer state operations: `position`, `limit`, `capacity`, `flip`, `clear`, `rewind`, `mark`, `reset`, `slice`, `compact`, and read-only buffer creation.

## Stream I/O (`java.io.*`)

- Stream Processing:
  - `DataInputStream` and `DataOutputStream`: Primitive serialization (`readByte`, `readInt`, `readLong`, `readFloat`, `readDouble`, `readUTF`, and their write equivalents).
  - `ByteArrayInputStream`: In-memory streaming with full `mark` and `reset` support.
  - `ByteArrayOutputStream`: Dynamic byte buffering with character set decoding (`toString(String)`).
  - `PushbackInputStream`: Single and multi-byte lookahead buffers.
  - `SequenceInputStream`: Concatenated sequential stream processing.
- Readers & Writers:
  - `InputStreamReader` and `OutputStreamWriter`: Character set conversions (UTF-8, ISO-8859-1, ASCII).
  - `BufferedReader` and `BufferedWriter`: Line buffering (`readLine`), custom buffer sizing, and platform line separator injection.
  - `StringReader` and `StringWriter`: In-memory character sequences.
  - `PrintStream` and `PrintWriter`: Standard output delivery and automatic flushing.
- File System Bindings:
  - `File`: Absolute path resolution, directory traversal (`list`, `listFiles`), file creation, deletion, length queries, and permission queries.
  - `FileInputStream` and `FileOutputStream`: File-backed streaming.
  - `RandomAccessFile`: Positioned file reading and writing.

## Reflection (`java.lang.reflect.*`)

- Metaclass & Member Introspection:
  - Dynamic discovery and invocation of `Constructor`, `Method`, and `Field`.
  - Parameter types, return types, generic signatures, and exception types.
  - Field value accessors and mutators (`get`, `set`, `getInt`, `setInt`, `getByte`, etc.) with automatic primitive widening, unboxing, and type assignability validation.
  - Member visibility control via `setAccessible(true)`.
  - Modifier decoding via `Modifier` (`isPublic`, `isPrivate`, `isProtected`, `isStatic`, `isFinal`, `isSynchronized`, `isAbstract`).
  - Dynamic array instantiation and manipulation via `java.lang.reflect.Array` (`newInstance`, `get`, `set`, `getLength`).

## Concurrency & Synchronization (`java.util.concurrent.*`)

- Lock-Free Primitives:
  - `AtomicInteger`, `AtomicLong`, `AtomicBoolean`, `AtomicReference`.
  - Compare-and-swap operations (`compareAndSet`), atomic arithmetic (`getAndAdd`, `addAndGet`, `getAndIncrement`, `incrementAndGet`), and atomic replacement (`getAndSet`).
- Coordination & Structures:
  - `CountDownLatch`: Thread barrier synchronization (`await`, `countDown`, `getCount`).
  - `ConcurrentLinkedQueue`: Thread-safe, non-blocking lock-free queue operations (`add`, `offer`, `poll`, `peek`, `isEmpty`, `size`).

## Cryptography & Security (`javax.crypto.*`, `java.security.*`)

- Symmetric Encryption:
  - `Cipher`: Hardware-accelerated AES in `ECB` and `CBC` modes with `PKCS5Padding` and `NoPadding`.
  - `SecretKeySpec` and `IvParameterSpec` configuration.
- Message Authentication & Hashes:
  - `MessageDigest`: Cryptographic hashes for `MD5`, `SHA-1`, and `SHA-256`.
  - `Mac`: Hash-based message authentication using `HmacSHA1`, `HmacSHA256`.
- Certificates & Keys:
  - RSA key decoding and PKCS#1 v1.5 signature verification.
  - X.509 certificate parsing and component retrieval (`X500Principal`).
  - Public/private key specs (`PKCS8EncodedKeySpec`, `X509EncodedKeySpec`).
- Secure Random Numbers:
  - `SecureRandom`: Cryptographically secure pseudorandom number generator backed by `SHA1PRNG` and OS entropy.
- Encoding:
  - `Base64`: RFC 4648 compliant encoding and decoding for standard, URL-safe, and MIME profiles, with optional padding omission.

## Networking (`java.net.*`)

- HTTP Clients:
  - `URL`: Protocol, host, port, path, and query parsing.
  - `HttpURLConnection`: Request headers, response code handling, redirect following, and input stream delivery.
- Sockets:
  - `Socket` and `ServerSocket`: TCP client connection and server listener streams.
  - `InetAddress`: Hostname resolution, loopback resolution, and byte-array representation.
- URL Utilities:
  - `URLEncoder` and `URLDecoder`: Application-x-www-form-urlencoded compliant encoding and decoding.

## Regular Expressions (`java.util.regex.*`)

- Compilation & Patterns:
  - `Pattern`: Compiles regular expressions with flags (`CASE_INSENSITIVE`, `DOTALL`, `MULTILINE`, `UNICODE_CASE`).
  - Pattern quoting via `Pattern.quote` and `\\Q...\\E` literal blocks.
- Matching & Substitution:
  - `Matcher`: Incremental discovery (`find`), full matching (`matches`), prefix matching (`lookingAt`), and partial matching checks (`hitEnd`).
  - Capture groups: Numbered groups, named groups, group counting, and boundary offsets (`start`, `end`).
  - Dynamic replacement: `appendReplacement` and `appendTail` with capture reference expansion (`$1`, `${name}`) and literal quote escaping.

## Android Runtime Emulation (`android.util.*`)

- Logging Framework:
  - `android.util.Log`: Native logging routing for `Log.v`, `Log.d`, `Log.i`, `Log.w`, `Log.e`, and `Log.wtf`.
  - Log level filtering via `isLoggable`.
  - Exception stack formatting via `getStackTraceString`.
  - Priority constants (`VERBOSE`, `DEBUG`, `INFO`, `WARN`, `ERROR`, `ASSERT`).

## Known limitations

- Regular expression backreferences and lookarounds are not supported; the
  regex engine is a finite-automaton implementation. Patterns using them
  fail visibly instead of matching incorrectly.
- `MathContext.hashCode()` is not implemented.
- `HashMap` iteration order is insertion order. The Java specification
  does not define an iteration order, and programs must not depend on a
  particular JDK bucket order.
- Unimplemented native methods are reported by name when reached; they
  are never silently faked with a plausible-looking result.
