use std::env;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::process;
use std::sync::Arc;

use dalvikvm::dex::{auto_parse_threads, DexFile};
use dalvikvm::interp::execute_method;
use dalvikvm::vm::{intern_class_name, split_paths, ArrayData, DalvikObject, Vm};

const USAGE: &str = "Usage: dalvikvm [options] class [argument ...]";

fn version_banner() -> String {
    format!(
        "dalvikvm {} (independent Dalvik VM in Rust)\nTarget: {}\nBuilt: {}, {}, {}\nAuthor: {}\nLicense: {}\nSource: {}\nNot affiliated with Google or Android. ART-compatible command line.",
        env!("CARGO_PKG_VERSION"),
        env!("DALVIKVM_TARGET"),
        env!("DALVIKVM_BUILD_DATE"),
        env!("DALVIKVM_RUSTC"),
        env!("DALVIKVM_PROFILE_NAME"),
        env!("CARGO_PKG_AUTHORS"),
        env!("CARGO_PKG_LICENSE"),
        env!("CARGO_PKG_REPOSITORY")
    )
}

const HELP_TEXT: &str = r#"dalvikvm - run Dalvik dex anywhere, no Android or JDK needed

Usage: dalvikvm [options] class [argument ...]

The class is a dotted name (com.example.Main) or descriptor
(Lcom/example/Main;). Everything after it is passed to main(String[])
unchanged. There is no -jar option; put the dex file on -cp instead.
An .apk, or a .jar packaged with classes.dex inside (how D8/ECJ ship
in some Android toolchains), also works on -cp: the dex inside runs.
A normal Java .jar of JVM .class files does not run.
A .smali file on -cp, in a classpath directory, or inside an
archive runs through the smali frontend (minimal slice: unsupported
directives and mnemonics fail by name). Archive .dex and .smali
entries load in sorted entry-name order; the extension match is
case-insensitive. The class argument itself is still a class name,
not a file.

Options that do something here:
  -cp <path>              classpath: .dex or .smali file, archive
  -classpath <path>       containing .dex or .smali entries (.apk, or
                          .jar with classes.dex), or directory
                          of .dex and .smali files (top level only,
                          loaded in sorted file-name order). Entries
                          are separated by ':' (';' on Windows).
                          Default: classes.dex
  -Xbootclasspath:<path>  extra dex/smali loaded before the classpath
  -D<name>=<value>        set a system property (-D<name> means "true")
  -Xms<size>              initial heap size (parsed, currently advisory)
  -Xmx<size>              heap limit, e.g. -Xmx512m
  -Xss<size>              stack size, mapped to a call-depth limit
                          (size in KiB, minimum depth 100)
  -verbose:<tags>         comma-separated. Only class is wired up
                          (dex loading and invoke tracing). Other
                          accepted tags (gc, jit, jni, collector,
                          compiler, deopt, dex, heap, interpreter,
                          jdwp, monitor, oat, profiler, signals,
                          startup, threads, verifier) print a
                          not-implemented notice. Unknown or
                          empty tags error.
  -verbose                same as -verbose:class,gc,jit,jni
  -showversion            print version, then run the class
  -version, --version     print rich version info and exit:
                          version, target, build, author, license,
                          source
  -help, --help, -h       print this help and exit
  --                      stop option parsing; next argument is the class

Sizes are a number with an optional k, m, or g suffix. -Xms and -Xmx
values must be a multiple of 1024; anything else is an error, not
silently ignored. A missing or empty -cp value, an empty
-Xbootclasspath: value, a -D with no property name, and an unknown
option are errors too.

dalvikvm's own options (long form, so they never collide with the
original single-dash options):
  --profile               print runtime profile counters on exit
                          (same as DALVIKVM_PROFILE=1)
  --report-unimplemented  report unimplemented native methods as they
                          are hit, plus a summary on exit
                          (same as DALVIKVM_REPORT_UNIMPLEMENTED=1)
  --max-steps=<n>         abort guest execution after roughly n
                          interpreter steps (checked every 1024
                          backward branches or invokes). Default is
                          unlimited. For untrusted dex that might
                          loop forever.
  --sandbox               deny guest file, network, process,
                          environment, and unclassified native
                          access. Scoped allows and
                          quotas below each imply --sandbox. A
                          denied call or exceeded quota is a named
                          sandbox trap the guest cannot catch.
                          In-process policy, not OS isolation.
  --sandbox-fuel=<n>      interpreter step quota
  --sandbox-deadline-ms=<n>
                          wall-clock quota in milliseconds
  --sandbox-heap=<size>   heap quota, e.g. 64m
  --sandbox-stack=<n>     call-depth quota
  --sandbox-output=<n>    printed output quota in bytes
  --sandbox-max-file-opens=<n>
  --sandbox-max-socket-opens=<n>
  --sandbox-max-threads=<n>
  --sandbox-max-native-calls=<n>
  --sandbox-allow-root=<path>
                          allow file access under this root
                          (repeatable, symlink-resolved)
  --sandbox-allow-host=<host[:port]>
                          allow network access to this host
                          (repeatable)
  --sandbox-allow-env=<name>
                          allow System.getenv for this name
                          (repeatable)
  --sandbox-allow-native=<class.method>
                          allow one native identity, or a whole
                          class with class.* (repeatable)
  --sandbox-stats         print sandbox counters on exit
  --sandbox-isolate       run the guest in a disposable worker
                          process under a broker: OS limits,
                          scrubbed environment, empty working
                          directory, closed stdin, broker output
                          cap and deadline kill, in-process policy
                          still enforced inside the worker.
                          Linux adds Landlock path/TCP rules, a
                          seccomp syscall allowlist, and user/
                          mount/net/pid/uts/ipc namespaces where
                          the host permits them, each named in
                          the --sandbox-stats isolation line.
                          macOS gets the Unix-basic worker only.
                          Windows gets a Job Object worker: one
                          active process, CPU and committed-memory
                          limits, kill on broker death; file and
                          network restriction there is the
                          in-process policy only, named in the
                          isolation line. Implies --sandbox.
                          Other platforms fail by name.
  --sandbox-limit-memory=<size>
                          worker memory limit (default 2g;
                          address space on Unix, committed
                          memory in the Windows job)
  --sandbox-limit-cpu-seconds=<n>
                          worker CPU limit (default 120)
  --sandbox-limit-file-size=<size>
                          worker per-file size limit (default 64m;
                          unavailable on Windows, named there)
  --sandbox-limit-open-files=<n>
                          worker open-file limit (default 256;
                          unavailable on Windows, named there)
                          Each limit flag implies --sandbox-isolate.
  --threads <n>           worker threads for parsing class
  --threads=<n>           definitions in large dex files (512 or
                          more classes; smaller dex parses
                          sequentially). n is 1 to 64, honored
                          exactly; 1 is fully sequential.
                          Default: OS cores capped at 4.
                          DALVIKVM_THREADS=<n> sets the same
                          value; --threads wins. A refused
                          worker spawn parses sequentially.

