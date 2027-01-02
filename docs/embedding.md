# Embedding in Rust

dalvikvm is a library first and a binary second. If your
Rust program needs to execute dex, you do not shell out to
anything: you load the program, build a `Vm`, and call in.
The library and the binary are the same code, so a workload
proven through the CLI behaves the same embedded.

Add it as a git dependency, pinned to the exact revision
you tested. It is not a crates.io release:

```toml
[dependencies]
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm", rev = "eb4c3dd03d317cd76d70ae9945d67c66dc1b8769" }
```

The supported embedding API is the narrow facade at the
crate root: `Vm::builder()` with sandbox limits,
`Vm::run_main`, and `Vm::call_static`, plus `dex` (parse
and inspect dex, convert IR) and `ir` (build programs
directly). The wide `vm` and `interp` modules stay
reachable for advanced use, but they are doc-hidden
implementation detail whose types carry invariants safe
code must not forge, and they may change without notice.

Cargo features: `default = ["smali"]`. The binary is the
separate `dalvikvm-cli` package; it enables `smali`
because the CLI loads `.smali` classpath entries. The
`smali` feature is the smali text front door
(`parse_smali`, `smali!`). An embedder who only runs dex
or IR can set `default-features = false` and get the
runtime without the smali crate; add
`features = ["smali"]` back if guest code arrives as
smali text.

Under those paths the code is five workspace crates, all
versioned in lockstep at the release version and none
published to crates.io: `dalvikvm-ir` (canonical IR, builder,
predecode), `dalvikvm-dex` (parsed dex model and dex
frontend, depends on the IR crate), `dalvikvm-smali` (smali
frontend, depends on the IR crate), and `dalvikvm` itself
(runtime, native class library, and sandbox, depends on
the three frontend crates and re-exports them as
`dalvikvm::ir`, `dalvikvm::dex`, and the smali front
doors), and `dalvikvm-cli` (the command line binary,
depends on `dalvikvm`). Depend on the
top crate as above; the split is for build and boundary
clarity, not a separate release train.

## The smallest embed

Complete program, using the smali macro front door (dev
only; beta.1 has no smali macro). It executes the guest
`main` and prints `hello`:

```rust
use std::sync::Arc;

use dalvikvm::Vm;

fn main() {
    let dex = Arc::new(dalvikvm::smali!(r#"
.class public LHello;
.super Ljava/lang/Object;
.method public static main([Ljava/lang/String;)V
    .registers 2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
"#).unwrap());

    let mut vm = Vm::builder().dex(dex).build();
    vm.run_main("LHello;", &[]).unwrap();
}
```

That is the whole run sequence. The builder hands back a
boxed `Vm`, because guest threads hold the `Vm` address and
a boxed value keeps a stable address without the embedder
remembering the rule. `run_main` takes a dotted name or a
descriptor plus the guest `String[]` arguments, finds
`public static void main(String[])`, initializes the class
so static initializers run exactly once in superclass-first
order, and executes. A missing class or main is a named
guest error, never a panic. Builder options cover system
properties, heap and stack limits, an execution budget,
captured stdout (`capture_stdout(true)`, read back with
`vm.take_captured_stdout()`), and the sandbox limits below.

## Five front doors, one interpreter

There are five ways to get a program in, and they all land
on the same canonical IR and the same interpreter:

| Front door | Entry point | Availability |
| --- | --- | --- |
| Dex bytes or files | `DexFile::parse(&bytes)` | beta.1 and dev |
| Smali text | `dalvikvm::smali!` or `dalvikvm::parse_smali(source)` | dev only |
| IR builder | `dalvikvm::ir::ProgramBuilder`, then `DexFile::from_program` | dev only |
| IR structs | `dalvikvm::ir::Program` filled in directly, then `DexFile::from_program` | dev only |
| Raw opcode | `MethodBuilder::raw` inside a builder program | dev only |

Dex bytes are the door for programs that already exist as
dex, whether they arrive as files, over a socket or from a
database. Parsing validates the header, checksum and
tables up front, so malformed bytes fail at parse time by
name, before any guest code runs:

