# Changelog

## [Unreleased]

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
  dex-packaged tool builds patched for classes dalvikvm does not
  implement yet. Stock upstream tool dex are not proven and may hit
  unimplemented natives, which fail by name.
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