Accepted and ignored, so Android launch scripts keep working.
Options matching this VM (interpreter-only, no oat, assertions
off, dex checksum always verified) are silent. Options asking
for something it does not do (assertions on, agents, JDWP,
verification, JNI or method tracing, GC tuning) print a
one-line notice and the program still runs:
  -Xint, -Xzygote, -ea, -da, -esa, -dsa, -Xrs, -Xnoquithandler,
  -Xcheckdexsum, -Xno-dex-file-fallback, -Xrelocate, -Xnorelocate,
  -Xdex2oat, -Xno-dex2oat, -Ximage-dex2oat,
  -Xnoimage-dex2oat, -Xno-image-dex2oat, -Xmethod-trace, and
  anything starting with -XX:, -Xgc:, -Xcheck:,
  -Xverify:, -Xdexopt:, -Xjniopts:, -Xusejit:, -Xjit, -Xcompiler:,
  -Xcompiler-option, -Ximage:, -Ximage-compiler-option, -Xpatchoat:,
  -Xplugin:, -Xexperimental:, -Xprofile:, -Xmethod-trace-file:,
  -Xmethod-trace-file-size:, -Xps-, -Xstacktracefile:, -Xjnitrace:,
  -Xbootclasspath-locations:, -Xrunjdwp:, -agentlib:, -agentpath:,
  -javaagent:

Examples:
  dalvikvm -cp classes.dex com.example.Main arg1 arg2
  dalvikvm -Xmx512m -Dcustom.property=value -cp app.apk com.example.Main
  dalvikvm --profile -cp classes.dex com.example.Main

Not affiliated with Google or Android. See --version for author,
license, and source."#;

fn cli_error(message: &str) -> ! {
    eprintln!("{}", message);
    eprintln!("{}", USAGE);
    process::exit(1);
}

// Process-sandbox worker state: the broker IPC stream, set once after the
// handshake. finish() reports the result frame before returning
// the exit code, so every worker exit path is broker-visible.
#[cfg(unix)]
type WorkerIpc = std::os::unix::net::UnixStream;
#[cfg(windows)]
type WorkerIpc = dalvikvm::sandbox_process::WorkerIpc;
#[cfg(any(unix, windows))]
static WORKER_IPC: std::sync::Mutex<Option<WorkerIpc>> = std::sync::Mutex::new(None);

fn finish(code: i32, trap: Option<dalvikvm::vm::SandboxTrapKind>, stats: Option<dalvikvm::vm::SandboxStats>) -> i32 {
    #[cfg(any(unix, windows))]
    if let Some(stream) = WORKER_IPC.lock().unwrap().as_mut() {
        dalvikvm::sandbox_process::send_result(stream, &dalvikvm::sandbox_process::WorkerResult { exit_code: code, trap, stats });
    }
    #[cfg(not(any(unix, windows)))]
    let _ = (trap, stats);
    code
}

fn absolutize_entries(value: &str) -> String {
    let separator = if cfg!(windows) { ";" } else { ":" };
    split_paths(value)
        .iter()
        .map(|entry| {
            let path = Path::new(entry);
            if path.is_absolute() {
                entry.to_string()
            } else {
                std::env::current_dir().unwrap_or_default().join(path).display().to_string()
            }
        })
        .collect::<Vec<_>>()
        .join(separator)
}

const MAX_THREADS: usize = 64;

fn has_ext(path: &str, ext: &str) -> bool { Path::new(path).extension().is_some_and(|e| e.eq_ignore_ascii_case(ext)) }

// One central check for input kinds, before any loading. Dex and
// smali classpath entries load through their frontends; a smali
// class argument and .class/.java entries fail by name, never
// falling through to the dex parser or a class lookup.
fn check_input_kinds(class_name: &str, entries: &[&str]) {
    if has_ext(class_name, "smali") {
        cli_error(&format!("'{}' is a smali source file, not a class name. Put it on -cp and name the class.", class_name));
    }

    for entry in entries {
        if has_ext(entry, "class") || has_ext(entry, "java") {
            cli_error(&format!("Unsupported classpath entry '{}': expected a .dex or .smali file, an archive containing .dex or .smali entries (.apk, or .jar with classes.dex), or a directory of .dex and .smali files.", entry));
        }
    }
}

fn parse_threads(value: &str, source: &str) -> Result<usize, String> {
    let valid = !value.is_empty() && value.bytes().all(|b| b.is_ascii_digit());
    match valid.then(|| value.parse::<usize>()).transpose() {
        Ok(Some(n)) if (1..=MAX_THREADS).contains(&n) => Ok(n),
        _ => Err(format!("{}: '{}' is not a valid thread count (expected 1 to {})", source, value, MAX_THREADS)),
    }
}

// Precedence: --threads wins over DALVIKVM_THREADS, which wins over
// the automatic count. An invalid environment value is ignored when
// the argument is present, since the argument wins completely.
fn resolve_threads(arg: Option<usize>, env_value: Option<&str>) -> Result<usize, String> {
    if let Some(n) = arg {
        return Ok(n);
    }

    match env_value {
        Some(value) => parse_threads(value, "DALVIKVM_THREADS"),
        None => Ok(auto_parse_threads()),
    }
}

const IGNORED_EXACT: &[&str] = &[
    "-Xint", "-Xzygote", "-ea", "-da", "-esa", "-dsa", "-Xrs", "-Xnoquithandler",
    "-Xcheckdexsum", "-Xno-dex-file-fallback", "-Xrelocate", "-Xnorelocate",
    "-Xdex2oat", "-Xnodex2oat", "-Xno-dex2oat", "-Ximage-dex2oat",
    "-Xnoimage-dex2oat", "-Xno-image-dex2oat", "-Xmethod-trace",
];

const IGNORED_PREFIXES: &[&str] = &[
    "-XX:", "-Xgc:", "-Xcheck:", "-Xverify:", "-Xdexopt:", "-Xjniopts:",
    "-Xusejit:", "-Xjit", "-Xcompiler:", "-Ximage:", "-Xpatchoat:",
    "-Xplugin:", "-Xexperimental:", "-Xprofile:", "-Xmethod-trace-file:",
    "-Xmethod-trace-file-size:", "-Xps-", "-Xstacktracefile:", "-Xjnitrace:",
    "-Xbootclasspath-locations:", "-Xrunjdwp:", "-agentlib:", "-agentpath:",
    "-javaagent:",
];

const VERBOSE_TAGS: &[&str] = &[
    "class", "gc", "jit", "jni", "collector", "compiler", "deopt", "dex",
    "heap", "interpreter", "jdwp", "monitor", "oat", "profiler", "signals",
    "startup", "threads", "verifier",
];