```rust
let bytes = std::fs::read("classes.dex").unwrap();
let dex = Arc::new(DexFile::parse(&bytes).unwrap());
let mut vm = Vm::builder().dex(dex).build();
vm.run_main("Lcom/example/Main;", &[]).unwrap();
```

That fragment reuses the builder and `vm.run_main` from
the complete program above. `DexFile::parse_with_threads` takes an explicit
worker count for parsing class definitions in large dex
files, the library form of the CLI `--threads` option.

Smali text is the door for readable guest code inside your
Rust source. The macro takes a string literal and expands
only to `parse_smali`, so errors keep the central
`smali line N:` shape and unsupported directives fail by
name. The builder and structs doors are for programs your
Rust code generates; [IR builder](ir-builder.md) covers
them. Whichever door you use, the result is a `DexFile`
the `Vm` executes, and a workload behaves the same through
every door.

One parsed dex may be shared across `Vm` instances: wrap it
in `Arc`, clone the `Arc` into each `Vm` with `add_dex`.
`DexFile` is the parsed model only: header, tables, class
definitions with annotations and static values, and the common
IR program. It holds no VM-local ids, so it can be inspected
without a `Vm` (`class_names`, `find_class`, `get_field`,
`get_method`, and the public tables). Everything a `Vm`
resolves at runtime against a dex, interned string ids, class
object ids, and static field slots, lives in that `Vm`'s own
runtime state, so sharing a parsed dex never shares ids or
slots between `Vm` instances. Parse once, run many.

## Calling guest methods

Running a `main` class is the simple case. Embedders
usually want the other direction: host Rust calls a named
guest method, passes arguments, and gets a return value or
a guest exception back. The `invoke_method` example shows
it end to end:

```bash
$ cargo run --release -q --example invoke_method
add(19, 23) = 42
greet() = "Hello from a hand-built dex!"
boom() surfaced in Rust as Err: java.lang.RuntimeException: boom from a hand-built dex
```

`vm.call_static(class, method, signature, args)` calls one
static method by exact descriptor signature, initializing
the class first. Arguments and the return cross through the
narrow `dalvikvm::Value` type, never as register words or
heap ids:

```rust
use dalvikvm::Value;

let sum = vm.call_static("LExample;", "add", "(II)I", &[Value::Int(19), Value::Int(23)]).unwrap();
assert_eq!(sum, Value::Int(42));
let greeting = vm.call_static("LExample;", "greet", "()Ljava/lang/String;", &[]).unwrap();
assert_eq!(greeting, Value::String("hi".to_string()));
```

`Value` covers `Void`, `Boolean`, `Byte`, `Char`, `Short`,
`Int`, `Long`, `Float`, `Double`, `String`, and `Null`.
Conversion is exact, with no widening: `Value::Int` does not
fit a `long` parameter, and `Value::String` fits only a
`String` parameter. `Value::Null` fits any reference or
array parameter, and a guest `String` method returning null
comes back as `Value::Null`. No other guest object or array
crosses this door, in either direction, so no heap id can
leak to the host or be forged back in. A method returning
another object or array type, a wrong argument count, or a
type mismatch fails by name as
`CallStaticError::Value(ValueError)` before class
initialization, argument allocation, or guest execution:
the guest method does not run and no heap object is
allocated for the failed call. Guest failures stay guest
failures inside `CallStaticError::Execute`: a thrown Java
exception surfaces as `ExecuteError::Guest`, naming the
throwable, and does not unwind through your program. An
unimplemented native fails the same way, by name with the
full signature, so an embedder can tell "guest said no"
apart from "VM cannot do this yet" and from "host passed
the wrong `Value`". Nothing returns a silent fake success.

## Errors stay honest

The failure semantics are exact, embedded or not:

- An unimplemented native method, constructor or interface
  default with no body throws `java.lang.UnsatisfiedLinkError`
  naming the class, method and full signature. It never
  returns null, 0 or void success.
