<!-- Generated from docs-src/README.md by scripts/render-docs.py. Edit the template, not this file. -->

# dalvikvm documentation

These markdown files are the one source for both GitHub reading and
the website. The generator in [`website/`](../website/README.md)
builds them into the site with `python3 website/build.py`; edit the
markdown here, never generated HTML.

The downloadable release is `0.1.0-beta.3`. Smali input, the IR
builder, IR structs, the `smali!` macro and the raw opcode are
unreleased dev work, and each page labels them dev where it matters.
The beta.3 release runs dex files, directories of dex files, and jar/apk
containers through the `.dex` entries inside them.

## Start

- [Install](install.md): release downloads with checksums, source
  builds, the Rust library route, Termux, and the smoke test.
- [First run](first-run.md): run dex and smali programs, arguments,
  properties and exit codes, real tools, the full command line.
- [Classpath](classpath.md): entry forms, order, duplicates and
  shadowing, resources, multi-dex, loading caps, what does not load.
- [Examples](examples.md): the seven standalone Rust examples,
  smallest first, with exact output.

## Embed

- [Embedding in Rust](embedding.md): the library API, five front
  doors, calling guest methods, errors, threading, resource limits.
- [IR builder](ir-builder.md): generating guest programs from Rust,
  registers, helpers, labels, tries, payloads, validation, raw opcode.

## Reference

- [Compatibility](compatibility.md): proven tools, covered packages,
  failure semantics, known gaps, and how testing backs the claims.
- [Canonical IR spec](ir-spec.md): invariants, program shape, side
  tables and validation behind every front door.
- [Opcode coverage](opcode-coverage.md): 218 of 218 standard
  mnemonics, modern kinds, fused variants and payloads.
- [IR spec source](ir-spec/README.md) and
  [opcode coverage source](ir-spec/opcode-coverage.md) stay the
  exhaustive tables behind the summaries above.

The home page source is [index.md](index.md).

## Reading paths

New to dalvikvm: Install, then First run, then Classpath. Embedding
it: Examples, then Embedding in Rust, then IR builder if you generate
programs. Checking whether your workload runs: Compatibility first,
then run it with `--report-unimplemented` and read the named
failures. Building a frontend or depending on IR shapes: Canonical
IR spec, Opcode coverage, then the exhaustive sources they summarize.