fn print_notice(shown: &mut std::collections::HashSet<String>, message: String) {
    if shown.insert(message.clone()) {
        eprintln!("dalvikvm: notice: {}", message);
    }
}

fn verbose_notice(tag: &str) -> String {
    match tag {
        "jit" => "-verbose:jit accepted, but this VM is an interpreter with no JIT; no jit output will be produced".to_string(),
        "jni" => "-verbose:jni accepted, but this VM has no JNI; no jni output will be produced".to_string(),
        _ => format!("-verbose:{} accepted, but {} logging is not implemented in this VM; no {} output will be produced", tag, tag, tag),
    }
}

fn semantic_notice(arg: &str) -> Option<String> {
    let notice = match arg {
        "-ea" | "-esa" => "assertions are not enabled in this VM; -ea/-esa accepted with no effect",
        "-Xmethod-trace" => "method tracing is not implemented in this VM; no trace will be produced",
        "-Xno-dex-file-fallback" => "-Xno-dex-file-fallback accepted with no effect in this VM",
        _ if arg.starts_with("-agentlib:") || arg.starts_with("-agentpath:") || arg.starts_with("-javaagent:") || arg.starts_with("-Xplugin:") => "agents and plugins are not loaded in this VM; the requested agent will not run",
        _ if arg.starts_with("-Xrunjdwp:") => "there is no JDWP debugger in this VM; the program will run without one",
        _ if arg.starts_with("-Xverify:") && arg != "-Xverify:none" => "bytecode verification is not performed in this VM (the dex checksum is always verified)",
        _ if arg.starts_with("-Xcheck:") => "runtime checks requested by -Xcheck: are not performed in this VM",
        _ if arg.starts_with("-Xgc:") => "GC options requested by -Xgc: are not applied in this VM",
        _ if arg.starts_with("-Xjniopts:") || arg.starts_with("-Xjnitrace:") => "this VM has no JNI; JNI options and tracing have no effect",
        _ if arg.starts_with("-Xmethod-trace-file:") || arg.starts_with("-Xmethod-trace-file-size:") => "method tracing is not implemented in this VM; no trace file will be produced",
        _ if arg.starts_with("-Xprofile:") => "no profile file will be produced; use --profile for runtime counters on exit",
        _ if arg.starts_with("-Xstacktracefile:") => "no stack trace file will be produced in this VM",
        _ if arg.starts_with("-Xbootclasspath-locations:") => "-Xbootclasspath-locations: accepted with no effect in this VM",
        _ if arg.starts_with("-Xexperimental:") => "experimental options requested by -Xexperimental: are not applied in this VM",
        _ if arg.starts_with("-XX:") => "-XX: options are accepted but not applied in this VM",
        _ if arg.starts_with("-Xusejit:") && !matches!(arg, "-Xusejit:false" | "-Xusejit:no" | "-Xusejit:0") => "a JIT was requested, but this VM is an interpreter with no JIT",
        _ => return None,
    };

    Some(notice.to_string())
}

fn parse_size(s: &str) -> Option<usize> {
    let s = s.trim();
    if s.is_empty() {
        return None;
    }

    let (num_part, unit) = {
        let last = s.chars().last()?;
        if last.is_alphabetic() {
            (&s[..s.len() - 1], last.to_ascii_lowercase())
        } else {
            (s, 'b')
        }
    };

    let base: usize = num_part.parse().ok()?;
    match unit {
        'k' => base.checked_mul(1024),
        'm' => base.checked_mul(1024 * 1024),
        'g' => base.checked_mul(1024 * 1024 * 1024),
        'b' => Some(base),
        _ => None,
    }
}

const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const MAX_LOAD_ENTRIES: usize = 1_024;
const MAX_LOAD_ENTRY_BYTES: u64 = 256 * 1024 * 1024;
const MAX_TOTAL_LOAD_BYTES: u64 = 512 * 1024 * 1024;

// One policy budget for every dex/smali unit loaded from the
// bootclasspath and classpath together. These are slurp-protection
// limits, not format limits: each unit is charged from stat or
// archive metadata before its bytes are read, then reconciled with
// the actual capped read.
#[derive(Default)]
struct LoadBudget {
    entries: usize,
    bytes: u64,
    smali_charged: u64,
}

impl LoadBudget {
    fn remaining_entries(&self) -> usize { MAX_LOAD_ENTRIES - self.entries }

    fn charge(&mut self, label: &str, bytes: u64) -> Result<(), String> {
        if self.entries >= MAX_LOAD_ENTRIES {
            return Err(format!("Classpath entry '{}' exceeds the {} loaded dex/smali entry limit across bootclasspath and classpath", label, MAX_LOAD_ENTRIES));
        }

        self.charge_bytes(label, bytes)?;
        self.entries += 1;
        Ok(())
    }

    fn charge_bytes(&mut self, label: &str, bytes: u64) -> Result<(), String> {
        self.bytes = self.bytes.checked_add(bytes).filter(|total| *total <= MAX_TOTAL_LOAD_BYTES).ok_or_else(|| format!("Classpath entry '{}' exceeds the {} byte loaded dex/smali total limit across bootclasspath and classpath", label, MAX_TOTAL_LOAD_BYTES))?;
        Ok(())
    }

    fn reconcile(&mut self, label: &str, reserved: u64, actual: u64) -> Result<(), String> {
        if actual > reserved {
            self.charge_bytes(label, actual - reserved)?;
        } else {
            self.bytes -= reserved - actual;
        }

        Ok(())
    }
}

fn check_load_size(kind: &str, label: &str, size: u64) -> Result<(), String> {
    if size > MAX_LOAD_ENTRY_BYTES {
        return Err(format!("{} '{}' is {} bytes, over the {} byte limit", kind, label, size, MAX_LOAD_ENTRY_BYTES));
    }

    Ok(())
}

fn read_capped(reader: impl Read, label: &str, kind: &str) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    let mut chunk = [0u8; 65_536];
    let mut reader = reader.take(MAX_LOAD_ENTRY_BYTES + 1);
    loop {
        let read = reader.read(&mut chunk).map_err(|e| format!("Failed to read '{}': {}", label, e))?;
        if read == 0 {
            break;
        }

        data.extend_from_slice(&chunk[..read]);
    }

    if data.len() as u64 > MAX_LOAD_ENTRY_BYTES {
        return Err(format!("{} '{}' expands over the {} byte limit", kind, label, MAX_LOAD_ENTRY_BYTES));
    }

    Ok(data)
}

fn read_capped_file(path: &Path, label: &str, kind: &str) -> Result<Vec<u8>, String> {
    let file = fs::File::open(path).map_err(|e| format!("Failed to read '{}': {}", label, e))?;
    read_capped(file, label, kind)
}

