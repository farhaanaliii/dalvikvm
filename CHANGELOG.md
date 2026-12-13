# Changelog

## [Unreleased]

## [0.1.0] - 2026-12-13

First release.

- Runs dex, jar, and apk inputs on Windows and Linux. No JDK, no
  Android runtime, no emulator.
- Single-threaded interpreter, no JIT. Also usable as a Rust library
  if you want to embed it and run dex from your own program.
- Known gaps are listed in the README and COMPATIBILITY.md. Regex
  backreferences and lookarounds are the main one.
