<!-- Generated from docs-src/install.md by scripts/render-docs.py. Edit the template, not this file. -->

# Install

dalvikvm is one binary. There is no JDK to install, no
Android SDK, and no emulator image. Pick the route that fits
how you work: download a release binary, build from source,
use it as a Rust library, or build it in Termux on a phone.

> [!IMPORTANT]
> The downloadable release is `0.1.0-beta.3`, a prerelease.
> It runs dex files, directories of dex files, and jar/apk
> containers through the `.dex` entries inside them. Smali
> input, the IR builder, IR structs and the `smali!` macro
> are unreleased dev work; a source build from the dev
> branch has them, the beta.3 download does not.

## One-command install

On Linux, including Termux:

```bash
$ curl -LsSf https://farhaanaliii.github.io/dalvikvm/install.sh | sh
```

On Windows, in PowerShell:

```powershell
PS> irm https://farhaanaliii.github.io/dalvikvm/install.ps1 | iex
```

The installer prints the version it is downloading, verifies
the archive SHA256 before installing anything, puts the binary
in your user bin folder (`~/.local/bin`, or `$PREFIX/bin` in
Termux), adds that folder to `PATH` when it is missing, and
finishes by printing the `-version` banner. Restart the shell
afterwards if it added a `PATH` entry. It downloads the
prebuilt release archive directly; it never compiles from
source, and if no asset matches your platform it fails by name
instead of falling back to a build. There is no macOS asset,
so macOS uses the source build below.

Pin an exact release instead of taking the current one by
setting `DALVIKVM_VERSION` before running the same command,
for example `DALVIKVM_VERSION=0.1.0-beta.3` on Linux or
`$env:DALVIKVM_VERSION = "0.1.0-beta.3"` in PowerShell. A pin
skips the current-release manifest and verifies against the
`.sha256` file published beside that release archive.
`DALVIKVM_INSTALL_DIR` overrides where the binary lands.

## Download a release

Prebuilt beta.3 binaries are on the
[GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases):

| Asset | Platform |
| --- | --- |
| `dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz` | Linux x86_64 |
| `dalvikvm-v0.1.0-beta.3-linux-arm64.tar.gz` | Linux arm64 |
| `dalvikvm-v0.1.0-beta.3-windows-x64.zip` | Windows x86_64 |

Each archive has a matching `.sha256` file beside it, and
contains one folder named after the archive, holding the
binary plus `README.md`, `LICENSE`, `NOTICE` and
`CHANGELOG.md`.
Verify the checksum before running the binary; that is how
you know the download is the file the release published.
On Linux:

```bash
$ sha256sum -c dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz.sha256
dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz: OK
$ tar -xzf dalvikvm-v0.1.0-beta.3-linux-x64.tar.gz
$ ./dalvikvm-v0.1.0-beta.3-linux-x64/dalvikvm -version
dalvikvm 0.1.0-beta.3 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-28, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
```

The banner above is from a Linux x86_64 build. Your binary
prints its own target triple, build date and rustc version
in those fields; the version, author, license and source
lines are the same. If `sha256sum` prints `FAILED` instead
of `OK`, do not run the binary: download it again.

On Windows, in PowerShell, compare the hash against the
`.sha256` file contents, then expand the zip and run the
executable from the extracted folder:

```powershell
PS> (Get-FileHash .\dalvikvm-v0.1.0-beta.3-windows-x64.zip).Hash
PS> Get-Content .\dalvikvm-v0.1.0-beta.3-windows-x64.zip.sha256
PS> Expand-Archive .\dalvikvm-v0.1.0-beta.3-windows-x64.zip
PS> .\dalvikvm-v0.1.0-beta.3-windows-x64\dalvikvm.exe -version
```

The printed hash and the `.sha256` file must agree,
character for character, ignoring letter case. The version
banner has the same shape as the Linux one, with a Windows
target triple. A beta is a prerelease: it is not marked as
the latest stable release, and the known gaps in
[Compatibility](compatibility.md) apply.

## Build from source

You need Git and a Rust toolchain, 1.89 or newer. No JDK or
Android SDK is needed to build dalvikvm itself, and the
test suite is self-contained:

```bash
$ git clone https://github.com/farhaanaliii/dalvikvm
$ cd dalvikvm
$ cargo build --release
```

Cargo prints one `Compiling` line per dependency and a
final `Finished` line with the build time; the exact lines
depend on what is already in your Cargo cache. The compiled
standalone executable is `target/release/dalvikvm`
(`dalvikvm.exe` on Windows). Check it the same way:

```bash
$ ./target/release/dalvikvm -version
dalvikvm 0.1.0-beta.3 (independent Dalvik VM in Rust)
Target: x86_64-unknown-linux-gnu
Built: 2026-12-28, rustc 1.98.1 (48a229cea 2026-09-01), release
Author: Farhan Ali
License: GPL-3.0-only
Source: https://github.com/farhaanaliii/dalvikvm
Not affiliated with Google or Android. ART-compatible command line.
```

A plain clone builds the default branch. The dev front
doors this site describes (smali, IR builder, structs,
macro, raw opcode) are on the dev branch at the revision
pinned in the library section below; check out that branch
or revision before building if you want them, and expect
the version banner to still say `0.1.0-beta.3`, because the
beta number only moves when a release is cut.

Release builds matter for speed. A debug build of an
interpreter is many times slower, so always benchmark and
run real tools with `--release`. The dev binary is stripped
in the release profile and measured about 10.2 MB on Linux
x86_64; beta.3 assets differ by platform.

## Use it as a Rust library

Add it as a git dependency and execute dex from your own
program. It is not a crates.io release, and `rev` pins the
exact dev commit this site describes:

