# Changelog

## [Unreleased]

## [0.1.0] - 2026-12-13

First release.

- Runs dex on Windows and Linux. No JDK, no Android runtime, no
  emulator. An .apk, or a .jar packaged with classes.dex inside,
  works on the classpath because the dex inside it runs; a normal
  Java .jar of JVM .class files does not.
- Single-threaded interpreter, no JIT. Also usable as a Rust library
  if you want to embed it and run dex from your own program.
- Known gaps are listed in the README and COMPATIBILITY.md. Regex
  backreferences and lookarounds are the main one.
