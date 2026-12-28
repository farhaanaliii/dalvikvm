<!-- Generated from docs-src/classpath.md by scripts/render-docs.py. Edit the template, not this file. -->

# Classpath

The classpath is where code and resources load from. It is
one `-cp` value holding entries separated by `:` on Linux
and Termux, `;` on Windows, the usual platform rule. With
no `-cp` at all, the classpath defaults to `classes.dex`
in the working directory. `-classpath` is the long spelling
of the same option, and `-Xbootclasspath:<path>` adds
entries that load before the classpath, under the same
entry rules.

## Entry forms

On dev, these forms mix freely in one classpath:

| Entry | What loads |
| --- | --- |
| `classes.dex` | That dex file |
| `Hello.smali` | Smali text, assembled in memory (dev only) |
| `tool.jar` / `app.apk` | The `.dex` and `.smali` entries inside, at any path in the archive |
| `build/classes/` | The top-level `.dex` and `.smali` files in that directory |

The beta.3 release is narrower in exactly one way: there is no smali
input. A beta.3 classpath is dex files, directories of dex
files, and jar/apk containers contributing their `.dex`
entries. Everything else on this page, order, duplicates,
resources and caps, works the same unless a beta.3 note
says otherwise.

```bash
$ dalvikvm -cp Hello.smali Hello
hello from smali
$ dalvikvm -cp tests/fixtures/ir/Hello.dex Hello
hello
```

The first command needs a dev build; the second runs on
beta.3 and dev alike, on a dex that ships in the
repository.

## The jar rule, plainly

A jar or apk is only a container. The dex and smali entries
inside it are what load and run. A normal Java jar full of
JVM `.class` files does not run here; that still needs a
JVM. Putting one on the classpath fails by name instead of
being silently ignored:

```bash
$ dalvikvm -cp empty.jar Foo
dalvikvm: Failed to read classpath entry 'empty.jar': No .dex or .smali files found inside archive 'empty.jar'
```

On beta.3 the same failure reads `No .dex files found
inside archive`, because smali entries are not loadable
there. The exit code is 1 either way.

Some tools ship as a jar carrying `classes.dex` plus
resource files the tool reads at runtime. That works in one
file, because resource lookup finds the resources inside
the same jar. ECJ is the standard example: `ecj.jar`
carries its code as `classes.dex` and its parser tables
and message bundles as resources, and one classpath entry
is enough. A bare `.dex` is code only, resources are
stripped out during dexing, so a tool that reads resources
needs its resources directory on the classpath next to it.
D8 and R8 need no such thing: their main path reads no
classpath resources, so bare `d8.dex` and `r8.dex` are the
normal form.

Archive details that matter:

- Entries load in sorted entry-name order, so load order
  is deterministic and never depends on how the archive was
  packed.
- The extension match is case-insensitive on dev:
  `CLASSES.DEX` and `Hello.SMALI` load. On beta.3 the
  archive match is a plain `.dex` suffix, so name entries
  in lower case there.
- Entries at any path inside the archive load, not only
  the root. A dex under `lib/` in the jar is found.
- Nested archives are ignored. A jar inside a jar
  contributes nothing; unpack it or list it separately.
- An archive with no loadable entries fails by name, as
  above, rather than loading as an empty program.

## Directories

A directory entry loads its top-level `.dex` and `.smali`
files only: no recursion into subdirectories, hidden files
included, extension match case-insensitive, in sorted
file-name order on dev. The beta.3 release's directories load top-level
`.dex` files the same way, except the order is the
filesystem's, not sorted, so do not depend on duplicate
resolution inside a beta.3 directory.

An empty directory loads nothing, and the run then fails
naming the missing main class. That is deliberate: an empty
directory is a legal classpath entry that happens to
contribute no code, and the failure you get is the real
one, the class that is not there.

## Duplicates, order and shadowing

Classpath entries are consulted in the order you list them.
Inside one archive or directory, entries load in sorted
name order. If two loaded units define the same class, the
first definition encountered wins, and the rest are ignored
for that class. Classes resolve across all entries as one
program; there is no per-file isolation to configure.

That makes classpath order a tool, not just a list. Put a
patched copy of one class earlier to override the version
inside a tool jar, run, and remove it when done. The rest
of the tool is untouched. Two copies of a `Hello` class
that print different lines show the rule directly:

```bash
$ dalvikvm -cp a/Hello.smali:b/Hello.smali Hello
from A
$ dalvikvm -cp b/Hello.smali:a/Hello.smali Hello
from B
```

Same files, same class, order decides. That determinism
matters when a tool jar carries several dex files: classes
resolve across all of them as one program, and a shadow
copy placed earlier wins deliberately, never by filesystem
luck. The one exception is inside a single smali file: a
duplicate class defined twice in one file fails by name,
because that is an authoring error, not shadowing.