- A missing static field throws `java.lang.NoSuchFieldError`
  naming the class and field.
- A failing class initializer surfaces as
  `ExceptionInInitializerError`, and the class stays
  erroneous.
- Malformed dex, smali or IR fails at load or build time,
  by name, before execution.
- The allowlist of intentional silent exceptions is empty.

Forged method references to tabled native methods (file and
stream I/O, thread and process control, reflection, zip and
datagram sockets, `Object` wait and notify) are rejected at
resolve time when the signature is not a real overload, so
guest code cannot reach a native body through a signature
that does not exist.

## Threading model, plainly

Guest threads are real host threads, serialized by a global
interpreter lock. Guest code that spawns threads runs
correctly, monitors, wait and notify included, but one
guest thread executes bytecode at a time; sleeping,
waiting and blocking I/O release the lock and reacquire it
before touching VM state again. Parallel streams run
sequentially, and `CompletableFuture` stages stay inline on
the caller thread.

Host Rust threads can each own a separate `Vm`; do not
share one `Vm` between threads. If your workload is one big
guest program that assumes parallel guest threads for
speed, measure before you commit to it. If your workload is
many independent guest runs, one VM per host thread scales
the normal way, sharing one parsed dex between them.

Vm lifecycle, plainly:

- Guest threads hold the `Vm` address. Keep the `Vm` at a
  stable address (Box it) once guest threads have started;
  do not move it while they live.
- `vm.shutdown()` ends the lifecycle: executor pools stop,
  blocked guest threads wake, busy guest threads abort at
  the next interpreter checkpoint, and every guest thread,
  daemon included, is joined. Dropping the `Vm` runs
  shutdown, so no manual join is needed. Shutdown is
  idempotent and terminal: executing afterwards returns
  `ExecuteError::Trap(VmTrap::Shutdown(..))`, and starting a new guest
  thread fails by name. Call shutdown from the owning host
  thread while it is not executing guest code. A guest
  thread blocked in a host native call (socket or file I/O)
  is joined only after that call returns.
- After a guest thread panics, do not reuse the `Vm`. Drop
  it and build a fresh one.

A non-daemon guest thread that never finishes keeps the CLI
process alive, as in Java. Daemon threads do not. For an
embedded `Vm`, shutdown and drop join both kinds.

`run_main` returns `dalvikvm::ExecuteError`, and
`call_static` returns `dalvikvm::CallStaticError`, whose
`Execute` variant carries that same `ExecuteError` and
whose `Value` variant is the host conversion failure
above. `ExecuteError::Guest` is a
Java-visible failure: a thrown guest exception or an
unimplemented native, named in the `VmError`.
`ExecuteError::Trap` is a host trap, one of three distinct
`dalvikvm::VmTrap` variants, never a guest exception:
`VmTrap::Sandbox` means sandbox policy denied or
quota-trapped the guest, `VmTrap::Budget` means the execution
budget ran out, and `VmTrap::Shutdown` means the host ended
the Vm lifecycle. No channel reaches you as a panic;
there is no `catch_unwind` in the embedding contract.

## Resource limits

Untrusted dex can loop forever. The builder `execution_budget`
caps guest execution at roughly a step limit, checked every
1024 backward branches or invokes; the default is
unlimited. Exceeding the budget returns
`ExecuteError::Trap(VmTrap::Budget(..))` from
`run_main`/`call_static`, carrying the limit and the steps used.
Call `Vm::reset_after_budget_abort` on the same thread
before reusing or dropping the `Vm`:

```rust
let mut vm = Vm::builder().dex(dex).execution_budget(1_000_000).build();
let result = vm.run_main("LLoop;", &[]);

if matches!(result, Err(dalvikvm::ExecuteError::Trap(_))) {
    vm.reset_after_budget_abort();
}
```

That fragment assumes `dex` is already parsed, as in the
complete program above.
A native operation interrupted mid-update by the abort may
leave the object it was mutating inconsistent, so dropping
the `Vm` after an abort is the safest option. The CLI
`--max-steps` option is this same budget with a named
error and exit code 1.