fn push_smali(result: &mut Vec<Arc<DexFile>>, source: &str, label: &str, verbose: bool, budget: &mut LoadBudget) -> Result<(), String> {
    // One shared charge across bootclasspath and classpath:
    // the budget grows with total loaded bytes, the charge
    // never resets per file, directory, or archive entry.
    let limit = dalvikvm::smali_amplification_budget(budget.bytes);
    let dex = dalvikvm::parse_smali_charged(source, &mut budget.smali_charged, limit).map_err(|e| format!("'{}': {}", label, e))?;
    if verbose {
        eprintln!("[Loaded smali: {}]", label);
    }

    result.push(Arc::new(dex));
    Ok(())
}

fn push_dex(result: &mut Vec<Arc<DexFile>>, data: &[u8], label: &str, verbose: bool, threads: usize) -> Result<(), String> {
    let dex = DexFile::parse_with_threads(data, threads).map_err(|e| format!("'{}': {}", label, e))?;
    if verbose {
        eprintln!("[Loaded {}]", label);
    }

    result.push(Arc::new(dex));
    Ok(())
}

fn archive_entry_smali(name: &str) -> Option<bool> {
    let bytes = name.as_bytes();
    if bytes.len() >= 6 && bytes[bytes.len() - 6..].eq_ignore_ascii_case(b".smali") {
        Some(true)
    } else if bytes.len() >= 4 && bytes[bytes.len() - 4..].eq_ignore_ascii_case(b".dex") {
        Some(false)
    } else {
        None
    }
}

fn load_dex_from_path(path_str: &str, verbose: bool, threads: usize, budget: &mut LoadBudget) -> Result<Vec<Arc<DexFile>>, String> {
    let path = Path::new(path_str);
    if !path.exists() {
        return Err(format!("Classpath entry not found: '{}'", path_str));
    }

    let mut result = Vec::new();

    if path.is_file() {
        let size = fs::metadata(path).map_err(|e| format!("Failed to stat '{}': {}", path_str, e))?.len();
        if has_ext(path_str, "smali") {
            check_load_size("Smali file", path_str, size)?;
            budget.charge(path_str, size)?;
            let data = read_capped_file(path, path_str, "Smali file")?;
            budget.reconcile(path_str, size, data.len() as u64)?;
            let source = String::from_utf8(data).map_err(|_| format!("'{}': smali source is not valid UTF-8", path_str))?;
            push_smali(&mut result, &source, path_str, verbose, budget)?;
            return Ok(result);
        }

        let mut file = fs::File::open(path).map_err(|e| format!("Failed to read '{}': {}", path_str, e))?;
        let mut magic = [0u8; 4];
        let mut magic_len = 0;
        while magic_len < magic.len() {
            let read = file.read(&mut magic[magic_len..]).map_err(|e| format!("Failed to read '{}': {}", path_str, e))?;
            if read == 0 {
                break;
            }

            magic_len += read;
        }

        if magic_len == magic.len() && (&magic == b"PK\x03\x04" || &magic == b"PK\x05\x06") {
            let mut archive = zip::ZipArchive::new(file).map_err(|e| format!("Invalid zip archive '{}': {}", path_str, e))?;
            if archive.len() > MAX_ARCHIVE_ENTRIES {
                return Err(format!("Archive '{}' has {} entries, over the {} entry limit", path_str, archive.len(), MAX_ARCHIVE_ENTRIES));
            }

            // Any entry path may carry a class: the extension match
            // is case-insensitive like single files and directories,
            // sorted entry-name order is deterministic, and a
            // duplicate class resolves to the first sorted entry.
            // Nested archives and other entries are ignored.
            let mut names = Vec::new();
            for i in 0..archive.len() {
                let zip_file = archive.by_index(i).map_err(|e| format!("Zip entry error in '{}': {}", path_str, e))?;
                let name = zip_file.name().map_err(|e| format!("Zip entry error in '{}': {}", path_str, e))?.into_owned();
                if archive_entry_smali(&name).is_some() {
                    names.push(name);
                }
            }

            names.sort();
            names.dedup();

            if names.is_empty() {
                return Err(format!("No .dex or .smali files found inside archive '{}'", path_str));
            }

            let mut entries = Vec::with_capacity(names.len());
            for name in names {
                let smali = archive_entry_smali(&name).expect("selected archive entry kind");
                let label = format!("{}!/{}", path.display(), name);
                let entry_size = archive.by_name(&name).map_err(|e| format!("Zip entry error in '{}': {}", path_str, e))?.size();
                check_load_size(if smali { "Smali entry" } else { "Dex entry" }, &label, entry_size)?;
                budget.charge(&label, entry_size)?;
                entries.push((name, label, smali, entry_size));
            }

            for (name, label, smali, entry_size) in entries {
                let zip_file = archive.by_name(&name).map_err(|e| format!("Zip entry error in '{}': {}", path_str, e))?;
                let data = read_capped(zip_file, &label, if smali { "Smali entry" } else { "Dex entry" })?;
                budget.reconcile(&label, entry_size, data.len() as u64)?;
                if smali {
                    let source = String::from_utf8(data).map_err(|_| format!("'{}': smali source is not valid UTF-8", label))?;
                    push_smali(&mut result, &source, &label, verbose, budget)?;
                } else {
                    push_dex(&mut result, &data, &label, verbose, threads)?;
                }
            }
        } else {
            check_load_size("Dex file", path_str, size)?;
            budget.charge(path_str, size)?;
            file.seek(SeekFrom::Start(0)).map_err(|e| format!("Failed to read '{}': {}", path_str, e))?;
            let data = read_capped(file, path_str, "Dex file")?;
            budget.reconcile(path_str, size, data.len() as u64)?;
            push_dex(&mut result, &data, path_str, verbose, threads)?;
        }
    } else if path.is_dir() {
        // Top level only: subdirectories are ignored, hidden files
        // load like any other. Sorted file-name order makes load
        // order deterministic, so a duplicate class resolves to the
        // first file in sorted order on every run.
        let mut files = Vec::new();
        for entry in fs::read_dir(path).map_err(|e| format!("Failed to read directory '{}': {}", path_str, e))? {
            let p = entry.map_err(|e| e.to_string())?.path();
            if p.is_file() && p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("dex") || ext.eq_ignore_ascii_case("smali")) {
                if files.len() >= budget.remaining_entries() {
                    return Err(format!("Directory '{}' exceeds the {} loaded dex/smali entry limit across bootclasspath and classpath", path_str, MAX_LOAD_ENTRIES));
                }

                files.push(p);
            }
        }

        files.sort_by(|a, b| a.file_name().cmp(&b.file_name()).then_with(|| a.cmp(b)));

        let mut entries = Vec::with_capacity(files.len());
        for p in files {
            let label = p.display().to_string();
            let smali = p.extension().is_some_and(|ext| ext.eq_ignore_ascii_case("smali"));
            let size = fs::metadata(&p).map_err(|e| format!("Failed to stat '{}': {}", label, e))?.len();
            check_load_size(if smali { "Smali file" } else { "Dex file" }, &label, size)?;
            budget.charge(&label, size)?;
            entries.push((p, label, smali, size));
        }

        for (p, label, smali, size) in entries {
            let data = read_capped_file(&p, &label, if smali { "Smali file" } else { "Dex file" })?;
            budget.reconcile(&label, size, data.len() as u64)?;
            if smali {
                let source = String::from_utf8(data).map_err(|_| format!("'{}': smali source is not valid UTF-8", label))?;
                push_smali(&mut result, &source, &label, verbose, budget)?;
            } else {
                push_dex(&mut result, &data, &label, verbose, threads)?;
            }
        }
    } else {
        return Err(format!("Classpath entry '{}' is not a file or directory", path_str));
    }

    Ok(result)
}

