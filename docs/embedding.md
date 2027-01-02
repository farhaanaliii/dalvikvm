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

The supported embedding API is four modules: `dex` (parse
and inspect dex, convert IR), `vm` (the virtual machine and
heap), `interp` (execute methods, initialize classes) and,
`ir` (build programs directly). Every other module
is an implementation detail whose types carry invariants
safe code must not forge; they are hidden or crate-private
and may change without notice. This release exposes `dex`, `vm`, `interp` and `ir`,
including the builder and the `smali!` macro.

Under those paths the code is four workspace crates, all
versioned in lockstep at the release version and none
published to crates.io: `dalvikvm-ir` (canonical IR, builder,
predecode), `dalvikvm-dex` (parsed dex model and dex
frontend, depends on the IR crate), `dalvikvm-smali` (smali
frontend, depends on the IR crate), and `dalvikvm` itself
(runtime, native class library, sandbox, and CLI, depends on
all three and re-exports them as `dalvikvm::ir`,
`dalvikvm::dex`, and the smali front doors). Depend on the
top crate as above; the split is for build and boundary
clarity, not a separate release train.

## The smallest embed

Complete program, using the smali macro front door (dev
only; beta.1 has no smali macro). It executes the guest
`main` and prints `hello`:

```rust
use std::sync::Arc;

use dalvikvm::dex::DexFile;
use dalvikvm::interp::{ensure_class_initialized, execute_method};
use dalvikvm::vm::{ArrayData, DalvikObject, Vm, intern_class_name};

fn run_main(dex: &Arc<DexFile>, class_desc: &str) {
    let mut vm = Vm::new();
    vm.add_dex(Arc::clone(dex));

    let def = dex.find_class(class_desc).unwrap();
    let main = def.direct_methods.iter()
        .find(|m| dex.get_method(m.method_idx).unwrap().1 == "main")
        .unwrap();
    let proto = dex.get_method(main.method_idx).unwrap().2.clone();
    let code = Arc::clone(main.code.as_ref().unwrap());

    let args = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(Vec::new()),
    });

    ensure_class_initialized(&mut vm, class_desc).unwrap();
    execute_method(&mut vm, dex, class_desc, "main", &proto, &code, &[args]).unwrap();
}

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

    run_main(&dex, "LHello;");
}
```

Read the run sequence once and every example is familiar:
build a `Vm`, give it the dex with `add_dex`, find the
class and method, allocate the `String[]` argument array on
the VM heap, initialize the class so static initializers
run exactly once in superclass-first order, then execute.
Class initialization is explicit here because you are the
launcher; `ensure_class_initialized` is the same entry the
CLI uses before calling `main`.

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
run_main(&dex, "Lcom/example/Main;");
```

That fragment reuses `run_main` from the complete program
above. `DexFile::parse_with_threads` takes an explicit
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

Arguments travel as register words in a `&[u32]` slice, in
declaration order, with the receiver first for instance
methods. Wide values (`long`, `double`) occupy two words,
low word first. Object references are heap ids, with 0 as
null. The return is a `u64`: narrow values in the low word,
wide values packed whole, object references as their heap
id. Reading a returned `String` back is a heap lookup:

```rust
let object_id = call(&mut vm, &dex, "greet", &[]);

match vm.heap.get(object_id as u32) {
    Some(DalvikObject::String(value)) => println!("greet() = \"{value}\""),
    other => panic!("greet returned an unexpected heap object: {other:?}"),
}
```

That fragment is from the example, where `call` wraps
`execute_method` with the method lookup. Guest failures
stay guest failures: a thrown Java exception surfaces as
`ExecuteError::Guest`, naming the throwable, and does not
unwind through your program. An unimplemented
native fails the same way, by name with the full signature,
so an embedder can tell "guest said no" apart from "VM
cannot do this yet". Nothing returns a silent fake success.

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

`execute_method` and `ensure_class_initialized` return
`dalvikvm::vm::ExecuteError`. `ExecuteError::Guest` is a
Java-visible failure: a thrown guest exception or an
unimplemented native, named in the `VmError`.
`ExecuteError::Trap` is a host trap, one of three distinct
`dalvikvm::vm::VmTrap` variants, never a guest exception:
`VmTrap::Sandbox` means sandbox policy denied or
quota-trapped the guest, `VmTrap::Budget` means the execution
budget ran out, and `VmTrap::Shutdown` means the host ended
the Vm lifecycle. Neither channel reaches you as a panic;
there is no `catch_unwind` in the embedding contract.

## Resource limits

Untrusted dex can loop forever. `Vm::set_execution_budget`
caps guest execution at roughly a step limit, checked every
1024 backward branches or invokes; the default is
unlimited. Exceeding the budget returns
`ExecuteError::Trap(VmTrap::Budget(..))` from
`execute_method`, carrying the limit and the steps used.
Call `Vm::reset_after_budget_abort` on the same thread
before reusing or dropping the `Vm`:

```rust
vm.set_execution_budget(Some(1_000_000));
let result = execute_method(&mut vm, &dex, "LLoop;", "main", &proto, &code, &[args]);

if matches!(result, Err(dalvikvm::vm::ExecuteError::Trap(_))) {
    vm.reset_after_budget_abort();
}
```

That fragment assumes `vm`, `dex`, `proto`, `code` and
`args` are already built, as in the complete program above.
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
let mut policy = dalvikvm::vm::SandboxPolicy::deny_host();
policy.fuel = Some(1_000_000);
policy.deadline = Some(std::time::Duration::from_secs(2));
policy.output_bytes = Some(64 * 1024);
policy.allow_roots.push("/srv/guest-data".into());
vm.set_sandbox(Some(policy));
```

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
Embedders get `dalvikvm::sandbox_process::SandboxLimits`,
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
