# Install

dalvikvm is one binary. There is no JDK to install, no Android SDK, and no emulator image. Pick the route that fits how you work.

## Download a release

Prebuilt beta binaries for Windows and Linux are on the [GitHub releases page](https://github.com/farhaanaliii/dalvikvm/releases). Download, unpack, and run:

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

You need a Rust toolchain, 1.89 or newer. Nothing else.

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
dalvikvm = { git = "https://github.com/farhaanaliii/dalvikvm" }
```

## On a phone with Termux

The same source build works in Termux, which is how dex-packaged Android build tools get run on the phone itself, with no JVM.

## Check the install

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

Release builds matter for speed. A debug build of an interpreter is many times slower, so always benchmark and run real tools with `--release`. The binary is stripped in the release profile, which is where the roughly 10 MB size comes from.

## Updating

Download routes update by replacing the binary. Source routes update with `git pull` and a rebuild. Library routes update by moving the git dependency revision in `Cargo.lock`. The version printed by `-version` is the version of the VM, and the beta number only moves when a release is cut, not on every commit.

## Uninstalling

Delete the binary. dalvikvm writes nothing outside the working directory your guest program itself writes to, installs no service and registers nothing with the operating system.

## What -version tells you

The banner names the VM version, the target triple it was built for, build date, compiler, profile, author, license and source. That is the first thing to paste into a bug report: it pins exactly which binary misbehaved. A downloaded binary shows its own target and build date, so your lines will differ from the Linux example above in those fields only.

## Choosing a binary

Pick the asset matching your operating system and CPU. Linux x86_64 and arm64 and Windows x86_64 are the release targets proven in CI. On Termux, build from source on the phone; the same release profile applies and the smoke test above is how you prove the phone build works before trusting it with real tools.

## PATH and first command

Put the binary somewhere on your PATH or call it by path. There is no installer state, no registry entry and no config directory, so moving the binary is the whole migration. If `dalvikvm -version` prints the banner and the smali hello prints, install is done.