> [!WARNING]
> The sandbox is beta and is NOT guaranteed secure. No security audit, escapes may exist, and it must not be the only protection for hostile code. Use an OS container, a VM, or a low-privilege user. In-process sandbox is policy, not OS isolation. Process sandbox worker is same-user: Linux Landlock, seccomp and namespaces are best-effort and may be unavailable (check the isolation line), macOS is Unix-basic only, Windows is Job Object limits only with file and network deny in-process only and per-file-size and open-file OS limits unavailable-windows.

A budget alone is not a security sandbox. For host denial,
install a sandbox policy before running guest code:

```rust
let mut vm = Vm::builder()
    .dex(dex)
    .sandbox_fuel(1_000_000)
    .sandbox_deadline(std::time::Duration::from_secs(2))
    .sandbox_output_bytes(64 * 1024)
    .allow_root("/srv/guest-data")
    .build();
```

Any `sandbox_*` or `allow_*` builder call installs the
deny-host policy first. The full `SandboxPolicy` struct is
still available through `VmBuilder::sandbox(policy)` and
`vm.set_sandbox(...)` for advanced use.

With a policy, every native is classified centrally: pure
families run, file, network, and environment natives trap
unless the call is inside a scoped allow (a
symlink-resolved root, a host, an env name) or the exact
native identity is allowlisted, and process, unsafe, other
host, and unclassified natives trap unless allowlisted by
exact identity. Fuel, deadline, heap, stack,
output, file-open, socket-open, thread, and native-call
quotas bound resource use. A trap returns as
`ExecuteError::Trap(VmTrap::Sandbox(..))`; guest try/catch
cannot catch it. Read `vm.sandbox_stats()`, then call
`vm.reset_after_budget_abort()` before reusing or dropping
the Vm. The CLI form is `--sandbox` plus the
`--sandbox-*` quota and allow flags.

This is the in-process sandbox policy. It is not OS isolation:
a bug in a native body is an escape, and a blocking native
call is only checked again after it returns.

