<!-- Generated from docs-src/first-run.md by scripts/render-docs.py. Edit the template, not this file. -->

# First run

You need one dex file and the name of a class with a
`public static void main(String[] args)` method. Dex is
Android's bytecode format. The downloadable beta.3 loads
dex files, directories of dex files, and jar/apk containers
through the `.dex` entries inside them; the smali examples
below need a dev build.

```bash
$ ./target/release/dalvikvm -cp tests/fixtures/ir/Hello.dex Hello
hello
```

That dex ships in the repository. With your own program the
shape is `dalvikvm -cp classes.dex com.example.Main`: `-cp`
is the classpath, where code and resources load from, the
class name is dotted (`com.example.Main`) or a descriptor
(`Lcom/example/Main;`), and everything after the class name
is passed to your program as arguments, exactly like a
normal command line tool. There is no `-jar` option, same
as the original Android command: put the archive on `-cp`
and name the class.

## Run smali text directly

No dex file yet? On dev, smali source runs as-is. Save this
as `Hello.smali`:

```smali
.class public LHello;
.super Ljava/lang/Object;

.method public static main([Ljava/lang/String;)V
    .registers 2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello from smali"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
```

```bash
$ dalvikvm -cp Hello.smali Hello
hello from smali
```

Smali is a minimal frontend slice, not the full language:
unsupported directives and mnemonics fail by name, with the
line number, instead of pretending to run. Try/catch ranges,
annotations, parameter names, payloads and debug info
(`.line`, `.local`, `.prologue`, `.epilogue`) lower into the
same IR as dex. One file may define several classes in
sequence, a local extension beyond standard
one-class-per-file smali; a duplicate class inside one file
fails by name. The class argument is still a class name,
never a file: `dalvikvm -cp Hello.smali Hello.smali` fails
by name with usage.

## Arguments, properties and exit codes

Everything after the class name belongs to your program,
even if it starts with a dash. A guest that prints its
argument count and first argument shows the rule directly:

```bash
$ dalvikvm -cp Args.smali Args --input in.txt --verbose
3
--input
```

The guest sees `--input`, `in.txt` and `--verbose` in its
`String[] args`; dalvikvm does not eat `--verbose` because
option parsing stops at the class name. `--` stops option
parsing explicitly, for class names that would otherwise
look like options.

System properties are set before the class name with `-D`
and read by the guest through `System.getProperty`:

```bash
$ dalvikvm -Dcustom.property=value -cp Prop.smali Prop
value
```

That guest prints the property, then calls
`System.exit(7)`. dalvikvm exits with that code, so shell
scripts and CI steps can branch on it exactly like any
other command line tool; it also notes the exit call on
stderr, with the guest frame that made it. `-D<name>` with
no `=` sets the property to `true`; `-D` with no name is an
error.

Exit codes, plainly:

| Outcome | Exit code |
| --- | --- |
| Guest `main` returns, or `System.exit(0)` | 0 |
| Guest `System.exit(n)` | n |
| Uncaught guest exception | 1, with guest stack trace and fault report |
| Argument, load or classpath error | 1, with a named error and usage where relevant |
| `-help`, `-version` | 0 |

Everything the guest prints goes to your stdout and stderr
unchanged. dalvikvm adds no banner, no prompt and no
wrapper text around a normal run, which is why the examples
show the guest line directly under the command. Tools that
succeed silently really do print nothing; success is the
output file plus exit code 0.

## Reading files and writing output

Guest code reads and writes real files through the normal
Java file APIs, relative to the directory you launched
dalvikvm from. That is what makes dex-packaged build tools
practical: D8 reads class files from disk and writes dex to
disk, ECJ reads Java source and writes class files,
apksigner reads an APK and writes a signed APK. None of
that needs Android underneath. It also means the guest runs
with your privileges: there is no sandbox between guest
code and your files, so treat an untrusted dex like an
untrusted program.

## Run a real tool

Dex-packaged developer tools run the same way, when you
supply the tool dex or jar and its inputs. D8 dexing class
files:

```bash
$ dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
```

D8 prints nothing on success; it writes `build/classes.dex`
and exits 0. R8 shrinking and optimizing, and apksigner
signing, are the same shape:

```bash
$ dalvikvm -cp r8.dex com.android.tools.r8.R8 --lib android.jar --pg-conf rules.pro --output ./build/ build/classes/
$ dalvikvm -cp apksigner.dex com.android.apksigner.ApkSignerTool sign --key debug.pk8 --cert debug.x509.pem app.apk
```

Those two are instructions, not transcripts: their output
is the tool's own, on your inputs. ECJ runs from `ecj.jar`,
a jar container holding `classes.dex` plus the parser
tables and message bundles ECJ reads as classpath
resources, so one file carries code and resources together.
A bare `ecj.dex` needs its resources directory beside it on
the classpath. The container rules are in
[Classpath](classpath.md), and the proven tool versions are
in [Compatibility](compatibility.md).

## A bigger example: compile, dex, run