```toml
[dependencies]
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm", rev = "ca4954a62a365b89eff3e0ed92c8d8b07802c031" }
```

Your crate also needs edition 2024 support, which means a
Rust toolchain of 1.89 or newer, the same floor as building
the binary. The [embedding guide](embedding.md) shows the
smallest complete program, and [Examples](examples.md)
walks through the runnable examples in the repository.
The beta.3 release as a library exposes dex parsing, the `Vm` and the
interpreter; the `ir` module, builder and `smali!` macro
are dev-only, so code using them needs the pinned dev
revision, not the beta.3 tag.

## On a phone with Termux

No prebuilt Termux package is published. Build from source
in Termux:

```bash
$ pkg update && pkg install -y git rust
$ git clone https://github.com/farhaanaliii/dalvikvm
$ cd dalvikvm
$ cargo build --release
$ ./target/release/dalvikvm -version
```

Package manager lines vary by mirror and by what is already
installed, which is why this block is instructions rather
than a transcript. The version banner shows an Android
target triple, and the same release profile applies: prove
the phone build with the smoke test below before trusting
it with real tools. Dex-packaged tools then run on the
phone itself, which is how the Termux benchmark numbers in
the repository README were produced.

## Check the install

The version banner proves the binary starts. A guest
program proves the interpreter works. On a dev build, save
this as `Hello.smali` in the current directory:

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

Then run it:

```bash
$ dalvikvm -cp Hello.smali Hello
hello from smali
```

The beta.3 release does not load `.smali` files, so on beta.3 use a dex
you already have instead. The repository ships one, and a
source clone can run it directly:

```bash
$ ./target/release/dalvikvm -cp tests/fixtures/ir/Hello.dex Hello
hello
```

If that prints, the binary, the loader and the interpreter
are all working. That is the whole smoke test. There is no
daemon to start, no cache directory to warm and no config
file to write before first use.

## PATH and first command

Put the binary in a folder that is already on your `PATH`
(`~/.local/bin` on Linux, a folder listed in the Windows
`PATH` environment variable, or `$PREFIX/bin` in Termux),
or call it by path, such as `./dalvikvm` or
`.\dalvikvm.exe`. Until it is on `PATH`, the bare
`dalvikvm` command will not be found, so use the path form.
The one-command installer leaves no state beyond the binary
and the `PATH` entry it added; there is no registry entry and
no config directory, so moving the binary is the whole
migration. If `dalvikvm -version` prints the banner and the
smoke test above prints, install is done.

## Which route should you pick

| You are | Pick |
| --- | --- |
| Trying it out | Download a release binary |
| On Windows or Linux without Rust | Download a release binary |
| Embedding dex execution in Rust | Git dependency, see [Embedding in Rust](embedding.md) |
| Hacking on the VM itself | Build from source, release profile |
| Using smali, builder or macro front doors | Source build or git dependency at the pinned dev revision |
| On a phone | Termux source build |

## Choosing a binary

Pick the asset matching your operating system and CPU.
Release assets are Linux x86_64, Linux arm64 and Windows
x86_64. There is no macOS release asset; on macOS, build
from source. CI also builds Windows and Linux arm64; that
is build proof, not a promise every workload behaves
identically on every platform. If the binary refuses to
start with an exec-format error, you downloaded the wrong
architecture; if it starts and `-version` prints, the
architecture is right.

## What -version tells you

The banner names the VM version, the target triple it was
built for, the build date, the compiler, the profile, the
author, the license and the source. That is the first thing
to paste into a bug report: it pins exactly which binary
misbehaved. `-version`, `--version` and `-showversion`
print the same banner; `-showversion` then runs the class
you named, the other two exit after printing. Programs
running inside the VM see a different, deliberate identity:
`java.vm.name` is `Dalvik` and `java.vm.version` is
`2.1.0`, kept so programs that branch on them keep working,
while the vendor properties name Farhan Ali.

## Updating

Download routes update by replacing the binary: run the
one-command installer again, or download the new archive,
verify its checksum, unpack over the old folder or beside it,
and re-run the smoke test. Source
routes update with `git pull` and a rebuild. Library routes
update by changing `rev` in `Cargo.toml`, then running
`cargo update -p dalvikvm` so `Cargo.lock` follows. Treat a
revision bump like any dependency upgrade: run your guest
workloads and watch for named unimplemented natives. The
version printed by `-version` is the version of the VM, and
the beta number only moves when a release is cut, not on
every commit, so two dev builds can print the same banner
version with different build dates.

## Uninstalling

Delete the binary from your user bin folder, remove the
`PATH` entry if the installer added one and nothing else uses
that folder, and delete any archive or `Hello.smali` you
created. For a source build, delete the clone or run
`cargo clean` inside it. For the library, remove the
dependency from `Cargo.toml`. dalvikvm installs no service
and registers nothing with the operating system; guest
programs may have written their own files, and those are
theirs to clean up.

## Install problems

| Symptom | Likely cause |
| --- | --- |
| `dalvikvm: command not found` | The binary is not on `PATH`; call it by path or move it |
| Checksum `FAILED` | Corrupt or wrong download; fetch the archive and `.sha256` again |
| Exec format error | Wrong CPU architecture asset for this machine |
| `cargo build` fails on edition | Rust older than 1.89; update the toolchain |
| Banner prints, guest fails by name | Install is fine; that is coverage, see [Compatibility](compatibility.md) |
| Smali file rejected on beta.3 | Expected; smali input is dev-only, use a dex or a dev build |

Next: [First run](first-run.md) runs real programs and
covers the full command line.