The process sandbox is the CLI `--sandbox-isolate` form: the guest runs
in a disposable worker process under a broker, with the
in-process policy still enforced inside the worker. The broker
scrubs the environment (only `--sandbox-allow-env` names are
passed), gives the worker an empty temporary working
directory and closed stdin, puts it in its own session and
process group, and sets OS limits before exec: address
space (default 2 GiB), CPU seconds (default 120), per-file
size (default 64 MiB), open files (default 256), no core
dump, and no-new-privileges on Linux. On Linux the broker
also tries user (with uid/gid mapping), mount, uts, ipc,
and pid namespaces, plus a net namespace when the policy
allows no network; mounts are made private and `/proc` and
`/sys` are masked with empty tmpfs mounts. After loading,
before guest code, the worker restricts itself with
Landlock (classpath and bootclasspath read-only, allow
roots and the worker cwd read/write, a small system surface
for resolver, timezone, CA, and shared-library reads, TCP
bind denied, TCP connect denied or restricted to the
allow-host ports) and installs a seccomp allowlist on
x86_64/aarch64: default EPERM, arch checked, clone only
for threads, prctl only for thread naming, tgkill only to
itself, no writable+executable mappings, socket syscalls
only when the policy allows network and then only
inet/inet6/unix/netlink and never raw. The capability
bounding set is dropped, dumpable is off, and a host-root
worker drops to nobody (a root mapped inside a user
namespace is reported as mapped-root). Every mechanism is
best-effort where the host decides, and the applied set is
named in the isolation line printed with `--sandbox-stats`
(`landlock=`, `seccomp=`, `uid=`, `job=`, `namespaces=`); an
unavailable mechanism is reported by name, never silently
claimed.
Broker and worker speak a line protocol on an inherited
channel (fd 3 on Unix, two anonymous pipes on Windows):
handshake, running, one result frame with exit code, trap
kind, and counters; a malformed frame or a worker death by
signal is a named broker error. The broker forwards output
under a byte cap (the policy output quota, or 16 MiB) and
kills the whole process group (the job on Windows) when the
cap or the policy deadline is exceeded, including while a
blocking native call is parked. `--sandbox-limit-memory`,
`--sandbox-limit-cpu-seconds`, `--sandbox-limit-file-size`,
and `--sandbox-limit-open-files` tune the limits and each
implies `--sandbox-isolate`. Linux is the hardened
platform. macOS gets the Unix-basic worker (process,
limits, process group, env scrub, in-process policy) with Landlock,
seccomp, and namespaces reported unavailable by name.
Windows gets a Job Object worker: the broker creates the
worker suspended, assigns it to a job, and only then lets it
run. The job holds one active process, so the worker cannot
create child processes; CPU user-time and committed-memory
limits apply per process and per job; kill-on-job-close
kills the worker when the broker dies. Only the worker
stdin (the NUL device), stdout, stderr, and IPC pipe handles
are inherited. The environment is scrubbed to allow-env
names plus `SystemRoot`, which Windows system code needs and
the guest env policy still gates by name. The empty working
directory carries an owner-only DACL. Before guest code the
worker verifies it is in a job with the required limits and
fails by name otherwise. File and network restriction on
Windows is the in-process policy only: there is no Landlock
or seccomp equivalent claimed, and per-file-size and
open-file OS limits do not exist there. The isolation line
names `file=unavailable-windows`,
`network=unavailable-windows`,
`file-size=unavailable-windows`, and
`open-files=unavailable-windows`. The worker runs as the
operator's user account. Other platforms fail by name
instead of running in-process; there is no silent fallback.
Advanced embedders get the doc-hidden `dalvikvm::sandbox_process::SandboxLimits`,
`HardenRequest`/`WorkerHardening` with `harden_worker`,
and the frame codec; the worker entry point is the CLI's
reserved `--sandbox-worker` flag, which never runs guest
code without the broker handshake and a sandbox policy.
Known limits, stated plainly: the worker keeps the
operator's kernel uid (a user namespace maps it, it does
not change it), there is no per-process-count rlimit, stat
and readlink metadata outside the roots is not governed by
Landlock, and process execution is unavailable inside the
worker even for an allowlisted Runtime identity.

## Where this fits

Developer tooling, command line binaries, backend utilities
and test harnesses. Headless by design: there is no GUI and
no Android framework underneath, and guest threads are
serialized by a global lock in this beta. Typical shapes:

- A build tool that runs ECJ, D8 or apksigner dex inside
  its own process instead of spawning a JVM.
- A test harness that executes guest logic per case, one
  fresh `Vm` per case, sharing one parsed dex.
- A service that evaluates dex-packaged rules with an
  instruction budget per request.
- A code generator that builds guest programs with the IR
  builder and executes them without writing dex to disk.

## What embedding does not give you

There is no JNI and no way to load guest native libraries.
There is no Android framework: no activities, no intents,
no UI. There is no dex writer and no smali printer; the VM
reads, builds and executes, it does not emit bytecode. The
class library is the Java-style core surface the VM
implements, and [Compatibility](compatibility.md) is the
honest map of where that surface ends. Internal VM state
that carries invariants (collection state, heap counters,
profiler, class initialization set, exception traces, frame
registers) is crate-private; embedders read it through
accessors, and constructing internal types directly is not
supported.

## Version and compatibility for embedders

Pin `rev` in `Cargo.toml`, and therefore `Cargo.lock`, and
treat a bump like any dependency upgrade: run your guest
workloads, watch for named unimplemented natives, and read
the changelog. The IR shape is part of the API:
operand shapes and struct fields can change between
revisions until a stable release says otherwise, so code
built on structs or the raw opcode path should expect to
adjust on a bump. The builder and the dex and smali doors
are the steadier surface.

Next: [Examples](examples.md) to run, or
[IR builder](ir-builder.md) to generate programs.
