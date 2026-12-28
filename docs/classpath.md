# Classpath

Dev classpath forms are below. Beta.3 is narrower: dex files, directories of dex, and jar/apk containers only through `classes.dex`; it does not load `.smali` entries. Entries are separated by `:` on Linux/Termux and `;` on Windows, and dev forms mix freely:

| Entry | What loads |
| --- | --- |
| classes.dex | That dex file |
| Hello.smali | Smali text, assembled in memory |
| tool.jar / app.apk | The .dex and .smali entries inside |
| build/classes/ | A directory of .dex and .smali files |

## The jar rule, plainly

A jar or apk is only a container. The dex and smali entries inside it are what load and run. A normal Java jar full of JVM `.class` files does not run here; that still needs a JVM.

Some tools ship as a jar carrying `classes.dex` plus resource files the tool reads at runtime. That works in one file, because resource lookup finds the resources inside the same jar. A bare `.dex` is code only, so a tool that reads resources needs its resources directory on the classpath next to it.

## Duplicates and order

Classpath entries are consulted in the order you list them. Inside one archive or directory, entries load in sorted name order. If two units define the same class, the first definition encountered wins, so classpath order is how you shadow a class on purpose.

## What does not load

A `.class` or `.java` entry fails by name with usage, instead of being silently ignored. Unsupported smali directives and mnemonics also fail by name.

## Resources, not just code

Tools often read data files at runtime: templates, tables, property files, signing metadata. Resource lookup searches the classpath the same way class lookup does, including inside jar and apk containers. So a tool shipped as one jar carrying `classes.dex` plus its resources just works from that single file.

A bare `.dex` file is code only. If the tool expects resources next to it, put the directory holding them on the classpath as its own entry:

```bash
$ dalvikvm -cp tool.dex:tool-resources/ com.example.Tool
```

The tool's own output comes through unchanged, with resources loading from `tool-resources/`. On Windows the separator is `;` instead of `:`, the usual platform rule.

## Multi-dex and split inputs

Large programs split across `classes.dex`, `classes2.dex` and so on load by listing each file, or by putting the directory or container holding them on the classpath. Classes resolve across all entries as one program; there is no per-file isolation to configure.

## Shadowing on purpose

Because the first definition of a class wins, classpath order is a tool, not just a list. Put a patched copy of one class earlier to override the version inside a tool jar, run, and remove it when done. The rest of the tool is untouched.

## What the classpath is not

It is not a Java classpath. JVM `.class` files, `.java` source and native `.so` or `.dll` libraries do not load. Native methods the guest calls are served by Rust implementations inside dalvikvm itself, never by loading guest native code. That keeps the binary self-contained and the failure mode honest: missing native, named error, no half-loaded library state.

## Order in practice

That determinism matters when a tool jar carries several dex files on dev: classes resolve across all of them as one program, and a shadow copy placed earlier on the classpath wins deliberately, never by filesystem luck.