```bash
$ dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -d build/classes src/com/example/Main.java
$ dalvikvm -cp d8.dex com.android.tools.r8.D8 --output build/ build/classes/com/example/Main.class
$ dalvikvm -cp build/classes.dex com.example.Main
```

ECJ writes `build/classes/com/example/Main.class` and D8
writes `build/classes.dex`; both print nothing on success
and exit 0, and the last command prints whatever your
program prints. Three steps, no JDK, no Android SDK. Each
tool runs as a plain dex program on the same interpreter,
and the output of one is the input of the next. This
pipeline is part of the frozen gate the project runs before
releases: the ECJ and D8 outputs must stay byte-identical
to the recorded reference outputs.

## The command line in full

```text
dalvikvm [options] class [argument ...]
```

`dalvikvm -help` (also `--help`, `-h`) prints this same
reference from the binary itself and exits 0. The command
line matches the original Android `dalvikvm` command where
scripts depend on it, and says so plainly where it does not.

### Options that do something

| Option | What it does |
| --- | --- |
| `-cp <path>`, `-classpath <path>` | Classpath entries separated by `:` (`;` on Windows). Default is `classes.dex`. See [Classpath](classpath.md). |
| `-Xbootclasspath:<path>` | Extra dex (and smali on dev) loaded before the classpath, same entry rules and shared loading caps. |
| `-D<name>=<value>` | Set a system property. `-D<name>` alone sets it to `true`. |
| `-Xmx<size>` | Heap limit, for example `-Xmx512m`. |
| `-Xms<size>` | Initial heap size. Parsed and validated, currently advisory. |
| `-Xss<size>` | Stack size, mapped to a call-depth limit (size in KiB, minimum depth 100). |
| `-verbose:<tags>` | Comma-separated tags. Only `class` is wired up (loading and invoke tracing). Other accepted tags print a notice and produce no output. Unknown or empty tags error. |
| `-verbose` | Same as `-verbose:class,gc,jit,jni`. |
| `-showversion` | Print the version banner, then run the class. |
| `-version`, `--version` | Print version, target, build, author, license and source, then exit. |
| `-help`, `--help`, `-h` | Print help and exit. |
| `--` | Stop option parsing; the next argument is the class. |

Sizes are a number with an optional `k`, `m` or `g` suffix
(`-Xmx512m`, `-Xmx1048576`). `-Xms` and `-Xmx` values must
be a multiple of 1024, like the original; anything else is
an error, never silently ignored. With no class, it prints
`Class name required` and exits 1. Unknown options, a
missing or empty `-cp` value, an empty
`-Xbootclasspath:` value, a `-D` with no property name, a
bad heap size, and an unknown or empty `-verbose:` tag are
errors too:

```text
$ dalvikvm --nonsense
Unknown argument: --nonsense
Usage: dalvikvm [options] class [argument ...]
```

That error goes to stderr and the exit code is 1. A typo
fails loudly instead of running with different settings
than asked.

### dalvikvm's own options

These use the long `--` form so they can never collide with
an original single-dash option:

| Option | What it does |
| --- | --- |
| `--profile` | Print runtime profile counters on exit: instructions, invocations, inline-cache hits and misses, dex and native calls, top opcodes and native methods. Same as `DALVIKVM_PROFILE=1`. |
| `--report-unimplemented` | Report each unimplemented native method as it is first hit, plus a counted summary on exit. Same as `DALVIKVM_REPORT_UNIMPLEMENTED=1`. |
| `--max-steps=<n>` | Abort guest execution after roughly `n` interpreter steps, checked every 1024 backward branches or invokes. Default is unlimited. For untrusted dex that might loop forever. |
| `--threads <n>`, `--threads=<n>` | Worker threads for parsing class definitions in large dex files (512 or more classes; smaller dex always parses sequentially). `n` is 1 to 64, honored exactly; 1 is fully sequential. Default is OS cores capped at 4. |

`DALVIKVM_THREADS=<n>` sets the parse worker count when
`--threads` is absent, and `--threads` wins over it.
Invalid values fail before execution, never silently. More
threads use more CPU and can cut load wall time on large
dex; memory stays roughly flat, and class order and errors
are identical at every count. If the OS refuses a worker
spawn under resource pressure, that share parses
sequentially instead of failing.

The `DALVIKVM_PROFILE` and `DALVIKVM_REPORT_UNIMPLEMENTED`
environment toggles parse boolean values: unset, `0`,
`false`, `no` and `off` are off; `1`, `true`, or a bare
empty value are on. Two debug toggles follow the same rule:
`DALVIKVM_PRINT_EX` prints guest exceptions as they
propagate, and `DALVIKVM_DEBUG_NPE` prints diagnostics for
null-pointer failures.

The step budget in action, on a guest that loops forever:

```bash
$ dalvikvm --max-steps=100000 -cp Loop.smali Loop
dalvikvm: execution budget exceeded: 100352 steps over a limit of 100000
```

The count overshoots the limit because the check runs every
1024 backward branches or invokes, not on every instruction.
The exit code is 1. A budget bounds time, not access: guest
code still uses the host file and network surface, so it is
not a security sandbox.

### Verbose and notices

