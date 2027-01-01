# Security

> [!WARNING]
> The sandbox is beta and is NOT guaranteed secure. It has had no security audit, and escapes may exist. Do not rely on it as the only protection for hostile or untrusted code. For hostile code, use an OS container, a VM, or a low-privilege user account, with the sandbox as one extra layer at most.
>
> The in-process sandbox is policy inside the VM, not OS isolation. The process sandbox worker runs as the same user. On Linux, Landlock, seccomp and namespaces are best-effort and may be unavailable, so check the isolation line. macOS is Unix-basic only. Windows is Job Object limits only, with file and network deny in-process only and per-file-size and open-file OS limits unavailable-windows.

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
exceeding a quota without a trap, is in scope. That policy
(the in-process sandbox) is policy only, not OS isolation. With
`--sandbox-isolate` (the process sandbox) the guest also runs in a
disposable worker process under a broker with OS limits, a
scrubbed environment, and an empty working directory. On
Linux the worker is further restricted by Landlock path/TCP
rules, a seccomp syscall allowlist, and best-effort
namespaces, each reported by name in the `--sandbox-stats`
isolation line; macOS gets the Unix-basic worker only;
Windows gets a Job Object worker (one active process, CPU
user-time and committed-memory limits, kill on broker death,
restricted inherited handles, scrubbed environment, empty
owner-only working directory) with file and network
restriction in-process only and per-file-size and open-file
OS limits named unavailable-windows in the isolation line,
never claimed; other platforms fail by name instead of
falling back in-process;
guest code escaping the worker, reaching host state the
policy denies, or exceeding a broker cap or limit without
being killed and named is in scope.
Unimplemented behavior is listed in COMPATIBILITY.md and is not a
security issue either.
