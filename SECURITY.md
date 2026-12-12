# Security Policy

## Reporting a vulnerability

Please do not open a public issue for a security vulnerability.

Report it privately by email to i.farhanali.dev@gmail.com with:

- a description of the issue and its impact,
- the dalvikvm version or commit you tested,
- a minimal dex file or Java source that reproduces it, if you have one,
- the command line you ran.

You will get an acknowledgement, and a fix or a clear explanation of the
outcome. Please give the maintainer a reasonable chance to fix the issue
before disclosing it publicly.

## Scope

dalvikvm executes untrusted bytecode, so the following are in scope:

- a malformed dex, jar, or apk that crashes the VM with a Rust panic,
  memory corruption, or an out-of-bounds access instead of a clean error,
- guest code escaping the VM to read or write host state it should not
  reach through the implemented class-library surface,
- incorrect cryptography that silently produces wrong signatures or
  digests.

A guest program doing something the Java class library legitimately
allows (for example reading a file it was given access to) is not a
vulnerability by itself. Known unimplemented behavior is listed in
`COMPATIBILITY.md` and is not a security issue.
