# First run

You need one dex file and the name of a class with a `main(String[])` method. Dex is Android's bytecode format. The downloadable beta.3 loads dex and `classes.dex` inside jar/apk containers; smali files below need a dev build.

```bash
$ dalvikvm -cp classes.dex com.example.Main
hello from dex  (expected: whatever your main prints)
```

The `-cp` argument is the classpath: where code and resources load from. Everything after the class name is passed to your program as arguments, exactly like a normal command line tool.

## Run smali text directly

No dex file yet? Smali source runs as-is. Save this as `Hello.smali`:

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

## Run a real tool

Dex-packaged developer tools run the same way, when you supply the tool dex/jar and its inputs. D8 dexing class files, and ECJ compiling Java source:

```bash
$ dalvikvm -cp d8.dex com.android.tools.r8.D8 --output ./build/ build/classes/
(no output on success; writes build/classes.dex, exit 0)
$ dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main -version
ECJ version output (exact text depends on your ECJ build)
```

## When something is missing

Coverage is partial, and the VM is honest about it. An unimplemented native throws an error naming the exact class, method and signature. It never returns a fake success. That error is the bug report: a small repro against it is exactly what fixes coverage.

## Arguments and exit codes

Everything after the class name belongs to your program:

```bash
$ dalvikvm -cp tool.dex com.example.Tool --input in.txt --verbose
(expected: your tool's own output; exit code is the guest's System.exit code)
```

The guest sees `--input`, `in.txt` and `--verbose` in its `String[]` args. If the guest calls `System.exit(n)`, dalvikvm exits with that code, so shell scripts and CI steps can branch on it exactly like they would with any other command line tool. An uncaught guest exception prints the guest stack trace and exits non-zero. Argument and load errors also exit non-zero with usage or a named error; `-help`, `-version` and a guest `System.exit(0)` exit 0.

## Reading files and writing output

Guest code reads and writes real files through the normal Java file APIs, relative to the directory you launched dalvikvm from. That is what makes dex-packaged build tools practical: D8 reads class files from disk and writes dex to disk, ECJ reads Java source and writes class files, apksigner reads an APK and writes a signed APK. None of that needs Android underneath.

## A bigger example: compile Java with ECJ, dex it with D8

```bash
$ dalvikvm -cp ecj.jar org.eclipse.jdt.internal.compiler.batch.Main \
    -d build/classes src/com/example/Main.java
(no output on success; writes build/classes/com/example/Main.class, exit 0)
$ dalvikvm -cp d8.dex com.android.tools.r8.D8 \
    --output build/ build/classes/com/example/Main.class
(no output on success; writes build/classes.dex, exit 0)
$ dalvikvm -cp build/classes.dex com.example.Main
(expected: your program's output)
```

Three steps, no JDK, no Android SDK. Each tool runs as a plain dex program on the same interpreter, and the output of one is the input of the next. This pipeline is part of the frozen gate the project runs before releases: the ECJ and D8 outputs must stay byte-identical to the recorded reference outputs.

## Common first-run errors

| Error shape | What it means |
| --- | --- |
| Class not found, named | The class is not on the classpath, or the name is wrong. Names are dotted, like com.example.Main. |
| UnsatisfiedLinkError, named | The guest called a native method the class library does not implement yet. The name in the error is the exact missing method. |
| Usage error for .class entry | A JVM class file was put on the classpath. Dex it first, or use a jar that carries dex. |
| File not found from guest code | The guest looked for a resource or file that is not where it expected. Check the working directory and classpath resources. |

None of these are silent. Every failure names what was missing, which is deliberate: a wrong answer you can see beats a fake success you cannot.

## Reading the output

Everything the guest prints goes to your stdout and stderr unchanged. dalvikvm adds no banner, no prompt and no wrapper text around a normal run, which is why the examples show the guest line directly under the command. Tools that succeed silently, like D8 and ECJ compiling, really do print nothing; success is the output file plus exit code 0. Where a command depends on your files, the block labels the line as expected instead of inventing a result.

## Help

`dalvikvm -help` prints the full option list and exits 0: classpath forms, system properties, heap and stack sizes, verbose tags, profile counters, unimplemented-native reporting, `--max-steps` instruction budget and parse threads, plus Android launcher options accepted for script compatibility. Options asking for something the VM does not do print a one-line `dalvikvm: notice:` and the program still runs. There is no `-jar` option; put the archive on `-cp` and name the class.