`-verbose:class` traces loading and invokes on stderr,
while guest output stays on stdout:

```bash
$ dalvikvm -verbose:class -cp Args.smali Args x
[Loaded smali: Args.smali]
[Loaded DEX: 1 classes]
[Invoke 1 LArgs;.main]
1
x
```

The other accepted tags (`gc`, `jit`, `jni`, `collector`,
`compiler`, `deopt`, `dex`, `heap`, `interpreter`, `jdwp`,
`monitor`, `oat`, `profiler`, `signals`, `startup`,
`threads`, `verifier`) print a one-line notice that they
are not implemented here, and produce no output of their
own:

```bash
$ dalvikvm -verbose:gc -cp Args.smali Args hello
dalvikvm: notice: -verbose:gc accepted, but gc logging is not implemented in this VM; no gc output will be produced
1
hello
```

Android launch scripts pass options for a JIT, oat files
and agents. This VM is an interpreter with none of those,
so a long list is accepted instead of breaking the script:
`-Xint`, `-Xzygote`, `-ea`, `-da`, `-esa`, `-dsa`, `-Xrs`,
`-Xnoquithandler`, `-Xcheckdexsum`,
`-Xno-dex-file-fallback`, `-Xrelocate`, `-Xnorelocate`,
`-Xdex2oat`, `-Xno-dex2oat`, `-Ximage-dex2oat`,
`-Xnoimage-dex2oat`, `-Xno-image-dex2oat`,
`-Xmethod-trace`, and anything starting with `-XX:`,
`-Xgc:`, `-Xcheck:`, `-Xverify:`, `-Xdexopt:`,
`-Xjniopts:`, `-Xusejit:`, `-Xjit`, `-Xcompiler:`,
`-Xcompiler-option`, `-Ximage:`,
`-Ximage-compiler-option`, `-Xpatchoat:`, `-Xplugin:`,
`-Xexperimental:`, `-Xprofile:`, `-Xmethod-trace-file:`,
`-Xmethod-trace-file-size:`, `-Xps-`,
`-Xstacktracefile:`, `-Xjnitrace:`,
`-Xbootclasspath-locations:`, `-Xrunjdwp:`, `-agentlib:`,
`-agentpath:` or `-javaagent:`.

Options that already match this VM (interpreter-only, no
oat files, assertions off, dex checksum always verified)
are silent. Options that request something this VM does not
do (assertions on with `-ea`/`-esa`, agents, JDWP, bytecode
verification, JNI tracing, method tracing, GC tuning,
`-XX:` tuning) print a one-line `dalvikvm: notice:` naming
what will not happen, and the program still runs:

```bash
$ dalvikvm -ea -cp Args.smali Args hello
dalvikvm: notice: assertions are not enabled in this VM; -ea/-esa accepted with no effect
1
hello
```

Nothing semantic is dropped silently.

## When something is missing

Coverage is partial, and the VM is honest about it. An
unimplemented native throws `UnsatisfiedLinkError` naming
the exact class, method and signature. It never returns a
fake success. That error is the bug report: a small repro
against it is exactly what fixes coverage. Run with
`--report-unimplemented` to collect every missing native a
program hits, counted, instead of stopping at the first.

An uncaught guest exception prints the guest stack trace
plus a fault report with the faulting instruction,
registers and dalvik stack, and exits 1:

```bash
$ dalvikvm -cp Boom.smali Boom
Exception in thread "main" java.lang.RuntimeException: boom from guest
	at Boom.main(Boom.java) [pc 2]

--- dalvikvm fault report ---
fault at Boom.main([Ljava/lang/String;)V (pc 3)
    throw v0
  registers:
    v 0 = 0x000001f6 [Instance: java.lang.RuntimeException]
    v 1 = 0x000001f7 [String: "boom from guest"]
    v 2 = 0x00000000 (null / 0)
    v 3 = 0x00000000 (null / 0)
  dalvik stack:
	at Boom.main(Boom.java) [pc 3]
```

Register values are heap ids and will differ between runs
and programs; the exception type, message and frames are
the stable part.

## Common first-run errors

| Error shape | What it means |
| --- | --- |
| `Class name required` | No class argument; options alone do not run anything |
| `Class 'Nope' does not contain public static void main(String[] args)` | The named class is not loaded, or has no such `main`; check the classpath and the dotted name |
| `Classpath entry not found: 'nope.dex'` | The `-cp` path does not exist, relative to your working directory |
| `Unsupported classpath entry 'Foo.class': ...` | A JVM class file was put on the classpath; dex it first, or use a container carrying dex |
| `No .dex or .smali files found inside archive` | The jar/apk carries no loadable entries; a normal `.class` jar lands here |
| `UnsatisfiedLinkError`, named | The guest called a native the class library does not implement yet; the name is the exact missing method |
| File not found from guest code | The guest looked for a resource or file that is not where it expected; check the working directory and classpath resources |

None of these are silent. Every failure names what was
missing, which is deliberate: a wrong answer you can see
beats a fake success you cannot.

Next: [Classpath](classpath.md) for entry forms, order,
duplicates and resources.
