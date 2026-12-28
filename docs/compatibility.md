# Compatibility

Coverage is partial, and this page is the honest map. dalvikvm runs real dex-packaged developer tools end to end, and it fails by name outside the surface it implements. Both halves of that sentence are the product.

## Proven on real tools

| Tool | State |
| --- | --- |
| ECJ 3.27.0 | Compiles Java source. Frozen output byte-identical in gate runs. |
| D8 8.2.47 | Dexes class files. Frozen output byte-identical in gate runs. |
| R8 8.2.47 | Shrinks and optimizes with a keep rule. Valid dex, not byte-identical to host JVM output. |
| apksigner 0.9 | Signs and verifies APKs, v1, v2 and v3. Full app build signed and verified end to end. |
| manifest-merger 32.5.3 | Merges Android manifests, byte-identical to the JVM oracle on tested inputs. |
| Kotlin | Hello plus data class, lambdas, when, templates and ranges, output byte-identical to the JVM oracle, zero unimplemented hits. Coroutines and reflect not tried. |

The frozen gate is the discipline behind this table. ECJ, D8, signing and merger outputs matched recorded references on tested inputs; R8 produced valid dex that differed from host JVM output. Zero unimplemented-native hits were recorded in those gate runs. Proven means that exact version and workload, not every input. Tried, for Kotlin, means the listed workload matched the JVM oracle; coroutines and reflection were not tried.

## Formats

DEX 035, 037, 038 and 039 load; other DEX versions are rejected. On dev, smali text assembles in memory and jar/apk containers contribute dex and smali entries and resources. In beta.3, jar/apk containers load only `classes.dex`. JVM `.class` files do not load, by design.

## Known gaps

- Beta software. Expect missing surface, named when you hit it.
- No JIT. The interpreter is the execution engine.
- Guest threads are serialized by a global lock (GIL, one guest thread executing bytecode at a time).
- Partial class library. Unsupported methods fail by name with the full signature.
- Regex backreferences and lookarounds are unsupported.
- Crypto surface is narrow: AES ECB and CBC, HMAC, RSA PKCS#1 v1.5. ECB leaks plaintext patterns and CBC here is not authenticated encryption; do not design new security protocols around the available surface.
- XML support has XPath, XSLT, XSD and DTD gaps, and external entity fetching is off.
- Parallel streams run sequentially. CompletableFuture completes inline.
- Not an Android emulator. No GUI, no Android framework, no JNI.

## How to read a failure

An `UnsatisfiedLinkError` naming a class, method and signature means that exact native is not implemented yet. It does not mean your program is wrong. A small repro dex plus that error name is the most useful bug report this project can receive, because coverage grows exactly where real programs hit the edge.

The exhaustive per-class inventory lives in the repository [COMPATIBILITY.md](https://github.com/farhaanaliii/dalvikvm/blob/main/COMPATIBILITY.md), which is the same source GitHub readers see. This page is the summary a new user needs before relying on the VM.

## How this page stays honest

Proven means a real tool ran end to end and its output matched the recorded reference. Tried means a workload ran and matched an oracle. Everything else is a gap until a workload proves it, and gaps fail by name at the call site instead of returning a plausible wrong answer.