fn main() {
    // A budget or sandbox trap is an expected outcome with its own
    // message below, not a crash; it returns as a typed Err on this
    // thread and unwinds silently on guest threads. Keep the
    // default panic report for everything else.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload().downcast_ref::<dalvikvm::vm::ExecutionBudgetExceeded>().is_none() && info.payload().downcast_ref::<dalvikvm::vm::SandboxTrap>().is_none() && info.payload().downcast_ref::<dalvikvm::vm::VmShutdown>().is_none() {
            default_hook(info);
        }
    }));

    // Guest calls recurse through the host stack, and the VM call-depth
    // limit is only meaningful if the host stack can hold that many
    // interpreter frames. The OS main-thread stack is not guaranteed to
    // (it varies by platform and launcher), so run on a thread with the
    // same stack size guest threads get. A depth the VM allows must
    // never segfault the host instead of raising StackOverflowError.
    let worker = std::thread::Builder::new()
        .stack_size(64 * 1024 * 1024)
        .spawn(run)
        .expect("failed to spawn main thread");

    match worker.join() {
        Ok(code) => process::exit(code),
        Err(_) => process::exit(1),
    }
}

fn run() -> i32 {
    let args: Vec<String> = env::args().collect();
    if args.len() <= 1 {
        cli_error("Class name required");
    }

    let mut classpath = String::new();
    let mut bootclasspath = String::new();
    let mut main_class = None;
    let mut program_args = Vec::new();
    let mut show_version = false;
    let mut threads_arg: Option<usize> = None;
    let mut notices_shown = std::collections::HashSet::new();

    // The Vm is built only once a class will actually run, after the
    // parse below: --help, --version, -showversion with no class, and
    // argument errors must not pay for heap, property, and singleton
    // construction they never use. Options collect in locals here and
    // apply to the Vm in argument order once it exists.
    let mut profiling = false;
    let mut report_unimplemented = false;
    let mut execution_budget: Option<u64> = None;
    let mut properties: Vec<(String, String)> = Vec::new();
    let mut verbose_class = false;
    let mut max_heap_bytes: Option<usize> = None;
    let mut max_stack_depth: Option<usize> = None;
    let mut sandbox: Option<dalvikvm::vm::SandboxPolicy> = None;
    let mut sandbox_stats = false;
    let mut sandbox_isolate = false;
    let mut sandbox_worker = false;
    #[cfg(windows)]
    let mut sandbox_ipc_read: Option<usize> = None;
    #[cfg(windows)]
    let mut sandbox_ipc_write: Option<usize> = None;
    #[cfg(windows)]
    let mut sandbox_job: Option<usize> = None;
    let mut sandbox_limits = dalvikvm::sandbox_process::SandboxLimits::default();
    // Worker argv as parsed: isolation flags consumed by the
    // broker, paths absolutized, everything else verbatim.
    let mut worker_args: Vec<std::ffi::OsString> = Vec::new();
    let mut worker_class_index: Option<usize> = None;

    let mut i = 1;
    while i < args.len() {
        let arg = &args[i];
        let arg_index = i;
        let mut worker_recorded = false;

        if arg == "--" {
            i += 1;
            if i < args.len() && args[i].is_empty() {
                cli_error("Class name required");
            } else if i < args.len() {
                main_class = Some(args[i].clone());
                worker_class_index = Some(worker_args.len());
                worker_args.push("--".into());
                for rem in &args[i..] {
                    worker_args.push(rem.clone().into());
                }
                for rem in &args[i + 1..] {
                    program_args.push(rem.clone());
                }
            }

            break;
        } else if arg == "-help" || arg == "--help" || arg == "-h" {
            println!("{}", HELP_TEXT);
            return 0;
        } else if arg == "-version" || arg == "--version" {
            println!("{}", version_banner());
            return 0;
        } else if arg == "--profile" {
            profiling = true;
        } else if arg == "--report-unimplemented" {
            report_unimplemented = true;
        } else if let Some(steps) = arg.strip_prefix("--max-steps=") {
            match steps.parse::<u64>() {
                Ok(n) if n > 0 => execution_budget = Some(n),
                _ => cli_error(&format!("{}: not a valid step limit", arg)),
            }
        } else if arg == "--sandbox-worker" {
            sandbox_worker = true;
            worker_recorded = true;
        } else if let Some(_value) = arg.strip_prefix("--sandbox-ipc-read=") {
            #[cfg(windows)]
            {
                sandbox_ipc_read = _value.parse::<usize>().ok().filter(|handle| *handle != 0);
                if sandbox_ipc_read.is_none() {
                    cli_error(&format!("{}: not a valid worker IPC handle", arg));
                }
                worker_recorded = true;
            }
            #[cfg(not(windows))]
            cli_error(&format!("Unknown argument: {}", arg));
        } else if let Some(_value) = arg.strip_prefix("--sandbox-ipc-write=") {
            #[cfg(windows)]
            {
                sandbox_ipc_write = _value.parse::<usize>().ok().filter(|handle| *handle != 0);
                if sandbox_ipc_write.is_none() {
                    cli_error(&format!("{}: not a valid worker IPC handle", arg));
                }
                worker_recorded = true;
            }
            #[cfg(not(windows))]
            cli_error(&format!("Unknown argument: {}", arg));
        } else if let Some(_value) = arg.strip_prefix("--sandbox-job=") {
            #[cfg(windows)]
            {
                sandbox_job = _value.parse::<usize>().ok().filter(|handle| *handle != 0);
                if sandbox_job.is_none() {
                    cli_error(&format!("{}: not a valid worker job handle", arg));
                }
                worker_recorded = true;
            }
            #[cfg(not(windows))]
            cli_error(&format!("Unknown argument: {}", arg));
        } else if arg == "--sandbox-isolate" {
            sandbox_isolate = true;
            sandbox.get_or_insert_with(Default::default);
            worker_recorded = true;
        } else if arg == "--sandbox" {
            sandbox.get_or_insert_with(Default::default);
        } else if arg == "--sandbox-stats" {
            sandbox_stats = true;
            sandbox.get_or_insert_with(Default::default);
            // The broker prints stats from the result frame.
            worker_recorded = true;
        } else if let Some(value) = arg.strip_prefix("--sandbox-allow-root=") {
            if value.is_empty() {
                cli_error(&format!("{}: empty root", arg));
            }
            sandbox.get_or_insert_with(Default::default).allow_roots.push(std::path::PathBuf::from(value));
            worker_args.push(format!("--sandbox-allow-root={}", absolutize_entries(value)).into());
            worker_recorded = true;
        } else if let Some(value) = arg.strip_prefix("--sandbox-allow-host=") {
            if value.is_empty() {
                cli_error(&format!("{}: empty host", arg));
            }
            sandbox.get_or_insert_with(Default::default).allow_hosts.push(value.to_string());
        } else if let Some(value) = arg.strip_prefix("--sandbox-allow-env=") {
            if value.is_empty() {
                cli_error(&format!("{}: empty env name", arg));
            }
            sandbox.get_or_insert_with(Default::default).allow_env.push(value.to_string());
        } else if let Some(value) = arg.strip_prefix("--sandbox-allow-native=") {
            if value.is_empty() || !value.contains('.') {
                cli_error(&format!("{}: expected class.method or class.*", arg));
            }
            sandbox.get_or_insert_with(Default::default).allow_native.push(value.to_string());
        } else if arg.starts_with("--sandbox-") {
            let Some((name, value)) = arg.split_once('=') else {
                cli_error(&format!("{}: expected --sandbox-<name>=<value>", arg));
            };
            let policy = sandbox.get_or_insert_with(Default::default);
            let number = |value: &str| -> u64 {
                match value.parse::<u64>() {
                    Ok(n) if n > 0 => n,
                    _ => cli_error(&format!("{}: not a valid positive number", arg)),
                }
            };
            match name {
                "--sandbox-limit-memory" => match parse_size(value) {
                    Some(bytes) if bytes > 0 => { sandbox_limits.memory_bytes = bytes as u64; sandbox_isolate = true; worker_recorded = true; }
                    _ => cli_error(&format!("{}: not a valid memory value", arg)),
                },
                "--sandbox-limit-cpu-seconds" => { sandbox_limits.cpu_seconds = number(value); sandbox_isolate = true; worker_recorded = true; }
                "--sandbox-limit-file-size" => match parse_size(value) {
                    Some(bytes) if bytes > 0 => { sandbox_limits.file_size_bytes = bytes as u64; sandbox_isolate = true; worker_recorded = true; }
                    _ => cli_error(&format!("{}: not a valid memory value", arg)),
                },
                "--sandbox-limit-open-files" => { sandbox_limits.open_files = number(value); sandbox_isolate = true; worker_recorded = true; }
                "--sandbox-fuel" => policy.fuel = Some(number(value)),
                "--sandbox-deadline-ms" => policy.deadline = Some(std::time::Duration::from_millis(number(value))),
                "--sandbox-heap" => match parse_size(value) {
                    Some(bytes) if bytes > 0 => policy.heap_bytes = Some(bytes),
                    _ => cli_error(&format!("{}: not a valid memory value", arg)),
                },
                "--sandbox-stack" => policy.stack_depth = Some(number(value) as usize),
                "--sandbox-output" => policy.output_bytes = Some(number(value)),
                "--sandbox-max-file-opens" => policy.max_file_opens = Some(number(value)),
                "--sandbox-max-socket-opens" => policy.max_socket_opens = Some(number(value)),
                "--sandbox-max-threads" => policy.max_threads = Some(number(value)),
                "--sandbox-max-native-calls" => policy.max_native_calls = Some(number(value)),
                _ => cli_error(&format!("Unknown argument: {}", arg)),
            }
        } else if arg == "--threads" {
            i += 1;
            if i >= args.len() {
                cli_error("--threads must be followed by an additional argument");
            }

            match parse_threads(&args[i], "--threads") {
                Ok(n) => threads_arg = Some(n),
                Err(err) => cli_error(&err),
            }
        } else if let Some(value) = arg.strip_prefix("--threads=") {
            match parse_threads(value, "--threads") {
                Ok(n) => threads_arg = Some(n),
                Err(err) => cli_error(&err),
            }
        } else if arg == "-showversion" {
            show_version = true;
        } else if arg == "-cp" || arg == "-classpath" {
            i += 1;
            if i >= args.len() || args[i].is_empty() {
                cli_error(&format!("{} must be followed by an additional argument", arg));
            }

            classpath = args[i].clone();
            worker_args.push("-cp".into());
            worker_args.push(absolutize_entries(&classpath).into());
            worker_recorded = true;
        } else if let Some(bcp) = arg.strip_prefix("-Xbootclasspath:") {
            if bcp.is_empty() {
                cli_error("-Xbootclasspath: must be followed by a path");
            }

            bootclasspath = bcp.to_string();
            worker_args.push(format!("-Xbootclasspath:{}", absolutize_entries(bcp)).into());
            worker_recorded = true;
        } else if let Some(prop) = arg.strip_prefix("-D") {
            if let Some((k, v)) = prop.split_once('=') {
                if k.is_empty() {
                    cli_error("-D must name a property, e.g. -Dname=value");
                }

                properties.push((k.to_string(), v.to_string()));
            } else if prop.is_empty() {
                cli_error("-D must name a property, e.g. -Dname=value");
            } else {
                properties.push((prop.to_string(), "true".to_string()));
            }
        } else if let Some(tags) = arg.strip_prefix("-verbose:") {
            for tag in tags.split(',') {
                match tag {
                    "class" => verbose_class = true,
                    "jni" | "gc" | "jit" => print_notice(&mut notices_shown, verbose_notice(tag)),
                    "" => cli_error("Unknown -verbose option: empty tag"),
                    _ if VERBOSE_TAGS.contains(&tag) => print_notice(&mut notices_shown, verbose_notice(tag)),
                    _ => cli_error(&format!("Unknown -verbose option {}", tag)),
                }
            }
        } else if arg == "-verbose" {
            verbose_class = true;

            for tag in ["gc", "jit", "jni"] {
                print_notice(&mut notices_shown, verbose_notice(tag));
            }
        } else if let Some(mx) = arg.strip_prefix("-Xmx") {
            match parse_size(mx) {
                Some(bytes) if bytes > 0 && bytes % 1024 == 0 => max_heap_bytes = Some(bytes),
                _ => cli_error(&format!("{}: not a valid memory value, or not divisible by 1024", arg)),
            }
        } else if let Some(ms) = arg.strip_prefix("-Xms") {
            match parse_size(ms) {
                Some(bytes) if bytes > 0 && bytes % 1024 == 0 => {}
                _ => cli_error(&format!("{}: not a valid memory value, or not divisible by 1024", arg)),
            }
        } else if let Some(ss) = arg.strip_prefix("-Xss") {
            match parse_size(ss) {
                Some(bytes) if bytes > 0 => max_stack_depth = Some((bytes / 1024).max(100)),
                _ => cli_error(&format!("{}: not a valid memory value", arg)),
            }
        } else if arg == "-Xcompiler-option" || arg == "-Ximage-compiler-option" {
            i += 1;
            if i >= args.len() {
                cli_error(&format!("{} must be followed by an additional argument", arg));
            }
        } else if IGNORED_EXACT.contains(&arg.as_str())
            || IGNORED_PREFIXES.iter().any(|prefix| arg.starts_with(prefix))
        {
            if let Some(notice) = semantic_notice(arg) {
                print_notice(&mut notices_shown, notice);
            }
        } else if arg.is_empty() {
            cli_error("Class name required");
        } else if !arg.starts_with('-') {
            main_class = Some(arg.clone());
            worker_class_index = Some(worker_args.len());
            for rem in &args[i..] {
                worker_args.push(rem.clone().into());
            }
            for rem in &args[i + 1..] {
                program_args.push(rem.clone());
            }

            break;
        } else {
            cli_error(&format!("Unknown argument: {}", arg));
        }

        if !worker_recorded {
            for rem in &args[arg_index..=i] {
                worker_args.push(rem.clone().into());
            }
        }

        i += 1;
    }

    let threads_env = match env::var("DALVIKVM_THREADS") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(env::VarError::NotUnicode(_)) if threads_arg.is_some() => None,
        Err(env::VarError::NotUnicode(_)) => cli_error("DALVIKVM_THREADS: value is not valid UTF-8 (expected 1 to 64)"),
    };
    let threads = match resolve_threads(threads_arg, threads_env.as_deref()) {
        Ok(n) => n,
        Err(err) => cli_error(&err),
    };

    if show_version {
        println!("{}", version_banner());
    }

    let class_name = match main_class {
        Some(name) => name,
        None => {
            if !show_version {
                cli_error("Class name required");
            }

            return 0;
        }
    };

    if classpath.is_empty() {
        classpath = "classes.dex".to_string();
        if sandbox_isolate && !sandbox_worker {
            let index = worker_class_index.unwrap_or(worker_args.len());
            worker_args.insert(index, absolutize_entries(&classpath).into());
            worker_args.insert(index, "-cp".into());
        }
    }

    if sandbox_isolate && sandbox_worker {
        eprintln!("dalvikvm: sandbox isolation failed: --sandbox-isolate inside a worker is not allowed");
        return 1;
    }

    if sandbox_isolate {
        let policy = sandbox.clone().unwrap_or_default();
        // The in-process policy always runs inside the worker, even when the
        // operator named only --sandbox-isolate.
        worker_args.insert(0, "--sandbox".into());
        #[cfg(any(unix, windows))]
        return dalvikvm::sandbox_process::run_broker(dalvikvm::sandbox_process::BrokerRequest {
            worker_args,
            limits: sandbox_limits,
            deadline: policy.deadline,
            output_cap: policy.output_bytes.unwrap_or(dalvikvm::sandbox_process::DEFAULT_OUTPUT_CAP),
            allow_env: policy.allow_env.clone(),
            show_stats: sandbox_stats,
            net_allowed: !policy.allow_hosts.is_empty()
                || policy.allow_native.iter().any(|entry| entry.starts_with("java/net/") || entry.starts_with("javax/net/") || entry.starts_with("sun/net/") || entry.contains("Socket")),
        });
        #[cfg(not(any(unix, windows)))]
        return dalvikvm::sandbox_process::run_broker_unavailable(&sandbox_limits, &policy);
    }

    if sandbox_worker {
        if sandbox.is_none() {
            eprintln!("dalvikvm: sandbox isolation failed: worker requires a sandbox policy");
            return 1;
        }
        #[cfg(unix)]
        match dalvikvm::sandbox_process::worker_handshake() {
            Ok(stream) => *WORKER_IPC.lock().unwrap() = Some(stream),
            Err(message) => {
                eprintln!("dalvikvm: sandbox isolation failed: {}", message);
                return 1;
            }
        }
        #[cfg(windows)]
        match (sandbox_ipc_read, sandbox_ipc_write) {
            (Some(read), Some(write)) => match dalvikvm::sandbox_process::worker_handshake(read, write) {
                Ok(stream) => *WORKER_IPC.lock().unwrap() = Some(stream),
                Err(message) => {
                    eprintln!("dalvikvm: sandbox isolation failed: {}", message);
                    return 1;
                }
            },
            _ => {
                eprintln!("dalvikvm: sandbox isolation failed: worker IPC closed before START: --sandbox-worker needs the isolation broker");
                return 1;
            }
        }
        #[cfg(not(any(unix, windows)))]
        {
            eprintln!("dalvikvm: sandbox isolation failed: process isolation is not supported on this platform");
            return 1;
        }
    }

    let mut entries = split_paths(&bootclasspath);
    entries.extend(split_paths(&classpath));
    check_input_kinds(&class_name, &entries);

    let mut vm = Vm::new();
    vm.profiling = vm.profiling || profiling;
    vm.report_unimplemented = vm.report_unimplemented || report_unimplemented;

    if let Some(steps) = execution_budget {
        vm.set_execution_budget(Some(steps));
    }

    for (key, value) in properties {
        vm.properties.insert(key, value);
    }

    vm.verbose.class = verbose_class;

    if let Some(bytes) = max_heap_bytes {
        vm.max_heap_bytes = bytes;
    }

    if let Some(depth) = max_stack_depth {
        vm.max_stack_depth = depth;
    }

    vm.properties.insert("java.class.path".to_string(), classpath.clone());

    let mut load_budget = LoadBudget::default();
    for (entries, boot) in [(split_paths(&bootclasspath), true), (split_paths(&classpath), false)] {
        for entry in entries {
            match load_dex_from_path(entry, vm.verbose.class, threads, &mut load_budget) {
                Ok(dex_list) => dex_list.into_iter().for_each(|dex| vm.add_dex(dex)),
                Err(err) if boot => {
                    eprintln!("dalvikvm: Bootclasspath error: {}", err);
                    return finish(1, None, None);
                }
                Err(err) => {
                    eprintln!("dalvikvm: Failed to read classpath entry '{}': {}", entry, err);
                    return finish(1, None, None);
                }
            }
        }
    }

    let mut arg_ids = Vec::with_capacity(program_args.len());
    for s in &program_args {
        let id = vm.heap.alloc_string(s);
        arg_ids.push(id);
    }

    let args_arr_id = vm.heap.alloc(DalvikObject::Array {
        element_type: intern_class_name("Ljava/lang/String;"),
        data: ArrayData::Object(arg_ids),
    });

    let target_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
        class_name.clone()
    } else {
        format!("L{};", class_name.replace('.', "/"))
    };

    let mut found_main = None;
    for dex in &vm.dex_files {
        if let Some(def) = dex.find_class(&target_desc) {
            for m in &def.direct_methods {
                if let Some((_, name, proto)) = dex.get_method(m.method_idx)
                    && name == "main"
                    && let Some(code) = &m.code {
                    found_main = Some((Arc::clone(dex), proto.clone(), code.clone()));
                    break;
                }
            }
        }

        if found_main.is_some() {
            break;
        }
    }

    let (dex, proto, code) = match found_main {
        Some(res) => res,
        None => {
            eprintln!("dalvikvm: Class '{}' does not contain public static void main(String[] args)", class_name);
            return finish(1, None, None);
        }
    };

    if let Some(policy) = sandbox {
        vm.set_sandbox(Some(policy));
    }

    if sandbox_worker {
        #[cfg(any(unix, windows))]
        {
            let policy = vm.sandbox_policy().cloned().unwrap_or_default();
            let net_allowed = !policy.allow_hosts.is_empty()
                || policy.allow_native.iter().any(|entry| entry.starts_with("java/net/") || entry.starts_with("javax/net/") || entry.starts_with("sun/net/") || entry.contains("Socket"));
            // Landlock TCP port scope when every allow-host
            // named a port, even with an allowlisted socket
            // native; a portless allow, or an allowlisted socket
            // native with no allow-host, leaves connect unhandled
            // at OS level with the in-process policy still applying.
            let mut net_ports = Vec::new();
            if net_allowed && !policy.allow_hosts.is_empty() {
                for entry in &policy.allow_hosts {
                    match entry.rsplit_once(':') {
                        Some((_, port)) if port.parse::<u16>().is_ok() => net_ports.push(port.parse::<u16>().unwrap()),
                        _ => {
                            net_ports.clear();
                            break;
                        }
                    }
                }
            }
            let mut read_roots: Vec<std::path::PathBuf> = split_paths(&bootclasspath).into_iter().map(std::path::PathBuf::from).collect();
            read_roots.extend(split_paths(&classpath).into_iter().map(std::path::PathBuf::from));
            let mut write_roots = policy.allow_roots.clone();
            if let Ok(cwd) = std::env::current_dir() {
                write_roots.push(cwd);
            }
            #[cfg(windows)]
            let job_handle = sandbox_job;
            #[cfg(not(windows))]
            let job_handle = None;
            let request = dalvikvm::sandbox_process::HardenRequest { read_roots, write_roots, net_allowed, net_ports, job_handle };
            match dalvikvm::sandbox_process::harden_worker(&request) {
                Ok(hardening) => {
                    if let Some(stream) = WORKER_IPC.lock().unwrap().as_mut() {
                        dalvikvm::sandbox_process::send_running_report(stream, &hardening);
                    }
                }
                Err(message) => {
                    eprintln!("dalvikvm: sandbox isolation failed: {}", message);
                    return finish(1, None, vm.sandbox_stats());
                }
            }
        }
    }

    // Host traps arrive as typed Err values from the public
    // boundary, distinct from guest failures; no catch_unwind here.
    let run_result = dalvikvm::interp::ensure_class_initialized(&mut vm, &target_desc)
        .and_then(|()| execute_method(&mut vm, &dex, &target_desc, "main", &proto, &code, &[args_arr_id]));
    let run_result = match run_result {
        Ok(value) => Ok(value),
        Err(dalvikvm::vm::ExecuteError::Guest(err)) => Err(err),
        Err(dalvikvm::vm::ExecuteError::Trap(dalvikvm::vm::VmTrap::Sandbox(trap))) => {
            eprintln!("dalvikvm: {}", trap);
            if sandbox_stats && let Some(stats) = vm.sandbox_stats() {
                eprintln!("dalvikvm: sandbox stats native_calls={} denied={} traps={} output_bytes={} file_opens={} socket_opens={} threads_started={} fuel_steps={}", stats.native_calls, stats.denied, stats.traps, stats.output_bytes, stats.file_opens, stats.socket_opens, stats.threads_started, stats.fuel_steps);
            }
            vm.print_profile();
            return finish(1, Some(trap.kind), vm.sandbox_stats());
        }
        Err(dalvikvm::vm::ExecuteError::Trap(dalvikvm::vm::VmTrap::Budget(exceeded))) => {
            eprintln!("dalvikvm: {}", exceeded);
            vm.print_profile();
            return finish(1, Some(dalvikvm::vm::SandboxTrapKind::Fuel), vm.sandbox_stats());
        }
        Err(dalvikvm::vm::ExecuteError::Trap(dalvikvm::vm::VmTrap::Shutdown(shutdown))) => {
            eprintln!("dalvikvm: {}", shutdown);
            vm.print_profile();
            return finish(1, None, vm.sandbox_stats());
        }
    };
    if let Err(err) = run_result {
        if err.message().starts_with("Exception in thread \"main\"") {
            eprintln!("{}", err);
        } else {
            eprintln!("Exception in thread \"main\" {}", err);
        }

        dalvikvm::threading::join_non_daemon();
        if dalvikvm::threading::has_live_threads() {
            finish(1, None, vm.sandbox_stats());
            process::exit(1);
        }

        vm.print_unimplemented_natives_summary();
        vm.print_profile();
        return finish(1, None, vm.sandbox_stats());
    }

    dalvikvm::threading::join_non_daemon();
    if dalvikvm::threading::has_live_threads() {
        // Only daemon threads remain. They hold a raw pointer to vm,
        // so returning here would drop vm under them. Exit the process
        // instead, as Java daemon semantics require, without dropping.
        finish(0, None, vm.sandbox_stats());
        process::exit(0);
    }

    if sandbox_stats && let Some(stats) = vm.sandbox_stats() {
        eprintln!("dalvikvm: sandbox stats native_calls={} denied={} traps={} output_bytes={} file_opens={} socket_opens={} threads_started={} fuel_steps={}", stats.native_calls, stats.denied, stats.traps, stats.output_bytes, stats.file_opens, stats.socket_opens, stats.threads_started, stats.fuel_steps);
    }
    vm.print_unimplemented_natives_summary();
    vm.print_profile();

    finish(0, None, vm.sandbox_stats())
}
