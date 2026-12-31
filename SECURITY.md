# Security

Found a security bug? Do not open a public issue. Email
i.farhanali.dev@gmail.com with what you found, the version or commit
you tested, the command you ran, and a small dex or Java program that
shows it if you have one. Give it a reasonable chance to get fixed
before posting it publicly.

## What counts

dalvikvm runs untrusted bytecode, so these are in scope:

- A malformed dex, jar, or apk that panics the VM, corrupts memory, or
  reads out of bounds instead of failing with a clean error.
- Guest code reaching host state it should not reach through the
  class library.
- Crypto that silently produces wrong signatures or digests.

A guest program doing something the Java library plainly allows, like
reading a file it was handed, is not a vulnerability by itself. With a
sandbox policy installed (`--sandbox` or `Vm::set_sandbox`), guest code
reaching denied file, network, process, environment, or
unclassified native access, or
exceeding a quota without a trap, is in scope. The sandbox is
in-process policy, not OS isolation.
Unimplemented behavior is listed in COMPATIBILITY.md and is not a
security issue either.
