# Install

dalvikvm is one binary. There is no JDK to install, no Android SDK, and no emulator image. Pick the route that fits how you work.

## Download a release

Prebuilt beta.3 binaries are `dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz`, `dalvikvm-v0.1.0-beta.3-linux-arm64.tar.gz` and `dalvikvm-v0.1.0-beta.3-windows-x64.zip`, each with a matching `.sha256` file, on the [GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases). Verify the checksum, unpack, and run. On Linux:

```bash
$ sha256sum -c dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz.sha256
dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz: OK
$ tar -xzf dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz
(no output)
```

On Windows PowerShell, compare the hash with the `.sha256` file, expand the zip, and run the `.exe`:

```powershell
PS> (Get-FileHash .\dalvikvm-v0.1.0-beta.3-windows-x64.zip).Hash
(expected: the hash printed in the matching .sha256 file)
PS> Expand-Archive .\dalvikvm-v0.1.0-beta.3-windows-x64.zip
(no output)
PS> .\dalvikvm.exe -version
(expected: the version banner, with a Windows target triple)
```

```bash
$ ./dalvikvm -version
dalvikvm 0.1.0-beta.3 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-28, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
```

## Build from source

You need Git and a Rust toolchain, 1.89 or newer. No JDK or Android SDK is needed to build dalvikvm itself.

```bash
$ git clone https://github.com/farhaanaliii/dalvikvm
Cloning into 'dalvikvm'... (output varies)
$ cd dalvikvm
(no output)
$ cargo build --release
   Compiling dalvikvm v0.1.0-beta.3
    Finished `release` profile [optimized] target(s)
$ ./target/release/dalvikvm -version
dalvikvm 0.1.0-beta.3 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-28, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
```

## Use it as a Rust library

Add it as a git dependency and execute dex from your own program. The [embedding guide](embedding.md) shows the smallest program.

```toml
[dependencies]
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm", rev = "ca4954a62a365b89eff3e0ed92c8d8b07802c031" }
```

## On a phone with Termux

No prebuilt Termux package is published. Build from source in Termux:

```bash
$ pkg update && pkg install -y git rust
(expected: package manager output; exact lines vary)
$ git clone https://github.com/farhaanaliii/dalvikvm
Cloning into 'dalvikvm'... (output varies)
$ cd dalvikvm && cargo build --release
   Compiling dalvikvm v0.1.0-beta.3
    Finished `release` profile [optimized] target(s)
$ ./target/release/dalvikvm -version
(expected: the version banner, with an Android/Termux target triple)
```

## Check the install

First create `Hello.smali` in the current directory. This smali smoke test needs a dev build; beta.3 does not load `.smali` files, so on beta.3 use `-version` plus a dex you already have.

```bash
$ cat > Hello.smali <<'EOF'
.class public LHello;
.super Ljava/lang/Object;
.method public static main([Ljava/lang/String;)V
    .registers 2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello from smali"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method
EOF
(no output)
```


```bash
$ dalvikvm -version
dalvikvm 0.1.0-beta.3 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-28, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
$ dalvikvm -cp Hello.smali Hello
hello from smali
```

If the second command prints, the binary, the smali frontend and the interpreter are all working. That is the whole smoke test. There is no daemon to start, no cache directory to warm and no config file to write before first use.

## Which route should you pick

| You are | Pick |
| --- | --- |
| Trying it out | Download a release binary |
| On Windows or Linux without Rust | Download a release binary |
| Embedding dex execution in Rust | Git dependency, see Embedding in Rust |
| Hacking on the VM itself | Build from source, release profile |
| On a phone | Termux source build |

Release builds matter for speed. A debug build of an interpreter is many times slower, so always benchmark and run real tools with `--release`. The dev binary is stripped in the release profile and measured about 10.2 MB on Linux x86_64; beta.3 assets differ by platform.

## Updating

Download routes update by replacing the binary. Source routes update with `git pull` and a rebuild. Library routes update by changing `rev` in `Cargo.toml`, then running `cargo update -p dalvikvm` so `Cargo.lock` follows. The version printed by `-version` is the version of the VM, and the beta number only moves when a release is cut, not on every commit.

## Uninstalling

Delete the binary and any archive or `Hello.smali` you created. For a source build, delete the clone or run `cargo clean` inside it. For the library, remove the dependency from `Cargo.toml`. dalvikvm installs no service and registers nothing with the operating system; guest programs may have written their own files.

## What -version tells you

The banner names the VM version, the target triple it was built for, build date, compiler, profile, author, license and source. That is the first thing to paste into a bug report: it pins exactly which binary misbehaved. A downloaded binary shows its own target and build date, so your lines will differ from the Linux example above in those fields only.

## Choosing a binary

Pick the asset matching your operating system and CPU. Release assets are Linux x86_64, Linux arm64 and Windows x86_64. CI also builds Windows and Linux arm64; that is build proof, not a promise every workload behaves identically. On Termux, build from source on the phone; the same release profile applies and the smoke test above is how you prove the phone build works before trusting it with real tools.

## PATH and first command

Put the binary somewhere on your `PATH` (`~/.local/bin` on Linux, a folder on the Windows `PATH` environment variable, or `$PREFIX/bin` in Termux), or call it by path such as `./dalvikvm` or `.\dalvikvm.exe`. There is no installer state, no registry entry and no config directory, so moving the binary is the whole migration. If `dalvikvm -version` prints the banner and the smali hello prints, install is done.