`-Xbootclasspath:` entries load before the classpath, so a
class there wins over the same class on `-cp`. That is the
same first-definition rule applied across both lists, and
the loading caps below are shared across both, so splitting
input between bootclasspath and classpath cannot dodge
them.

## Multi-dex and split inputs

Large programs split across `classes.dex`,
`classes2.dex` and so on load by listing each file, by
putting the directory holding them on the classpath, or by
putting the container holding them on the classpath. An
apk with `classes.dex` and `classes2.dex` inside loads
both, on beta.3 and dev alike, in sorted entry-name order.
Listing each dex file separately works everywhere and makes
the order explicit:

```bash
$ dalvikvm -cp classes.dex:classes2.dex:classes3.dex com.example.Main
```

That is an instruction, not a transcript: the output is
your program's. On Windows the separator is `;` instead of
`:`, and a path containing the separator character cannot
be expressed in one `-cp` value, the usual platform limit.

## Resources, not just code

Tools often read data files at runtime: templates, tables,
property files, signing metadata. Resource lookup searches
the classpath the same way class lookup does, including
inside jar and apk containers and in directory entries. A
guest that reads `/data.txt` through
`Class.getResourceAsStream` finds it in a resources
directory beside its code:

```bash
$ dalvikvm -cp Res.smali:res Res
resource-bytes
```

and in a jar carrying both the code and the resource:

```bash
$ dalvikvm -cp res.jar Res
resource-bytes
```

The resource file contains `resource-bytes` and a newline;
the guest prints what it read, so the blank line after it
is the file's own newline plus `println`. A bare `.dex`
file is code only, so if a tool expects resources next to
it, put the directory holding them on the classpath as its
own entry:

```bash
$ dalvikvm -cp tool.dex:tool-resources/ com.example.Tool
```

The tool's own output comes through unchanged, with
resources loading from `tool-resources/`. ZIP central
directories of archives are parsed once and cached in
memory, and entry data is shared rather than copied per
read, so repeated resource lookups into a large apk do not
re-read the archive each time.

## What does not load

A `.class` or `.java` classpath entry fails by name with
usage, instead of being silently ignored:

```text
$ dalvikvm -cp Foo.class Foo
Unsupported classpath entry 'Foo.class': expected a .dex or .smali file, an archive containing .dex or .smali entries (.apk, or .jar with classes.dex), or a directory of .dex and .smali files.
Usage: dalvikvm [options] class [argument ...]
```

A `.smali` class argument fails the same way: the class
argument is a class name, not a file. Unsupported smali
directives and mnemonics fail by name with the line number.
A classpath entry that does not exist fails naming the
path:

```bash
$ dalvikvm -cp nope.dex Foo
dalvikvm: Failed to read classpath entry 'nope.dex': Classpath entry not found: 'nope.dex'
```

Malformed dex fails at load time, not inside the
interpreter: the header magic must be DEX 035, 037, 038 or
039, the Adler-32 checksum is verified, and the string,
type, proto, field and method tables are validated up
front. A truncated or forged dex is a load error with a
name, never a panic.

## Loading caps

Caps are policy limits that stop whole inputs being slurped
into memory, not format limits:

| Cap | Limit |
| --- | --- |
| Entries in one archive | 100,000 |
| Loaded dex/smali units, bootclasspath and classpath together | 1,024 |
| Bytes per loaded file or entry | 256 MiB |
| Loaded bytes in total | 512 MiB |

Over-cap inputs fail by name with the path and the limit.
Smali classes also carry a measured materialization charge,
about 0.87 KiB per class, against the same amplification
shape as dex: 32 times the loaded bytes plus 16 MiB,
shared across bootclasspath and classpath so splitting
classes across files cannot dodge it. Over-budget inputs
fail by name with the file or archive entry and the budget.
These caps exist because classpath input is untrusted
input: a small archive must not expand into unbounded
memory before the first instruction runs.

## What the classpath is not

It is not a Java classpath. JVM `.class` files, `.java`
source and native `.so` or `.dll` libraries do not load.
Native methods the guest calls are served by Rust
implementations inside dalvikvm itself, never by loading
guest native code. That keeps the binary self-contained
and the failure mode honest: missing native, named error,
no half-loaded library state. Convert class files to dex
first, for example with D8, or use a JVM.

It is also not a sandbox. Classpath entries are read with
your privileges, and guest code then runs with your
privileges, files and network included. The caps above
bound loading, and `--max-steps` bounds execution time;
neither isolates hostile code. Use an OS sandbox or a
separate process for samples you do not trust.

Next: [Examples](examples.md) for runnable Rust programs,
or [First run](first-run.md) for the full command line.
