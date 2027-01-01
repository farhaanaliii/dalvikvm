//! Process sandbox: isolation for untrusted guest code.
//!
//! The in-process sandbox (`vm::SandboxPolicy`) is policy only:
//! a bug in a native body is an escape from it. The process
//! sandbox runs the guest in a disposable worker process under
//! a broker, with the in-process policy still
//! enforced inside the worker:
//!
//! - The broker re-executes this binary as a worker with the same
//!   sandbox flags, a scrubbed environment (only `--sandbox-allow-env`
//!   names are passed), closed stdin, and an empty temporary working
//!   directory. Classpath entries and allow roots are resolved to
//!   absolute paths first, so the empty cwd changes nothing the
//!   operator named.
//! - Before exec, the worker gets its own session and process
//!   group, `RLIMIT_AS`, `RLIMIT_CPU`, `RLIMIT_FSIZE`,
//!   `RLIMIT_NOFILE`, and `RLIMIT_CORE=0`, plus no-new-privileges
//!   on Linux. On Linux the broker also tries user, mount, uts,
//!   ipc, pid, and (when the policy allows no network) net
//!   namespaces, makes mounts private, and masks `/proc` and
//!   `/sys` with empty tmpfs mounts; each step is best-effort and
//!   the applied set is reported by name in the isolation line
//!   printed with `--sandbox-stats`, never silently claimed.
//!   After loading, before guest code runs, the worker restricts
//!   itself with Landlock (classpath read-only, allow roots and
//!   the worker cwd read/write, TCP denied or port-scoped) and
//!   installs a seccomp allowlist on Linux x86_64/aarch64:
//!   default `EPERM`, arch checked, clone restricted to threads,
//!   socket syscalls present only when the policy allows
//!   network. Landlock or seccomp unavailable on the host is
//!   reported by name in the same isolation line.
//! - Broker and worker speak a line protocol on inherited fd 3:
//!   broker sends `START`, worker answers `READY` before loading,
//!   and sends one `RESULT` frame with exit code, trap kind, and
//!   sandbox counters before exiting. A worker that never answers,
//!   sends a malformed frame, or dies by signal is a named broker
//!   error, never a silent success.
//! - The broker forwards worker stdout/stderr under a byte cap
//!   (the policy output quota, or 16 MiB by default) and kills the
//!   whole process group when the cap or the policy deadline is
//!   exceeded, including while a blocking native call is parked
//!   where the in-process policy cannot check until it returns.
//!
//! Linux is the hardened platform. macOS gets the Unix-basic
//! layer (worker process, rlimits, process group, env scrub,
//! in-process policy) with Landlock, seccomp, and namespaces reported
//! unavailable by name. Windows gets a Job Object worker:
//! created suspended, assigned to the job before it resumes,
//! one active process (no child processes), process and job
//! CPU and committed-memory limits, and kill-on-job-close so
//! broker death kills the worker. Windows has no Landlock or
//! seccomp equivalent here: file and network restriction on
//! Windows is the in-process policy only, and per-file-size
//! and open-file OS limits are reported unavailable by name
//! instead of being faked. Other platforms fail by name
//! instead of silently running in-process. The worker entry point is the
//! CLI's reserved `--sandbox-worker` flag; embedders get the
//! limits type and the frame codec, not a second VM entry point.

use std::io::{BufRead, Read, Write};

#[cfg(any(not(any(unix, windows)), test))]
use crate::vm::SandboxPolicy;
use crate::vm::{SandboxStats, SandboxTrapKind};

/// OS resource limits for the disposable worker. Defaults bound a
/// hostile guest without changing in-process sandbox semantics
/// for ordinary
/// programs: 2 GiB address space (guest thread stacks are 64 MiB
/// of virtual space each), 120 CPU seconds, 64 MiB per file,
/// 256 open files, no core dump.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SandboxLimits {
    pub memory_bytes: u64,
    pub cpu_seconds: u64,
    pub file_size_bytes: u64,
    pub open_files: u64,
}

impl Default for SandboxLimits {
    fn default() -> Self {
        Self { memory_bytes: 2 * 1024 * 1024 * 1024, cpu_seconds: 120, file_size_bytes: 64 * 1024 * 1024, open_files: 256 }
    }
}

/// Default broker output cap when the policy sets no output quota.
pub const DEFAULT_OUTPUT_CAP: u64 = 16 * 1024 * 1024;

/// Everything the broker needs from the parsed CLI. The worker
/// argv already carries the in-process sandbox flags; the
/// broker adds the reserved worker flag and consumes the
/// isolation flags. This is the whole embedder broker surface:
/// one request, one exit code, no platform handle types.
pub struct BrokerRequest {
    pub worker_args: Vec<std::ffi::OsString>,
    pub limits: SandboxLimits,
    pub deadline: Option<std::time::Duration>,
    pub output_cap: u64,
    pub allow_env: Vec<String>,
    pub show_stats: bool,
    // Policy allows some network reach. On Linux the worker
    // keeps the host net namespace and socket syscalls, with
    // in-process host checks and Landlock port rules still
    // gating connects. Windows has no OS network layer here;
    // the in-process policy is the network gate there.
    pub net_allowed: bool,
}

pub fn send_running(stream: &mut impl Write) {
    let _ = stream.write_all(b"RUNNING\n");
    let _ = stream.flush();
}

pub fn send_running_report(stream: &mut impl Write, hardening: &WorkerHardening) {
    let _ = stream.write_all(format!("RUNNING {}\n", hardening.report()).as_bytes());
    let _ = stream.flush();
}

pub fn send_result(stream: &mut impl Write, result: &WorkerResult) {
    let _ = stream.write_all(encode_result(result).as_bytes());
    let _ = stream.flush();
}

// Windows command-line quoting, the documented inverse of the
// C runtime argument parser: quote only when the argument is
// empty or carries space, tab, or quote; backslashes double
// only before a quote or the closing quote.
#[cfg(any(windows, test))]
fn quote_windows_arg(arg: &[u16], out: &mut Vec<u16>) {
    let needs_quote = arg.is_empty() || arg.iter().any(|c| matches!(c, 0x20 | 0x09 | 0x22));
    if !needs_quote {
        out.extend_from_slice(arg);
        return;
    }
    out.push(0x22);
    let mut backslashes = 0usize;
    for c in arg {
        match c {
            0x5c => backslashes += 1,
            0x22 => {
                out.extend(std::iter::repeat_n(0x5c, backslashes * 2 + 1));
                out.push(0x22);
                backslashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n(0x5c, backslashes));
                backslashes = 0;
                out.push(*c);
            }
        }
    }
    out.extend(std::iter::repeat_n(0x5c, backslashes * 2));
    out.push(0x22);
}

#[cfg(any(windows, test))]
fn windows_command_line(args: &[Vec<u16>]) -> Vec<u16> {
    let mut out = Vec::new();
    for (index, arg) in args.iter().enumerate() {
        if index > 0 {
            out.push(0x20);
        }
        quote_windows_arg(arg, &mut out);
    }
    out.push(0);
    out
}

// Windows environment block: name=value pairs, NUL separated,
// double NUL terminated, sorted case-insensitively by name as
// CreateProcess requires. Names compare on their uppercase
// form; the original spelling is kept in the block.
#[cfg(any(windows, test))]
fn windows_env_block(mut pairs: Vec<(Vec<u16>, Vec<u16>)>) -> Vec<u16> {
    pairs.sort_by(|a, b| {
        let upper = |name: &[u16]| name.iter().map(|c| char::from_u32(*c as u32).map_or(*c, |ch| ch.to_ascii_uppercase() as u16)).collect::<Vec<_>>();
        upper(&a.0).cmp(&upper(&b.0))
    });
    let mut out = Vec::new();
    for (name, value) in &pairs {
        out.extend_from_slice(name);
        out.push(0x3d);
        out.extend_from_slice(value);
        out.push(0);
    }
    out.push(0);
    out
}

/// What the worker may still reach at OS level after hardening.
/// Read roots are the classpath and bootclasspath entries;
/// write roots are the in-process sandbox allow roots plus
/// the worker cwd.
/// Network syscalls and TCP connect exist only when
/// `net_allowed`; `net_ports` empty with network allowed means
/// any port (an allow-host without a port, or an allowlisted
/// socket native), otherwise Landlock restricts TCP connect to
/// exactly those ports and TCP bind is always denied.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct HardenRequest {
    pub read_roots: Vec<std::path::PathBuf>,
    pub write_roots: Vec<std::path::PathBuf>,
    pub net_allowed: bool,
    pub net_ports: Vec<u16>,
    /// Windows only: handle value of the broker's job object,
    /// inherited by the worker so it can prove assignment to
    /// that exact job before guest code runs. Required on
    /// Windows; `harden_worker` takes ownership of the handle
    /// and closes the worker's copy after the proof, so the
    /// broker's handle stays the one that owns the job (and
    /// kill-on-job-close). Ignored on Unix.
    pub job_handle: Option<usize>,
}

/// Named result of worker hardening, printed by the broker in
/// the isolation line. Values carry no spaces: for example
/// `landlock=applied-abi8`, `landlock=unavailable-enosys`,
/// `seccomp=allowlist-net-off`, `seccomp=unavailable-macos`,
/// `uid=nobody`, `uid=mapped-root`, `uid=host`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkerHardening {
    pub landlock: String,
    pub seccomp: String,
    pub uid: String,
    pub job: String,
}

impl WorkerHardening {
    pub fn report(&self) -> String {
        format!("landlock={} seccomp={} uid={} job={}", self.landlock, self.seccomp, self.uid, self.job)
    }
}

/// One worker result frame: exit code, trap kind name (`-` when
/// none), and the in-process sandbox counters at exit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerResult {
    pub exit_code: i32,
    pub trap: Option<SandboxTrapKind>,
    pub stats: Option<SandboxStats>,
}

const MAX_FRAME_BYTES: usize = 4096;

fn trap_kind(name: &str) -> Option<Option<SandboxTrapKind>> {
    use SandboxTrapKind::*;
    Some(match name {
        "-" => None,
        "fuel" => Some(Fuel),
        "deadline" => Some(Deadline),
        "heap" => Some(Heap),
        "stack" => Some(Stack),
        "output" => Some(Output),
        "file" => Some(File),
        "net" => Some(Net),
        "process" => Some(Process),
        "env" => Some(Env),
        "thread" => Some(Thread),
        "unsafe" => Some(Unsafe),
        "host" => Some(Host),
        "unclassified" => Some(Unclassified),
        "quota" => Some(Quota),
        _ => return None,
    })
}

pub fn encode_result(result: &WorkerResult) -> String {
    let trap = result.trap.map_or("-", |kind| kind.name());
    match result.stats {
        Some(s) => format!(
            "RESULT exit={} trap={} native_calls={} denied={} traps={} output_bytes={} file_opens={} socket_opens={} threads_started={} fuel_steps={}\n",
            result.exit_code, trap, s.native_calls, s.denied, s.traps, s.output_bytes, s.file_opens, s.socket_opens, s.threads_started, s.fuel_steps
        ),
        None => format!("RESULT exit={} trap={} stats=none\n", result.exit_code, trap),
    }
}

/// Strict frame decode: every field named, no defaults, unknown
/// fields and oversized frames fail by name. The worker is
/// untrusted once guest code has run in it, so its frame is
/// parsed like hostile input.
pub fn decode_result(line: &str) -> Result<WorkerResult, String> {
    if line.len() > MAX_FRAME_BYTES {
        return Err(format!("worker result frame is {} bytes, over the {} byte limit", line.len(), MAX_FRAME_BYTES));
    }

    let mut fields = line.trim_end().split(' ');
    if fields.next() != Some("RESULT") {
        return Err("worker result frame does not start with RESULT".to_string());
    }

    let mut exit_code = None;
    let mut trap = None;
    let mut stats = SandboxStats::default();
    let mut have_stats = false;
    let mut no_stats = false;
    for field in fields {
        let Some((name, value)) = field.split_once('=') else {
            return Err(format!("worker result field '{}' is not name=value", field));
        };
        let number = |value: &str| value.parse::<u64>().map_err(|_| format!("worker result field '{}' is not a number", field));
        match name {
            "exit" => exit_code = Some(value.parse::<i32>().map_err(|_| format!("worker result field '{}' is not a number", field))?),
            "trap" => trap = Some(trap_kind(value).ok_or_else(|| format!("worker result trap '{}' is not a known kind", value))?),
            "stats" if value == "none" => no_stats = true,
            "native_calls" => { stats.native_calls = number(value)?; have_stats = true; }
            "denied" => { stats.denied = number(value)?; have_stats = true; }
            "traps" => { stats.traps = number(value)?; have_stats = true; }
            "output_bytes" => { stats.output_bytes = number(value)?; have_stats = true; }
            "file_opens" => { stats.file_opens = number(value)?; have_stats = true; }
            "socket_opens" => { stats.socket_opens = number(value)?; have_stats = true; }
            "threads_started" => { stats.threads_started = number(value)?; have_stats = true; }
            "fuel_steps" => { stats.fuel_steps = number(value)?; have_stats = true; }
            _ => return Err(format!("worker result field '{}' is unknown", name)),
        }
    }

    match (exit_code, trap) {
        (Some(exit_code), Some(trap)) if have_stats != no_stats => Ok(WorkerResult { exit_code, trap, stats: have_stats.then_some(stats) }),
        _ => Err("worker result frame is missing exit, trap, or stats fields".to_string()),
    }
}

/// Read one protocol line with a hard cap, so a hostile worker
/// cannot make the broker buffer without bound.
pub fn read_frame(reader: &mut impl BufRead) -> Result<Option<String>, String> {
    let mut line = String::new();
    let read = reader.by_ref().take(MAX_FRAME_BYTES as u64 + 1).read_line(&mut line).map_err(|e| format!("worker IPC read failed: {}", e))?;
    if read == 0 {
        return Ok(None);
    }
    if line.len() > MAX_FRAME_BYTES {
        return Err(format!("worker IPC frame is over the {} byte limit", MAX_FRAME_BYTES));
    }
    Ok(Some(line))
}

#[cfg(any(unix, windows))]
enum BrokerStatus {
    Exited(i32),
    #[cfg(unix)]
    Signaled(i32),
}

#[cfg(any(unix, windows))]
fn temp_work_dir() -> Result<std::path::PathBuf, String> {
    let base = std::env::temp_dir();
    for attempt in 0..100u32 {
        let dir = base.join(format!("dalvikvm-sandbox-{}-{}", std::process::id(), attempt));
        match create_work_dir(&dir) {
            Ok(()) => return Ok(dir),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(format!("sandbox work dir create failed: {}", e)),
        }
    }
    Err("sandbox work dir create failed: no free name".to_string())
}

#[cfg(unix)]
fn create_work_dir(dir: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::create_dir(dir)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(windows)]
fn create_work_dir(dir: &std::path::Path) -> std::io::Result<()> {
    windows::create_work_dir(dir)
}

#[cfg(any(unix, windows))]
fn forward_output(mut from: impl Read + Send + 'static, mut to: impl Write + Send + 'static, counter: std::sync::Arc<std::sync::atomic::AtomicU64>, cap: u64, over: std::sync::Arc<std::sync::atomic::AtomicBool>) -> std::thread::JoinHandle<()> {
    std::thread::spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            match from.read(&mut buf) {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    let total = counter.fetch_add(n as u64, std::sync::atomic::Ordering::Relaxed) + n as u64;
                    if total > cap {
                        over.store(true, std::sync::atomic::Ordering::Relaxed);
                        break;
                    }
                    if to.write_all(&buf[..n]).is_err() || to.flush().is_err() {
                        break;
                    }
                }
            }
        }
    })
}

// Shared broker contract for every platform worker: output
// forwarding under one cap, START/READY handshake, RUNNING
// starts the deadline clock, one RESULT frame, deadline or
// output kill through the platform kill closure, and named
// errors for malformed frames or a worker death with no
// result. Platform code only spawns the worker, applies its
// OS limits before guest code can run, and maps its wait
// status into BrokerStatus.
#[cfg(any(unix, windows))]
#[allow(clippy::too_many_arguments)]
fn broker_loop(
    request: &BrokerRequest,
    stdout: impl Read + Send + 'static,
    stderr: impl Read + Send + 'static,
    ipc_read: impl Read + Send + 'static,
    mut ipc_write: impl Write,
    mut try_wait: impl FnMut() -> Result<Option<BrokerStatus>, String>,
    mut kill: impl FnMut(),
    isolation_suffix: &str,
) -> Result<i32, String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    let limits = request.limits;
    let counter = Arc::new(AtomicU64::new(0));
    let over_cap = Arc::new(AtomicBool::new(false));
    let out_thread = forward_output(stdout, std::io::stdout(), Arc::clone(&counter), request.output_cap, Arc::clone(&over_cap));
    let err_thread = forward_output(stderr, std::io::stderr(), Arc::clone(&counter), request.output_cap, Arc::clone(&over_cap));

    let mut ipc = std::io::BufReader::new(ipc_read);
    let handshake = (|| -> Result<(), String> {
        ipc_write.write_all(b"START\n").map_err(|e| format!("worker IPC write failed: {}", e))?;
        match read_frame(&mut ipc)? {
            Some(line) if line == "READY\n" => Ok(()),
            Some(line) => Err(format!("worker handshake frame '{}' is not READY", line.trim())),
            None => Err("worker closed IPC before READY".to_string()),
        }
    })();
    if let Err(message) = handshake {
        kill();
        while try_wait()?.is_none() {
            std::thread::sleep(Duration::from_millis(5));
        }
        let _ = out_thread.join();
        let _ = err_thread.join();
        return Err(message);
    }

    // Frames after READY arrive on a reader thread: RUNNING
    // starts the broker deadline clock (dex loading is not
    // guest time; the CPU limit bounds a hostile parse), and
    // RESULT carries the exit frame. A malformed frame is a
    // named broker error once the worker is reaped.
    let (frame_tx, frame_rx) = std::sync::mpsc::channel::<Result<Option<String>, String>>();
    let ipc_thread = std::thread::spawn(move || loop {
        match read_frame(&mut ipc) {
            Ok(Some(line)) => {
                if frame_tx.send(Ok(Some(line))).is_err() {
                    break;
                }
            }
            other => {
                let _ = frame_tx.send(other);
                break;
            }
        }
    });

    let broker_started = Instant::now();
    let mut kill_at: Option<Instant> = None;
    let mut running_report: Option<String> = None;
    let mut result: Option<WorkerResult> = None;
    let mut frame_error: Option<String> = None;
    let mut killed_for: Option<&str> = None;
    // One frame handler for both drain points. Only the first
    // RUNNING starts the deadline clock: a guest that escapes
    // the in-process policy far enough to write the IPC channel
    // must not extend its own deadline or forge a second result.
    macro_rules! handle_frame {
        ($frame:expr, $start_clock:expr) => {
            match $frame {
                Ok(Some(line)) if line == "RUNNING\n" || line.starts_with("RUNNING ") => {
                    if running_report.is_some() {
                        frame_error = Some("worker sent a second RUNNING frame".to_string());
                    } else {
                        running_report = Some(line.trim().trim_start_matches("RUNNING").trim().to_string());
                        if $start_clock {
                            kill_at = request.deadline.map(|d| Instant::now() + d + Duration::from_millis(250));
                        }
                    }
                }
                Ok(Some(line)) => match decode_result(&line) {
                    Ok(decoded) if result.is_none() => result = Some(decoded),
                    Ok(_) => frame_error = Some("worker sent a second RESULT frame".to_string()),
                    Err(message) => frame_error = Some(message),
                },
                Ok(None) => {}
                Err(message) => frame_error = Some(message),
            }
        };
    }
    let status = loop {
        while let Ok(frame) = frame_rx.try_recv() {
            handle_frame!(frame, true);
        }
        if over_cap.load(Ordering::Relaxed) && killed_for.is_none() {
            killed_for = Some("output");
            kill();
        }
        if let Some(at) = kill_at && Instant::now() >= at && killed_for.is_none() {
            killed_for = Some("deadline");
            kill();
        }
        match try_wait()? {
            Some(status) => break status,
            None => std::thread::sleep(Duration::from_millis(5)),
        }
    };
    let _ = out_thread.join();
    let _ = err_thread.join();
    let _ = ipc_thread.join();
    while let Ok(frame) = frame_rx.try_recv() {
        handle_frame!(frame, false);
    }
    let _ = kill_at;
    if request.show_stats {
        let report = running_report.as_deref().filter(|r| !r.is_empty()).unwrap_or("landlock=unknown seccomp=unknown uid=unknown job=unknown");
        eprintln!("dalvikvm: sandbox isolation {} {}", report, isolation_suffix);
    }
    if let Some(message) = frame_error {
        return Err(message);
    }

    if let Some(kind) = killed_for {
        let detail = if kind == "output" {
            format!("worker output exceeded the {} byte cap and the worker was killed", request.output_cap)
        } else {
            "worker exceeded the deadline in a blocking call and was killed".to_string()
        };
        eprintln!("dalvikvm: sandbox trap ({}): {}", kind, detail);
        if request.show_stats {
            eprintln!("dalvikvm: sandbox stats unavailable: worker killed");
        }
        return Ok(1);
    }

    #[cfg(unix)]
    if let BrokerStatus::Signaled(signal) = status {
        let name = match signal {
            9 => "SIGKILL",
            11 => "SIGSEGV",
            6 => "SIGABRT",
            24 => "SIGXCPU",
            25 => "SIGXFSZ",
            _ => "signal",
        };
        let hint = match signal {
            // RLIMIT_CPU with soft == hard kills with SIGKILL
            // at the limit; name it when the timing matches.
            9 if broker_started.elapsed() >= Duration::from_secs(limits.cpu_seconds).saturating_sub(Duration::from_millis(200)) => format!(" (CPU limit {}s)", limits.cpu_seconds),
            24 => format!(" (CPU limit {}s)", limits.cpu_seconds),
            25 => format!(" (file size limit {} bytes)", limits.file_size_bytes),
            6 | 11 => format!(" (memory limit {} bytes may have been hit)", limits.memory_bytes),
            _ => String::new(),
        };
        eprintln!("dalvikvm: sandbox worker died by {}{}{}", name, if name == "signal" { format!(" {}", signal) } else { String::new() }, hint);
        return Ok(1);
    }

    #[cfg(windows)]
    let BrokerStatus::Exited(code) = status;

    #[cfg(not(windows))]
    let code = match status {
        BrokerStatus::Exited(code) => code,

        // The signal path above returns first; this arm only
        // keeps the match exhaustive on Unix.
        #[cfg(unix)]
        BrokerStatus::Signaled(_) => return Err("worker exited with an unknown status".to_string()),
    };
    match result {
        Some(result) => {
            if result.exit_code != code {
                return Err(format!("worker result exit {} does not match process exit {}", result.exit_code, code));
            }
            if request.show_stats {
                match result.stats {
                    Some(s) => eprintln!("dalvikvm: sandbox stats native_calls={} denied={} traps={} output_bytes={} file_opens={} socket_opens={} threads_started={} fuel_steps={}", s.native_calls, s.denied, s.traps, s.output_bytes, s.file_opens, s.socket_opens, s.threads_started, s.fuel_steps),
                    None => eprintln!("dalvikvm: sandbox stats unavailable: worker sent none"),
                }
            }
            Ok(code)
        }
        None => {
            // A Job Object CPU limit terminates the worker with
            // no result frame; name it when the timing matches,
            // the same hint the Unix signal path gives.
            let cpu_hint = if broker_started.elapsed() >= Duration::from_secs(limits.cpu_seconds).saturating_sub(Duration::from_millis(200)) {
                format!("; CPU limit {}s may have been hit", limits.cpu_seconds)
            } else {
                String::new()
            };
            Err(format!("sandbox worker died without a result frame (exit code {}; memory limit {} bytes may have been hit{})", code, limits.memory_bytes, cpu_hint))
        }
    }
}

#[cfg(unix)]
mod unix {
    use super::*;
    use std::io::{BufReader, Write};
    use std::os::unix::io::FromRawFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::process::{Command, Stdio};

    // rlimit resource ids and prctl options are stable kernel ABI
    // on Linux; macOS shares the rlimit ids used here except
    // RLIMIT_AS, which it calls RLIMIT_RSS with the same number.
    const RLIMIT_CPU: i32 = 0;
    const RLIMIT_FSIZE: i32 = 1;
    const RLIMIT_CORE: i32 = 4;
    const RLIMIT_NOFILE: i32 = 7;
    const RLIMIT_AS: i32 = 9;

    #[repr(C)]
    struct RLimit {
        cur: u64,
        max: u64,
    }

    unsafe extern "C" {
        fn setrlimit(resource: i32, limit: *const RLimit) -> i32;
        fn setsid() -> i32;
        fn dup(old: i32) -> i32;
        fn dup2(old: i32, new: i32) -> i32;
        fn kill(pid: i32, signal: i32) -> i32;
        fn close(fd: i32) -> i32;
        fn write(fd: i32, buf: *const core::ffi::c_void, count: usize) -> isize;
        fn getuid() -> u32;
        fn getgid() -> u32;
        #[cfg(target_os = "linux")]
        fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
        #[cfg(target_os = "linux")]
        fn unshare(flags: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn fork() -> i32;
        #[cfg(target_os = "linux")]
        fn waitpid(pid: i32, status: *mut i32, options: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn getpid() -> i32;
        #[cfg(target_os = "linux")]
        fn _exit(code: i32) -> !;
        #[cfg(target_os = "linux")]
        fn mount(source: *const core::ffi::c_char, target: *const core::ffi::c_char, fstype: *const core::ffi::c_char, flags: usize, data: *const core::ffi::c_char) -> i32;
        #[cfg(target_os = "linux")]
        fn open(path: *const core::ffi::c_char, flags: i32, ...) -> i32;
        #[cfg(target_os = "linux")]
        fn chown(path: *const core::ffi::c_char, owner: u32, group: u32) -> i32;
        #[cfg(target_os = "linux")]
        fn signal(signum: i32, handler: usize) -> usize;
        #[cfg(target_os = "linux")]
        fn pipe2(fds: *mut i32, flags: i32) -> i32;
    }

    // Namespace result mask written by the pre_exec child to the
    // broker on fd 9 before exec. Bits name what actually
    // applied; the broker prints them in the isolation line.
    pub(crate) const NS_USER: u16 = 1 << 0;
    pub(crate) const NS_UIDMAP: u16 = 1 << 1;
    pub(crate) const NS_MOUNT: u16 = 1 << 2;
    pub(crate) const NS_NET: u16 = 1 << 3;
    pub(crate) const NS_PID: u16 = 1 << 4;
    pub(crate) const NS_UTS: u16 = 1 << 5;
    pub(crate) const NS_IPC: u16 = 1 << 6;
    pub(crate) const NS_PROC_MASK: u16 = 1 << 7;
    pub(crate) const NS_SYS_MASK: u16 = 1 << 8;

    pub(crate) fn namespace_names(mask: u16) -> String {
        let mut names = Vec::new();
        if mask & NS_USER != 0 {
            names.push(if mask & NS_UIDMAP != 0 { "user+uidmap" } else { "user-nomap" });
        }
        for (bit, name) in [(NS_MOUNT, "mount"), (NS_NET, "net"), (NS_PID, "pid"), (NS_UTS, "uts"), (NS_IPC, "ipc"), (NS_PROC_MASK, "proc-mask"), (NS_SYS_MASK, "sys-mask")] {
            if mask & bit != 0 {
                names.push(name);
            }
        }
        if names.is_empty() { "none".to_string() } else { names.join(",") }
    }

    // Write one uid/gid map line source file in the forked child.
    // Stack buffers only: pre_exec runs after fork in a process
    // that may have other threads, so no allocation here.
    #[cfg(target_os = "linux")]
    fn write_map_file(path: &core::ffi::CStr, inside: u32, outside: u32) -> bool {
        let mut buf = [0u8; 32];
        let mut len = 0usize;
        for value in [inside, outside, 1] {
            let mut digits = [0u8; 10];
            let mut count = 0usize;
            let mut rest = value;
            loop {
                digits[count] = b'0' + (rest % 10) as u8;
                count += 1;
                rest /= 10;
                if rest == 0 {
                    break;
                }
            }
            while count > 0 {
                count -= 1;
                buf[len] = digits[count];
                len += 1;
            }
            buf[len] = b' ';
            len += 1;
        }
        buf[len - 1] = b'\n';
        // SAFETY: path is a NUL-terminated static byte string and
        // buf is live for the write; O_WRONLY is 1 on Linux.
        unsafe {
            let fd = open(path.as_ptr().cast(), 1);
            if fd < 0 {
                return false;
            }
            let written = write(fd, buf.as_ptr().cast(), len);
            close(fd);
            written == len as isize
        }
    }

    #[cfg(target_os = "linux")]
    fn write_deny_setgroups() {
        // SAFETY: static NUL-terminated path and literal buffer.
        unsafe {
            let fd = open(c"/proc/self/setgroups".as_ptr(), 1);
            if fd >= 0 {
                write(fd, b"deny".as_ptr().cast(), 4);
                close(fd);
            }
        }
    }

    // Best-effort namespace setup in the forked child before
    // exec. Returns the applied mask. The pid namespace needs a
    // second fork: unshare(CLONE_NEWPID) only affects children,
    // so the child becomes pid 1 under a shim parent that waits
    // and mirrors its exit status or signal to the broker. The
    // shim never returns from this function.
    #[cfg(target_os = "linux")]
    fn setup_namespaces(net_allowed: bool, uid: u32, gid: u32) -> u16 {
        const CLONE_NEWNS: i32 = 0x0002_0000;
        const CLONE_NEWUTS: i32 = 0x0400_0000;
        const CLONE_NEWIPC: i32 = 0x0800_0000;
        const CLONE_NEWUSER: i32 = 0x1000_0000;
        const CLONE_NEWPID: i32 = 0x2000_0000;
        const CLONE_NEWNET: i32 = 0x4000_0000;
        let mut mask = 0u16;
        // SAFETY: unshare/mount/fork/waitpid with static paths in
        // the forked child; every failure is best-effort and only
        // clears its mask bit. The shim closes the IPC and status
        // fds so broker EOF follows the worker, then waits.
        unsafe {
            if unshare(CLONE_NEWUSER) == 0 {
                mask |= NS_USER;
                write_deny_setgroups();
                let gid_ok = write_map_file(c"/proc/self/gid_map", 0, gid);
                let uid_ok = write_map_file(c"/proc/self/uid_map", 0, uid);
                if gid_ok && uid_ok {
                    mask |= NS_UIDMAP;
                }
            }
            let mut flags = CLONE_NEWNS | CLONE_NEWUTS | CLONE_NEWIPC;
            if !net_allowed {
                flags |= CLONE_NEWNET;
            }
            if unshare(flags) == 0 {
                mask |= NS_MOUNT | NS_UTS | NS_IPC;
                if !net_allowed {
                    mask |= NS_NET;
                }
            } else {
                for (flag, bit) in [(CLONE_NEWNS, NS_MOUNT), (CLONE_NEWUTS, NS_UTS), (CLONE_NEWIPC, NS_IPC), (CLONE_NEWNET, NS_NET)] {
                    if net_allowed && flag == CLONE_NEWNET {
                        continue;
                    }
                    if unshare(flag) == 0 {
                        mask |= bit;
                    }
                }
            }
            if unshare(CLONE_NEWPID) == 0 {
                let child = fork();
                if child == 0 {
                    mask |= NS_PID;
                } else if child > 0 {
                    // Close every inherited fd: the shim holding
                    // the std exec-error pipe would block spawn
                    // until the worker exits, and holding IPC or
                    // output pipes would block broker EOF. The
                    // open-file rlimit bounds the range.
                    for fd in 1..256 {
                        close(fd);
                    }
                    let mut status = 0i32;
                    loop {
                        if waitpid(child, &mut status, 0) >= 0 {
                            break;
                        }
                        if std::io::Error::last_os_error().raw_os_error() != Some(4) {
                            _exit(1);
                        }
                    }
                    if status & 0x7f == 0 {
                        _exit((status >> 8) & 0xff);
                    }
                    let signum = status & 0x7f;
                    // Reset to default first: the Rust runtime
                    // catches SIGSEGV/SIGABRT for stack-overflow
                    // reporting, and a caught re-raise would exit
                    // 128+signal instead of dying by the signal
                    // the broker names.
                    signal(signum, 0);
                    kill(getpid(), signum);
                    _exit(128 + signum);
                }
            }
            if mask & NS_MOUNT != 0 {
                // MS_REC|MS_PRIVATE: worker mounts never propagate
                // to the host. Empty tmpfs over /proc and /sys
                // removes environ, fd, and host device views.
                mount(std::ptr::null(), c"/".as_ptr(), std::ptr::null(), 0x4000 | 0x4_0000, std::ptr::null());
                let mask_flags = 0x2 | 0x4 | 0x8; // MS_NOSUID|MS_NODEV|MS_NOEXEC
                if mount(c"tmpfs".as_ptr(), c"/proc".as_ptr(), c"tmpfs".as_ptr(), mask_flags, c"mode=755,size=1048576".as_ptr()) == 0 {
                    mask |= NS_PROC_MASK;
                }
                if mount(c"tmpfs".as_ptr(), c"/sys".as_ptr(), c"tmpfs".as_ptr(), mask_flags, c"mode=755,size=1048576".as_ptr()) == 0 {
                    mask |= NS_SYS_MASK;
                }
            }
            if uid == 0 && mask & NS_USER == 0 {
                // Host root without a user namespace: the worker
                // drops to nobody after loading, so hand it the
                // empty cwd first.
                chown(c".".as_ptr(), 65534, 65534);
            }
        }
        mask
    }

    fn set_limit(resource: i32, value: u64) -> Result<(), String> {
        let limit = RLimit { cur: value, max: value };
        // SAFETY: limit points to a live RLimit for the call.
        if unsafe { setrlimit(resource, &limit) } != 0 {
            return Err(format!("setrlimit({}) failed: {}", resource, std::io::Error::last_os_error()));
        }
        Ok(())
    }

    fn kill_group(pid: u32) {
        // SAFETY: negative pid targets the worker process group,
        // created by setsid in pre_exec; SIGKILL is 9 on Unix.
        unsafe { kill(-(pid as i32), 9) };
    }

    /// Run one disposable worker and return the broker exit code.
    /// Named errors print to stderr and return 1; a clean worker
    /// exit code is mirrored.
    pub fn run_broker(request: BrokerRequest) -> i32 {
        match broker(request) {
            Ok(code) => code,
            Err(message) => {
                eprintln!("dalvikvm: sandbox isolation failed: {}", message);
                1
            }
        }
    }

    fn broker(request: BrokerRequest) -> Result<i32, String> {
        let exe = std::env::current_exe().map_err(|e| format!("cannot find own executable for worker: {}", e))?;
        let work_dir = temp_work_dir()?;
        let result = broker_in(request, &exe, &work_dir);
        let _ = std::fs::remove_dir_all(&work_dir);
        result
    }

    fn broker_in(request: BrokerRequest, exe: &std::path::Path, work_dir: &std::path::Path) -> Result<i32, String> {
        let (broker_side, worker_side) = UnixStream::pair().map_err(|e| format!("worker IPC socketpair failed: {}", e))?;
        let limits = request.limits;

        let mut command = Command::new(exe);
        command
            .arg("--sandbox-worker")
            .args(&request.worker_args)
            .current_dir(work_dir)
            .env_clear()
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for name in &request.allow_env {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        if let Some(threads) = std::env::var_os("DALVIKVM_THREADS") {
            command.env("DALVIKVM_THREADS", threads);
        }

        let worker_fd = {
            use std::os::unix::io::AsRawFd;
            worker_side.as_raw_fd()
        };
        // Namespace status pipe: the pre_exec child writes the
        // applied mask (u16) on fd 9 before exec; both ends are
        // close-on-exec so the worker itself never holds them.
        let mut status_fds = [-1i32; 2];
        #[cfg(target_os = "linux")]
        // SAFETY: status_fds is a live two-element array; flags
        // is O_CLOEXEC.
        if unsafe { pipe2(status_fds.as_mut_ptr(), 0o2000000) } != 0 {
            return Err(format!("worker status pipe failed: {}", std::io::Error::last_os_error()));
        }
        let (status_read, status_write) = (status_fds[0], status_fds[1]);
        let net_allowed = request.net_allowed;
        // SAFETY: pre_exec runs in the forked child before exec and
        // only calls async-signal-safe libc entry points: setsid,
        // dup2 of the IPC socket onto fd 3 and the status pipe
        // onto fd 9, setrlimit, prctl, and the namespace setup
        // (unshare, map writes, fork shim, mount) with stack
        // buffers and static paths only.
        unsafe {
            command.pre_exec(move || {
                if setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if dup2(worker_fd, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if worker_fd != 3 {
                    close(worker_fd);
                }
                #[cfg(target_os = "linux")]
                {
                    if dup2(status_write, 9) < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    if status_write != 9 {
                        close(status_write);
                    }
                    close(status_read);
                }
                for (resource, value) in [(RLIMIT_AS, limits.memory_bytes), (RLIMIT_CPU, limits.cpu_seconds), (RLIMIT_FSIZE, limits.file_size_bytes), (RLIMIT_NOFILE, limits.open_files), (RLIMIT_CORE, 0)] {
                    let limit = RLimit { cur: value, max: value };
                    if setrlimit(resource, &limit) != 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                #[cfg(target_os = "linux")]
                if prctl(38, 1, 0, 0, 0) != 0 {
                    // PR_SET_NO_NEW_PRIVS: exec of a setuid helper
                    // by an escaped guest gains nothing.
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                {
                    let mask = setup_namespaces(net_allowed, getuid(), getgid());
                    let bytes = mask.to_le_bytes();
                    write(9, bytes.as_ptr().cast(), bytes.len());
                    close(9);
                }
                #[cfg(not(target_os = "linux"))]
                let _ = (status_read, status_write, net_allowed);
                Ok(())
            });
        }

        let mut child = command.spawn().map_err(|e| format!("worker spawn failed: {}", e))?;
        drop(worker_side);
        // The mask was written before exec, so it is already
        // buffered; a missing mask is a named broker error, not
        // a silent "no namespaces" claim.
        let namespace_mask = {
            #[cfg(target_os = "linux")]
            {
                use std::os::unix::io::FromRawFd;
                // SAFETY: status_read is the broker end of the
                // status pipe, owned here exactly once; the write
                // end copy in this process closes first so a dead
                // child yields EOF instead of a hang.
                // SAFETY: status_write is this process's copy of
                // the pipe write end, closed exactly once here.
                unsafe { close(status_write) };
                // SAFETY: status_read ownership moves to the
                // File exactly once and closes on drop.
                let mut pipe = unsafe { std::fs::File::from_raw_fd(status_read) };
                let mut bytes = [0u8; 2];
                match pipe.read_exact(&mut bytes) {
                    Ok(()) => u16::from_le_bytes(bytes),
                    Err(e) => {
                        kill_group(child.id());
                        let _ = child.wait();
                        return Err(format!("worker namespace status read failed: {}", e));
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            0u16
        };

        let pid = child.id();
        let stdout = child.stdout.take().expect("piped stdout");
        let stderr = child.stderr.take().expect("piped stderr");
        let ipc_read = broker_side.try_clone().map_err(|e| format!("worker IPC clone failed: {}", e))?;
        let suffix = format!("namespaces={}", namespace_names(namespace_mask));
        let mut child = child;
        broker_loop(
            &request,
            stdout,
            stderr,
            ipc_read,
            broker_side,
            move || match child.try_wait() {
                Ok(Some(status)) => Ok(Some(match status.signal() {
                    Some(signal) => BrokerStatus::Signaled(signal),
                    None => BrokerStatus::Exited(status.code().unwrap_or(1)),
                })),
                Ok(None) => Ok(None),
                Err(e) => Err(format!("worker wait failed: {}", e)),
            },
            move || kill_group(pid),
            &suffix,
        )
    }

    /// Worker side of the handshake. Fails by name when fd 3 is
    /// not a broker socket, so the reserved flag alone never runs
    /// guest code. Returns the stream for the result frame.
    pub fn worker_handshake() -> Result<UnixStream, String> {
        // SAFETY: dup validates fd 3 before ownership exists, so
        // the flag alone fails by name instead of owning an
        // invalid fd; the returned stream owns only the dup.
        let fd = unsafe { dup(3) };
        if fd < 0 {
            return Err("worker IPC closed before START: --sandbox-worker needs the isolation broker".to_string());
        }
        // SAFETY: fd is the fresh dup above, owned exactly once.
        let stream = unsafe { UnixStream::from_raw_fd(fd) };
        let mut reader = BufReader::new(stream.try_clone().map_err(|e| format!("worker IPC clone failed: {}", e))?);
        match read_frame(&mut reader)? {
            Some(line) if line == "START\n" => {}
            Some(line) => return Err(format!("worker handshake frame '{}' is not START", line.trim())),
            None => return Err("worker IPC closed before START: --sandbox-worker needs the isolation broker".to_string()),
        }
        let mut stream = stream;
        stream.write_all(b"READY\n").map_err(|e| format!("worker IPC write failed: {}", e))?;
        Ok(stream)
    }

    /// Apply the worker's own limits again from inside, for the
    /// embedder path and as a belt over the broker's pre_exec set.
    pub fn apply_limits(limits: &SandboxLimits) -> Result<(), String> {
        set_limit(RLIMIT_AS, limits.memory_bytes)?;
        set_limit(RLIMIT_CPU, limits.cpu_seconds)?;
        set_limit(RLIMIT_FSIZE, limits.file_size_bytes)?;
        set_limit(RLIMIT_NOFILE, limits.open_files)?;
        set_limit(RLIMIT_CORE, 0)
    }

    // Seccomp allowlist: default EPERM, arch checked first so a
    // foreign-arch or x32 syscall number cannot alias an allowed
    // one. Only syscalls the worker needs after loading are
    // allowed; exec, ptrace, mount, module, reboot, keyring,
    // bpf, cross-process memory, handle-based open, io_uring,
    // and every other unlisted syscall fail with EPERM, visibly,
    // instead of taking the worker down unnamed. Argument checks
    // in the filter: clone only for threads (no new namespaces),
    // prctl only for thread naming, tgkill only to this process,
    // mmap/mprotect never writable+executable together, socket
    // only inet/inet6/unix/netlink and never raw. clone3 and
    // openat2 return ENOSYS so glibc falls back to the checked
    // clone and openat forms instead of failing thread creation.
    // Socket syscalls are in the list only when the policy
    // allows network; Landlock and the net namespace are the
    // other two network layers. sendto is always allowed: the
    // broker IPC stream is a Unix socket and its result frame
    // is written after the filter installs, while socket
    // creation itself stays denied with network off.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    pub(crate) mod syscalls {
        pub const AUDIT_ARCH: u32 = 0xc000_003e;
        pub const CLONE: u32 = 56;
        pub const CLONE3: u32 = 435;
        pub const OPENAT2: u32 = 437;
        pub const PRCTL: u32 = 157;
        pub const TGKILL: u32 = 234;
        pub const MMAP: u32 = 9;
        pub const MPROTECT: u32 = 10;
        pub const SOCKET: u32 = 41;
        pub const ARCH_PRCTL: Option<u32> = Some(158);
        // read, write, close, fstat, poll, lseek, rt_sigaction,
        // rt_sigprocmask, rt_sigreturn, ioctl, pread64, pwrite64,
        // readv, writev, access, pipe, select, sched_yield,
        // mremap, msync, mincore, madvise, dup, dup2, nanosleep,
        // getpid, sendfile, exit, uname, fcntl, flock, fsync,
        // fdatasync, truncate, ftruncate, getcwd, getuid, getgid,
        // geteuid, getegid, getppid, getrlimit, getrusage,
        // sysinfo, times, gettimeofday, arch_prctl is checked
        // separately, sigaltstack, statfs, fstatfs,
        // sched_getparam, sched_getscheduler, gettid, futex,
        // sched_setaffinity, sched_getaffinity, set_tid_address,
        // restart_syscall, fadvise64, clock_gettime,
        // clock_getres, exit_group, epoll_ctl, tgkill is checked
        // separately, utimensat, epoll_pwait, eventfd2,
        // epoll_create1, dup3, pipe2, preadv, pwritev, prlimit64,
        // getcpu, clock_nanosleep, openat, mkdirat, unlinkat,
        // symlinkat, readlinkat, fchmodat, faccessat, pselect6,
        // ppoll, set_robust_list, get_robust_list, fallocate,
        // timerfd is absent, newfstatat, fchmod is below with the
        // file family, getdents64, renameat, renameat2,
        // getrandom, copy_file_range, statx, rseq, faccessat2,
        // epoll_pwait2, futex_waitv. Sorted, unique.
        pub const ALLOWED: &[u32] = &[
            0, 1, 3, 5, 7, 8, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20, 21, 22, 23, 24, 25, 26, 27, 28, 32, 33, 35, 39, 40, 44, 60, 63, 72, 73, 74, 75, 76, 77, 79, 89, 91, 96, 97, 98, 99, 100, 102, 104, 107, 108, 110, 131, 137, 138, 143, 145, 186, 202, 203, 204, 217, 218, 219, 221, 228, 229, 230, 231, 233, 257, 258, 263, 264, 265, 266, 267, 268, 269, 270, 271, 273, 274, 280, 281, 285, 290, 291, 292, 293, 295, 296, 302, 309, 316, 318, 324, 326, 332, 334, 439, 441, 449,
        ];
        // socket is checked separately; connect, accept, sendto,
        // recvfrom, sendmsg, recvmsg, shutdown, bind, listen,
        // getsockname, getpeername, socketpair, setsockopt,
        // getsockopt, accept4, recvmmsg, sendmmsg.
        pub const ALLOWED_NET: &[u32] = &[42, 43, 45, 46, 47, 48, 49, 50, 51, 52, 53, 54, 55, 288, 299, 307];
    }
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    pub(crate) mod syscalls {
        pub const AUDIT_ARCH: u32 = 0xc000_00b7;
        pub const CLONE: u32 = 220;
        pub const CLONE3: u32 = 435;
        pub const OPENAT2: u32 = 437;
        pub const PRCTL: u32 = 167;
        pub const TGKILL: u32 = 131;
        pub const MMAP: u32 = 222;
        pub const MPROTECT: u32 = 226;
        pub const SOCKET: u32 = 198;
        pub const ARCH_PRCTL: Option<u32> = None;
        // asm-generic numbers for the same syscall set as x86_64,
        // minus the legacy forms aarch64 does not have (access,
        // select, poll, dup2, pipe, arch_prctl). Sorted, unique.
        pub const ALLOWED: &[u32] = &[
            17, 19, 20, 21, 22, 23, 24, 25, 29, 32, 34, 35, 36, 37, 38, 43, 44, 45, 46, 47, 48, 52, 53, 56, 57, 59, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 78, 79, 80, 82, 83, 88, 93, 94, 96, 98, 99, 100, 101, 113, 114, 115, 120, 121, 122, 123, 124, 128, 132, 134, 135, 139, 153, 160, 163, 165, 168, 169, 172, 173, 174, 175, 176, 177, 178, 179, 206, 214, 215, 216, 223, 227, 232, 233, 261, 276, 278, 283, 285, 291, 293, 439, 441, 449,
        ];
        pub const ALLOWED_NET: &[u32] = &[199, 200, 201, 202, 203, 204, 205, 207, 208, 209, 210, 211, 212, 242, 243, 269];
    }

    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[repr(C)]
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) struct SockFilter {
        pub(crate) code: u16,
        pub(crate) jt: u8,
        pub(crate) jf: u8,
        pub(crate) k: u32,
    }

    // Build the allowlist filter. Pure, so unit tests pin the
    // arch check, the ENOSYS fallbacks, the argument checks, and
    // that every jump lands inside the program.
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub(crate) fn seccomp_program(net_allowed: bool, pid: u32) -> Vec<SockFilter> {
        const LD_W_ABS: u16 = 0x20;
        const JEQ_K: u16 = 0x15;
        const JGE_K: u16 = 0x35;
        const AND_K: u16 = 0x54;
        const RET_K: u16 = 0x06;
        const ALLOW: u32 = 0x7fff_0000;
        const EPERM: u32 = 0x0005_0000 | 1;
        const ENOSYS: u32 = 0x0005_0000 | 38;
        // seccomp_data offsets: nr 0, arch 4, args[0] 16,
        // args[1] 24, args[2] 32 (low halves).
        let insn = |code: u16, jt: u8, jf: u8, k: u32| SockFilter { code, jt, jf, k };
        let mut program = vec![
            insn(LD_W_ABS, 0, 0, 4),
            insn(JEQ_K, 1, 0, syscalls::AUDIT_ARCH),
            insn(RET_K, 0, 0, EPERM),
            insn(LD_W_ABS, 0, 0, 0),
            // x32 and any foreign high-bit numbering: EPERM.
            insn(JGE_K, 0, 1, 0x4000_0000),
            insn(RET_K, 0, 0, EPERM),
        ];
        // Special forms: JEQ nr skips the check block on no
        // match; the block returns ALLOW or an errno.
        let mut special = |nr: u32, block: &[SockFilter]| {
            program.push(insn(JEQ_K, 0, block.len() as u8, nr));
            program.extend_from_slice(block);
        };
        special(syscalls::CLONE3, &[insn(RET_K, 0, 0, ENOSYS)]);
        special(syscalls::OPENAT2, &[insn(RET_K, 0, 0, ENOSYS)]);
        // clone: CLONE_THREAD set and no CLONE_NEW* flag.
        special(syscalls::CLONE, &[
            insn(LD_W_ABS, 0, 0, 16),
            insn(AND_K, 0, 0, 0x7e03_0080),
            insn(JEQ_K, 1, 0, 0x0001_0000),
            insn(RET_K, 0, 0, EPERM),
            insn(RET_K, 0, 0, ALLOW),
        ]);
        // prctl: PR_SET_NAME / PR_GET_NAME only.
        special(syscalls::PRCTL, &[
            insn(LD_W_ABS, 0, 0, 16),
            insn(JEQ_K, 2, 0, 15),
            insn(JEQ_K, 1, 0, 16),
            insn(RET_K, 0, 0, EPERM),
            insn(RET_K, 0, 0, ALLOW),
        ]);
        // tgkill: this process only.
        special(syscalls::TGKILL, &[
            insn(LD_W_ABS, 0, 0, 16),
            insn(JEQ_K, 1, 0, pid),
            insn(RET_K, 0, 0, EPERM),
            insn(RET_K, 0, 0, ALLOW),
        ]);
        if let Some(arch_prctl) = syscalls::ARCH_PRCTL {
            // arch_prctl: ARCH_SET_FS / ARCH_GET_FS only, the
            // TLS setup glibc does in a new thread.
            special(arch_prctl, &[
                insn(LD_W_ABS, 0, 0, 16),
                insn(JEQ_K, 2, 0, 0x1002),
                insn(JEQ_K, 1, 0, 0x1003),
                insn(RET_K, 0, 0, EPERM),
                insn(RET_K, 0, 0, ALLOW),
            ]);
        }
        // mmap/mprotect: never PROT_WRITE|PROT_EXEC together.
        for nr in [syscalls::MMAP, syscalls::MPROTECT] {
            special(nr, &[
                insn(LD_W_ABS, 0, 0, 32),
                insn(AND_K, 0, 0, 0x6),
                insn(JEQ_K, 0, 1, 0x6),
                insn(RET_K, 0, 0, EPERM),
                insn(RET_K, 0, 0, ALLOW),
            ]);
        }
        if net_allowed {
            // socket: AF_UNIX/AF_INET/AF_INET6/AF_NETLINK only
            // (netlink is getaddrinfo interface enumeration),
            // never SOCK_RAW.
            special(syscalls::SOCKET, &[
                insn(LD_W_ABS, 0, 0, 16),
                insn(JEQ_K, 4, 0, 1),
                insn(JEQ_K, 3, 0, 2),
                insn(JEQ_K, 2, 0, 10),
                insn(JEQ_K, 1, 0, 16),
                insn(RET_K, 0, 0, EPERM),
                insn(LD_W_ABS, 0, 0, 24),
                insn(AND_K, 0, 0, 0xf),
                insn(JEQ_K, 0, 1, 3),
                insn(RET_K, 0, 0, EPERM),
                insn(RET_K, 0, 0, ALLOW),
            ]);
        }
        // The accumulator still holds nr on the fallthrough path:
        // special blocks return, they never fall through.
        let mut allowed: Vec<u32> = syscalls::ALLOWED.to_vec();
        if net_allowed {
            allowed.extend_from_slice(syscalls::ALLOWED_NET);
            allowed.sort_unstable();
        }
        for (index, &nr) in allowed.iter().enumerate() {
            let remaining = u8::try_from(allowed.len() - index).expect("allowlist jump fits u8");
            program.push(insn(JEQ_K, remaining, 0, nr));
        }
        program.push(insn(RET_K, 0, 0, EPERM));
        program.push(insn(RET_K, 0, 0, ALLOW));
        program
    }

    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    fn install_seccomp_allowlist(net_allowed: bool) -> Result<String, String> {
        #[repr(C)]
        struct SockFprog {
            len: u16,
            filter: *const SockFilter,
        }
        let program = seccomp_program(net_allowed, std::process::id());
        let fprog = SockFprog { len: program.len() as u16, filter: program.as_ptr() };
        unsafe extern "C" {
            fn syscall(number: i64, ...) -> i64;
        }
        // seccomp(SECCOMP_SET_MODE_FILTER=1,
        // SECCOMP_FILTER_FLAG_TSYNC=1, fprog) applies the filter
        // to every thread, including the idle leader thread that
        // only joins the VM thread; no_new_privs was set by the
        // broker or the harden step. Syscall 317 on x86_64, 277
        // on aarch64.
        #[cfg(target_arch = "x86_64")]
        const SYS_SECCOMP: i64 = 317;
        #[cfg(target_arch = "aarch64")]
        const SYS_SECCOMP: i64 = 277;
        // SAFETY: fprog points to the live program vector for
        // the call.
        if unsafe { syscall(SYS_SECCOMP, 1u32, 1u32, &fprog as *const SockFprog) } != 0 {
            return Err(format!("seccomp install failed: {}", std::io::Error::last_os_error()));
        }
        Ok(if net_allowed { "allowlist-net-on".to_string() } else { "allowlist-net-off".to_string() })
    }

    /// Install the worker seccomp allowlist with network denied.
    /// Embedders that allow network use `harden_worker` with the
    /// full request instead. No-op success where seccomp does
    /// not exist; the isolation report names that case.
    pub fn install_seccomp() -> Result<(), String> {
        #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            install_seccomp_allowlist(false)?;
        }
        Ok(())
    }

    // Landlock handled-access masks by ABI. FS rights: execute,
    // write/read file, read dir, remove dir/file, make
    // char/dir/reg/sock/fifo/block/sym, refer (ABI 2), truncate
    // (ABI 3), ioctl dev (ABI 5). Net rights bind/connect TCP
    // arrive at ABI 4, scoped abstract-unix and signal at ABI 6.
    #[cfg(target_os = "linux")]
    pub(crate) fn landlock_handled(abi: i64) -> (u64, u64, u64, usize) {
        let mut fs = (1u64 << 13) - 1;
        if abi >= 2 {
            fs |= 1 << 13;
        }
        if abi >= 3 {
            fs |= 1 << 14;
        }
        if abi >= 5 {
            fs |= 1 << 15;
        }
        let net = if abi >= 4 { 0b11 } else { 0 };
        let scoped = if abi >= 6 { 0b11 } else { 0 };
        let attr_size = if abi >= 6 { 24 } else if abi >= 4 { 16 } else { 8 };
        (fs, net, scoped, attr_size)
    }

    #[cfg(target_os = "linux")]
    fn landlock_restrict(request: &HardenRequest) -> Result<String, String> {
        const SYS_CREATE_RULESET: i64 = 444;
        const SYS_ADD_RULE: i64 = 445;
        const SYS_RESTRICT_SELF: i64 = 446;
        const READ_FILE: u64 = 1 << 2;
        const WRITE_FILE: u64 = 1 << 1;
        const READ_DIR: u64 = 1 << 3;
        const EXECUTE: u64 = 1 << 0;
        unsafe extern "C" {
            fn syscall(number: i64, ...) -> i64;
            fn openat(dirfd: i32, path: *const core::ffi::c_char, flags: i32, ...) -> i32;
        }
        // SAFETY: the version query passes NULL attr with the
        // VERSION flag (1) and returns the ABI or -1 with errno;
        // ruleset creation passes a live attr of the ABI size;
        // path rules pass a packed attr naming an O_PATH fd
        // opened from a NUL-terminated path and closed after.
        unsafe {
            let abi = syscall(SYS_CREATE_RULESET, std::ptr::null::<u8>(), 0usize, 1u32);
            if abi < 0 {
                let error = std::io::Error::last_os_error();
                return match error.raw_os_error() {
                    // ENOSYS: kernel without Landlock.
                    // EOPNOTSUPP: Landlock disabled by LSM config.
                    Some(38) => Ok("unavailable-enosys".to_string()),
                    Some(95) => Ok("unavailable-disabled".to_string()),
                    _ => Err(format!("landlock ABI query failed: {}", error)),
                };
            }
            let (handled_fs, handled_net, scoped, attr_size) = landlock_handled(abi);
            // TCP bind is denied whenever the ABI can express it.
            // Connect is denied with no network, port-scoped when
            // every allow-host named a port, and unhandled (any
            // port, in-process host check still applies) otherwise.
            let handle_net = if abi < 4 {
                0
            } else if !request.net_allowed || !request.net_ports.is_empty() {
                handled_net
            } else {
                0b01
            };
            #[repr(C)]
            struct RulesetAttr {
                handled_fs: u64,
                handled_net: u64,
                scoped: u64,
            }
            let attr = RulesetAttr { handled_fs, handled_net: handle_net, scoped };
            let ruleset = syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, attr_size, 0u32);
            if ruleset < 0 {
                return Err(format!("landlock ruleset create failed: {}", std::io::Error::last_os_error()));
            }
            let ruleset = ruleset as i32;
            let add_path = |path: &std::path::Path, rights: u64| -> Result<(), String> {
                let Ok(text) = std::ffi::CString::new(path.as_os_str().as_encoded_bytes()) else {
                    return Ok(());
                };
                // O_PATH|O_CLOEXEC: name the hierarchy without
                // opening it for access. A path that does not
                // exist gets no rule and stays unreachable.
                let fd = openat(-100, text.as_ptr(), 0o10000000 | 0o2000000);
                if fd < 0 {
                    return Ok(());
                }
                // The kernel rejects directory rights on a
                // regular file or device with EINVAL; narrow the
                // rule to file rights there.
                let rights = {
                    use std::os::unix::io::FromRawFd;
                    // SAFETY: fd is the O_PATH descriptor just
                    // opened; ManuallyDrop keeps ownership here
                    // so the explicit close below stays the one
                    // close.
                    let file = std::mem::ManuallyDrop::new(std::fs::File::from_raw_fd(fd));
                    match file.metadata() {
                        Ok(meta) if meta.is_dir() => rights,
                        _ => rights & (READ_FILE | WRITE_FILE | EXECUTE | (1 << 14)),
                    }
                };
                #[repr(C, packed)]
                struct PathBeneath {
                    allowed: u64,
                    parent_fd: i32,
                }
                let rule = PathBeneath { allowed: rights & handled_fs, parent_fd: fd };
                let added = syscall(SYS_ADD_RULE, ruleset, 1u32, &rule as *const PathBeneath, 0u32);
                close(fd);
                if added < 0 {
                    return Err(format!("landlock rule for {} failed: {}", path.display(), std::io::Error::last_os_error()));
                }
                Ok(())
            };
            let read_rights = READ_FILE | READ_DIR;
            let write_rights = READ_FILE | WRITE_FILE | READ_DIR | (1 << 4) | (1 << 5) | (1 << 7) | (1 << 8) | (1 << 9) | (1 << 10) | (1 << 12) | (1 << 13) | (1 << 14);
            for root in &request.read_roots {
                add_path(root, read_rights)?;
            }
            for root in &request.write_roots {
                add_path(root, write_rights)?;
            }
            // System surface the VM itself needs after loading:
            // entropy and null devices, resolver and timezone
            // data, CA certificates, and shared libraries for
            // NSS dlopen during allowed DNS. Everything else,
            // including /etc/passwd and /proc, stays unreachable
            // at OS level even if in-process classification is
            // bypassed. Missing paths are skipped by add_path.
            for (path, rights) in [
                ("/dev/null", READ_FILE | WRITE_FILE),
                ("/dev/zero", READ_FILE),
                ("/dev/urandom", READ_FILE),
                ("/dev/random", READ_FILE),
                ("/etc/resolv.conf", READ_FILE),
                ("/etc/hosts", READ_FILE),
                ("/etc/nsswitch.conf", READ_FILE),
                ("/etc/localtime", READ_FILE),
                ("/usr/share/zoneinfo", read_rights),
                ("/etc/ssl/certs", read_rights),
                ("/usr/lib", read_rights | EXECUTE),
                ("/lib", read_rights | EXECUTE),
                ("/lib64", read_rights | EXECUTE),
                ("/usr/lib64", read_rights | EXECUTE),
            ] {
                add_path(std::path::Path::new(path), rights)?;
            }
            if handle_net & 0b10 != 0 {
                #[repr(C)]
                struct NetPort {
                    allowed: u64,
                    port: u64,
                }
                for &port in &request.net_ports {
                    let rule = NetPort { allowed: 0b10, port: u64::from(port) };
                    if syscall(SYS_ADD_RULE, ruleset, 2u32, &rule as *const NetPort, 0u32) < 0 {
                        return Err(format!("landlock TCP port {} rule failed: {}", port, std::io::Error::last_os_error()));
                    }
                }
            }
            if syscall(SYS_RESTRICT_SELF, ruleset, 0u32) < 0 {
                return Err(format!("landlock restrict failed: {}", std::io::Error::last_os_error()));
            }
            close(ruleset);
            Ok(format!("applied-abi{}", abi))
        }
    }

    /// Harden the worker after loading, before guest code:
    /// no-new-privileges, Landlock path and TCP rules, capability
    /// bounding-set drop, uid drop to nobody when running as host
    /// root (a mapped root inside a user namespace cannot drop
    /// to an unmapped uid and is reported as mapped-root), dumpable
    /// off, then the seccomp allowlist last so the earlier steps
    /// keep their syscalls. Unavailable mechanisms are named in
    /// the returned report, never silently claimed; a mechanism
    /// that starts and fails is a named error and no guest runs.
    pub fn harden_worker(request: &HardenRequest) -> Result<WorkerHardening, String> {
        #[cfg(target_os = "linux")]
        {
            // SAFETY: prctl option constants are stable kernel
            // ABI; PR_SET_NO_NEW_PRIVS 38, PR_SET_DUMPABLE 4,
            // PR_CAPBSET_DROP 24. Capability drops past the last
            // known capability fail EINVAL and are ignored.
            unsafe {
                if prctl(38, 1, 0, 0, 0) != 0 {
                    return Err(format!("no-new-privileges failed: {}", std::io::Error::last_os_error()));
                }
            }
            let landlock = landlock_restrict(request)?;
            // SAFETY: as above; setgroups/setgid/setuid to nobody
            // only take effect as host root, and each step is
            // checked before the next so a partial drop cannot
            // leave a mismatched uid/gid pair claimed as nobody.
            let uid = unsafe {
                for cap in 0..=40usize {
                    prctl(24, cap, 0, 0, 0);
                }
                prctl(4, 0, 0, 0, 0);
                if getuid() != 0 {
                    "host".to_string()
                } else {
                    unsafe extern "C" {
                        fn setgroups(count: usize, groups: *const u32) -> i32;
                        fn setgid(gid: u32) -> i32;
                        fn setuid(uid: u32) -> i32;
                    }
                    if setgroups(0, std::ptr::null()) == 0 && setgid(65534) == 0 && setuid(65534) == 0 {
                        "nobody".to_string()
                    } else {
                        "mapped-root".to_string()
                    }
                }
            };
            #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
            let seccomp = install_seccomp_allowlist(request.net_allowed)?;
            #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
            let seccomp = "unavailable-arch".to_string();
            Ok(WorkerHardening { landlock, seccomp, uid, job: "unavailable-unix".to_string() })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = request;
            Ok(WorkerHardening {
                landlock: "unavailable-macos".to_string(),
                seccomp: "unavailable-macos".to_string(),
                uid: "host".to_string(),
                job: "unavailable-unix".to_string(),
            })
        }
    }

}

#[cfg(unix)]
pub use unix::{apply_limits, harden_worker, install_seccomp, run_broker, worker_handshake};

#[cfg(windows)]
mod windows {
    use super::*;
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::io::FromRawHandle;

    type Handle = *mut core::ffi::c_void;

    const HANDLE_FLAG_INHERIT: u32 = 0x1;
    const STARTF_USESTDHANDLES: u32 = 0x100;
    const CREATE_SUSPENDED: u32 = 0x4;
    const CREATE_UNICODE_ENVIRONMENT: u32 = 0x400;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    const EXTENDED_STARTUPINFO_PRESENT: u32 = 0x0008_0000;
    const PROC_THREAD_ATTRIBUTE_HANDLE_LIST: usize = 0x0002_0002;
    const GENERIC_READ: u32 = 0x8000_0000;
    const FILE_SHARE_READ_WRITE: u32 = 0x3;
    const OPEN_EXISTING: u32 = 0x3;
    const FILE_TYPE_PIPE: u32 = 0x3;
    const WAIT_OBJECT_0: u32 = 0x0;
    const WAIT_TIMEOUT: u32 = 0x102;
    const INFINITE: u32 = 0xffff_ffff;

    const JOB_OBJECT_LIMIT_PROCESS_TIME: u32 = 0x2;
    const JOB_OBJECT_LIMIT_JOB_TIME: u32 = 0x4;
    const JOB_OBJECT_LIMIT_ACTIVE_PROCESS: u32 = 0x8;
    const JOB_OBJECT_LIMIT_PROCESS_MEMORY: u32 = 0x100;
    const JOB_OBJECT_LIMIT_JOB_MEMORY: u32 = 0x200;
    const JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION: u32 = 0x400;
    const JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE: u32 = 0x2000;
    const JOB_OBJECT_EXTENDED_LIMIT_INFORMATION: u32 = 9;
    const REQUIRED_JOB_FLAGS: u32 = JOB_OBJECT_LIMIT_PROCESS_TIME
        | JOB_OBJECT_LIMIT_JOB_TIME
        | JOB_OBJECT_LIMIT_ACTIVE_PROCESS
        | JOB_OBJECT_LIMIT_PROCESS_MEMORY
        | JOB_OBJECT_LIMIT_JOB_MEMORY
        | JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;

    #[repr(C)]
    struct SecurityAttributes {
        length: u32,
        security_descriptor: *mut core::ffi::c_void,
        inherit_handle: i32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct StartupInfo {
        cb: u32,
        reserved: *mut u16,
        desktop: *mut u16,
        title: *mut u16,
        x: u32,
        y: u32,
        x_size: u32,
        y_size: u32,
        x_count_chars: u32,
        y_count_chars: u32,
        fill_attribute: u32,
        flags: u32,
        show_window: u16,
        reserved2: u16,
        reserved2_ptr: *mut u8,
        std_input: Handle,
        std_output: Handle,
        std_error: Handle,
    }

    #[repr(C)]
    struct StartupInfoEx {
        startup: StartupInfo,
        attribute_list: *mut core::ffi::c_void,
    }

    #[repr(C)]
    #[derive(Default)]
    struct ProcessInformation {
        process: Handle,
        thread: Handle,
        process_id: u32,
        thread_id: u32,
    }

    // JOBOBJECT_EXTENDED_LIMIT_INFORMATION layout is stable
    // Win32 ABI. The size assert pins the 64-bit layout the
    // Windows CI target uses; fields stay in ABI order on
    // 32-bit too, where usize simply narrows.
    #[repr(C)]
    #[derive(Default)]
    struct JobBasicLimits {
        per_process_user_time_limit: i64,
        per_job_user_time_limit: i64,
        limit_flags: u32,
        minimum_working_set_size: usize,
        maximum_working_set_size: usize,
        active_process_limit: u32,
        affinity: usize,
        priority_class: u32,
        scheduling_class: u32,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobIoCounters {
        read_operation_count: u64,
        write_operation_count: u64,
        other_operation_count: u64,
        read_transfer_count: u64,
        write_transfer_count: u64,
        other_transfer_count: u64,
    }

    #[repr(C)]
    #[derive(Default)]
    struct JobExtendedLimits {
        basic: JobBasicLimits,
        io: JobIoCounters,
        process_memory_limit: usize,
        job_memory_limit: usize,
        peak_process_memory_used: usize,
        peak_job_memory_used: usize,
    }

    #[cfg(target_pointer_width = "64")]
    const _: () = assert!(std::mem::size_of::<JobExtendedLimits>() == 144);

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn CreateJobObjectW(attributes: *mut SecurityAttributes, name: *const u16) -> Handle;
        fn SetInformationJobObject(job: Handle, class: u32, info: *const core::ffi::c_void, length: u32) -> i32;
        fn QueryInformationJobObject(job: Handle, class: u32, info: *mut core::ffi::c_void, length: u32, returned: *mut u32) -> i32;
        fn AssignProcessToJobObject(job: Handle, process: Handle) -> i32;
        fn TerminateJobObject(job: Handle, exit_code: u32) -> i32;
        fn IsProcessInJob(process: Handle, job: Handle, result: *mut i32) -> i32;
        fn CreatePipe(read: *mut Handle, write: *mut Handle, attributes: *mut SecurityAttributes, size: u32) -> i32;
        fn CreateFileW(name: *const u16, access: u32, share: u32, attributes: *mut SecurityAttributes, disposition: u32, flags: u32, template: Handle) -> Handle;
        fn CreateDirectoryW(path: *const u16, attributes: *mut SecurityAttributes) -> i32;
        fn SetHandleInformation(handle: Handle, mask: u32, flags: u32) -> i32;
        fn GetHandleInformation(handle: Handle, flags: *mut u32) -> i32;
        fn GetFileType(handle: Handle) -> u32;
        fn CloseHandle(handle: Handle) -> i32;
        fn LocalFree(memory: Handle) -> Handle;
        fn InitializeProcThreadAttributeList(list: *mut core::ffi::c_void, count: u32, flags: u32, size: *mut usize) -> i32;
        fn UpdateProcThreadAttribute(list: *mut core::ffi::c_void, flags: u32, attribute: usize, value: *mut core::ffi::c_void, size: usize, previous: *mut core::ffi::c_void, returned: *mut usize) -> i32;
        fn DeleteProcThreadAttributeList(list: *mut core::ffi::c_void);
        fn CreateProcessW(
            application: *const u16,
            command_line: *mut u16,
            process_attributes: *mut SecurityAttributes,
            thread_attributes: *mut SecurityAttributes,
            inherit_handles: i32,
            flags: u32,
            environment: *mut core::ffi::c_void,
            current_directory: *const u16,
            startup: *mut StartupInfoEx,
            process_information: *mut ProcessInformation,
        ) -> i32;
        fn ResumeThread(thread: Handle) -> u32;
        fn TerminateProcess(process: Handle, exit_code: u32) -> i32;
        fn WaitForSingleObject(handle: Handle, milliseconds: u32) -> u32;
        fn GetExitCodeProcess(process: Handle, exit_code: *mut u32) -> i32;
        fn GetCurrentProcess() -> Handle;
    }

    #[link(name = "advapi32")]
    unsafe extern "system" {
        fn ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl: *const u16, revision: u32, descriptor: *mut *mut core::ffi::c_void, size: *mut u32) -> i32;
    }

    struct OwnedHandle(Handle);

    impl OwnedHandle {
        fn raw(&self) -> Handle {
            self.0
        }

        fn into_file(self) -> std::fs::File {
            let handle = self.0;
            std::mem::forget(self);
            // SAFETY: handle is a live pipe handle owned by this
            // wrapper exactly once; ownership moves to the File.
            unsafe { std::fs::File::from_raw_handle(handle) }
        }
    }

    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: the wrapper owns this handle exactly
                // once and it is closed nowhere else.
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    fn os_error(what: &str) -> String {
        format!("{} failed: {}", what, std::io::Error::last_os_error())
    }

    fn wide(value: &std::ffi::OsStr) -> Vec<u16> {
        value.encode_wide().collect()
    }

    fn wide_null(value: &std::ffi::OsStr) -> Vec<u16> {
        let mut out = wide(value);
        out.push(0);
        out
    }

    // Empty worker cwd with an owner-only DACL, the Windows
    // counterpart of the Unix 0700 work dir. The worker runs
    // as the same user, so this bounds other users, not the
    // guest; the in-process file policy bounds the guest.
    pub(crate) fn create_work_dir(dir: &std::path::Path) -> std::io::Result<()> {
        let sddl: Vec<u16> = "D:P(A;;FA;;;OW)".encode_utf16().chain([0]).collect();
        let mut descriptor: *mut core::ffi::c_void = std::ptr::null_mut();
        // SAFETY: sddl is NUL-terminated and descriptor is a
        // live out slot; the returned descriptor is freed with
        // LocalFree below on every path.
        if unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(sddl.as_ptr(), 1, &mut descriptor, std::ptr::null_mut()) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, security_descriptor: descriptor, inherit_handle: 0 };
        let path = wide_null(dir.as_os_str());
        // SAFETY: path is NUL-terminated and attributes points
        // to a live descriptor for the call.
        let created = unsafe { CreateDirectoryW(path.as_ptr(), &mut attributes) };
        let error = std::io::Error::last_os_error();
        // SAFETY: descriptor came from the conversion call
        // above and is freed exactly once here.
        unsafe { LocalFree(descriptor) };
        if created == 0 {
            return Err(error);
        }
        Ok(())
    }

    fn create_job(limits: &SandboxLimits) -> Result<OwnedHandle, String> {
        // Inheritable so the worker receives its own copy of
        // the handle and can prove assignment to this exact
        // job; the broker's handle list still names exactly
        // which handles the worker inherits.
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, security_descriptor: std::ptr::null_mut(), inherit_handle: 1 };
        // SAFETY: attributes is live for the call and a null
        // name creates an anonymous job owned by the returned
        // handle.
        let job = unsafe { CreateJobObjectW(&mut attributes, std::ptr::null()) };
        if job.is_null() {
            return Err(os_error("CreateJobObjectW"));
        }
        let job = OwnedHandle(job);
        let cpu_100ns = limits
            .cpu_seconds
            .checked_mul(10_000_000)
            .and_then(|value| i64::try_from(value).ok())
            .ok_or_else(|| format!("sandbox CPU limit {}s is too large for a Windows job object", limits.cpu_seconds))?;
        let memory = usize::try_from(limits.memory_bytes).map_err(|_| format!("sandbox memory limit {} bytes is too large for this Windows target", limits.memory_bytes))?;
        let mut info = JobExtendedLimits::default();
        info.basic.per_process_user_time_limit = cpu_100ns;
        info.basic.per_job_user_time_limit = cpu_100ns;
        info.basic.limit_flags = REQUIRED_JOB_FLAGS | JOB_OBJECT_LIMIT_DIE_ON_UNHANDLED_EXCEPTION;
        info.basic.active_process_limit = 1;
        info.process_memory_limit = memory;
        info.job_memory_limit = memory;
        // SAFETY: info is a live extended-limits struct of the
        // exact ABI size for the class named.
        if unsafe { SetInformationJobObject(job.raw(), JOB_OBJECT_EXTENDED_LIMIT_INFORMATION, (&info as *const JobExtendedLimits).cast(), std::mem::size_of::<JobExtendedLimits>() as u32) } == 0 {
            return Err(os_error("SetInformationJobObject"));
        }
        Ok(job)
    }

    fn create_pipe() -> Result<(OwnedHandle, OwnedHandle), String> {
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, security_descriptor: std::ptr::null_mut(), inherit_handle: 1 };
        let (mut read, mut write) = (std::ptr::null_mut(), std::ptr::null_mut());
        // SAFETY: read and write are live out slots and
        // attributes requests inheritable pipe ends; the broker
        // clears inheritance on its own ends right after.
        if unsafe { CreatePipe(&mut read, &mut write, &mut attributes, 0) } == 0 {
            return Err(os_error("CreatePipe"));
        }
        Ok((OwnedHandle(read), OwnedHandle(write)))
    }

    fn clear_inherit(handle: &OwnedHandle) -> Result<(), String> {
        // SAFETY: handle is a live broker-owned pipe end.
        if unsafe { SetHandleInformation(handle.raw(), HANDLE_FLAG_INHERIT, 0) } == 0 {
            return Err(os_error("SetHandleInformation"));
        }
        Ok(())
    }

    fn open_nul_stdin() -> Result<OwnedHandle, String> {
        let mut attributes = SecurityAttributes { length: std::mem::size_of::<SecurityAttributes>() as u32, security_descriptor: std::ptr::null_mut(), inherit_handle: 1 };
        let name: Vec<u16> = "NUL".encode_utf16().chain([0]).collect();
        // SAFETY: name is NUL-terminated; the returned handle
        // is the inheritable closed-stdin device for the worker.
        let handle = unsafe { CreateFileW(name.as_ptr(), GENERIC_READ, FILE_SHARE_READ_WRITE, &mut attributes, OPEN_EXISTING, 0, std::ptr::null_mut()) };
        if handle.is_null() || handle as isize == -1 {
            return Err(os_error("CreateFileW(NUL)"));
        }
        Ok(OwnedHandle(handle))
    }

    pub fn run_broker(request: BrokerRequest) -> i32 {
        match broker(request) {
            Ok(code) => code,
            Err(message) => {
                eprintln!("dalvikvm: sandbox isolation failed: {}", message);
                1
            }
        }
    }

    fn broker(request: BrokerRequest) -> Result<i32, String> {
        let exe = std::env::current_exe().map_err(|e| format!("cannot find own executable for worker: {}", e))?;
        let work_dir = temp_work_dir()?;
        let result = broker_in(request, &exe, &work_dir);
        let _ = std::fs::remove_dir_all(&work_dir);
        result
    }

    fn broker_in(request: BrokerRequest, exe: &std::path::Path, work_dir: &std::path::Path) -> Result<i32, String> {
        let job = create_job(&request.limits)?;
        let stdin = open_nul_stdin()?;
        let (stdout_read, stdout_write) = create_pipe()?;
        let (stderr_read, stderr_write) = create_pipe()?;
        let (ipc_in_read, ipc_in_write) = create_pipe()?;
        let (ipc_out_read, ipc_out_write) = create_pipe()?;
        for broker_end in [&stdout_read, &stderr_read, &ipc_in_write, &ipc_out_read] {
            clear_inherit(broker_end)?;
        }

        let mut args: Vec<Vec<u16>> = vec![
            wide(exe.as_os_str()),
            wide(OsString::from("--sandbox-worker").as_os_str()),
            wide(OsString::from(format!("--sandbox-ipc-read={}", ipc_in_read.raw() as usize)).as_os_str()),
            wide(OsString::from(format!("--sandbox-ipc-write={}", ipc_out_write.raw() as usize)).as_os_str()),
            wide(OsString::from(format!("--sandbox-job={}", job.raw() as usize)).as_os_str()),
        ];
        args.extend(request.worker_args.iter().map(|arg| wide(arg.as_os_str())));
        let mut command_line = windows_command_line(&args);

        // Scrubbed environment: only allow-env names pass, plus
        // the parse-thread setting the Unix broker also passes
        // and SystemRoot, which Windows system DLLs and Winsock
        // need to locate themselves. The guest env policy still
        // gates System.getenv by allow-env name inside.
        let mut env_pairs: Vec<(Vec<u16>, Vec<u16>)> = Vec::new();
        let mut env_seen: Vec<String> = Vec::new();
        let mut push_env = |name: &str| {
            if env_seen.iter().any(|existing| existing.eq_ignore_ascii_case(name)) {
                return;
            }
            env_seen.push(name.to_string());
            if let Some(value) = std::env::var_os(name) {
                env_pairs.push((wide(OsString::from(name).as_os_str()), wide(value.as_os_str())));
            }
        };
        for name in &request.allow_env {
            push_env(name);
        }
        push_env("DALVIKVM_THREADS");
        push_env("SystemRoot");
        let mut env_block = windows_env_block(env_pairs);

        // Inherit exactly the worker handles, nothing else the
        // broker happens to hold.
        let mut child_handles: Vec<Handle> = vec![stdin.raw(), stdout_write.raw(), stderr_write.raw(), ipc_in_read.raw(), ipc_out_write.raw(), job.raw()];
        let mut attribute_size = 0usize;
        // SAFETY: the first call sizes the attribute list; a
        // null list with a live size slot is the documented
        // sizing form and fails with the required size set.
        unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut attribute_size) };
        if attribute_size == 0 {
            return Err(os_error("InitializeProcThreadAttributeList sizing"));
        }
        let mut attribute_buffer: Vec<*mut core::ffi::c_void> = vec![std::ptr::null_mut(); attribute_size.div_ceil(std::mem::size_of::<*mut core::ffi::c_void>())];
        // SAFETY: attribute_buffer is sized from the sizing
        // call above and stays live until after CreateProcessW.
        if unsafe { InitializeProcThreadAttributeList(attribute_buffer.as_mut_ptr().cast(), 1, 0, &mut attribute_size) } == 0 {
            return Err(os_error("InitializeProcThreadAttributeList"));
        }
        // SAFETY: child_handles is a live handle array of the
        // exact byte size passed, copied into the list here.
        let updated = unsafe {
            UpdateProcThreadAttribute(
                attribute_buffer.as_mut_ptr().cast(),
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST,
                child_handles.as_mut_ptr().cast(),
                child_handles.len() * std::mem::size_of::<Handle>(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        if updated == 0 {
            let message = os_error("UpdateProcThreadAttribute");
            // SAFETY: the list was initialized above and is
            // deleted exactly once on this path.
            unsafe { DeleteProcThreadAttributeList(attribute_buffer.as_mut_ptr().cast()) };
            return Err(message);
        }

        let mut startup = StartupInfoEx { startup: StartupInfo::default(), attribute_list: attribute_buffer.as_mut_ptr().cast() };
        startup.startup.cb = std::mem::size_of::<StartupInfoEx>() as u32;
        startup.startup.flags = STARTF_USESTDHANDLES;
        startup.startup.std_input = stdin.raw();
        startup.startup.std_output = stdout_write.raw();
        startup.startup.std_error = stderr_write.raw();
        let exe_wide = wide_null(exe.as_os_str());
        let cwd_wide = wide_null(work_dir.as_os_str());
        let mut process_info = ProcessInformation::default();
        // SAFETY: every pointer is live for the call: exe and
        // cwd are NUL-terminated, command_line and env_block
        // are writable buffers in the forms CreateProcessW
        // requires, startup carries the initialized attribute
        // list and std handles, and process_info is a live out
        // struct. The worker starts suspended so the job
        // assignment below happens before any guest code runs.
        let created = unsafe {
            CreateProcessW(
                exe_wide.as_ptr(),
                command_line.as_mut_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT | CREATE_NO_WINDOW | EXTENDED_STARTUPINFO_PRESENT,
                env_block.as_mut_ptr().cast(),
                cwd_wide.as_ptr(),
                &mut startup,
                &mut process_info,
            )
        };
        let create_error = std::io::Error::last_os_error();
        // SAFETY: the attribute list was initialized above and
        // CreateProcessW has copied what it needs; deleted once.
        unsafe { DeleteProcThreadAttributeList(attribute_buffer.as_mut_ptr().cast()) };
        if created == 0 {
            return Err(format!("worker spawn failed: {}", create_error));
        }
        let process = OwnedHandle(process_info.process);
        let thread = OwnedHandle(process_info.thread);
        // Broker copies of the child ends close now so pipe EOF
        // follows the worker, not the broker.
        drop(stdin);
        drop(stdout_write);
        drop(stderr_write);
        drop(ipc_in_read);
        drop(ipc_out_write);

        // SAFETY: job and process are live handles; the worker
        // is still suspended, so assignment precedes execution.
        if unsafe { AssignProcessToJobObject(job.raw(), process.raw()) } == 0 {
            let message = os_error("AssignProcessToJobObject");
            // SAFETY: process is the suspended worker; terminate
            // and reap it so a failed assignment leaves nothing.
            unsafe {
                TerminateProcess(process.raw(), 1);
                WaitForSingleObject(process.raw(), INFINITE);
            }
            return Err(message);
        }
        // SAFETY: thread is the suspended worker main thread.
        if unsafe { ResumeThread(thread.raw()) } == u32::MAX {
            let message = os_error("ResumeThread");
            // SAFETY: job and process are live; terminating the
            // job kills the worker, then the wait reaps it.
            unsafe {
                TerminateJobObject(job.raw(), 1);
                WaitForSingleObject(process.raw(), INFINITE);
            }
            return Err(message);
        }
        drop(thread);

        let suffix = "file=unavailable-windows network=unavailable-windows file-size=unavailable-windows open-files=unavailable-windows";
        broker_loop(
            &request,
            stdout_read.into_file(),
            stderr_read.into_file(),
            ipc_out_read.into_file(),
            ipc_in_write.into_file(),
            move || {
                // SAFETY: process is the live worker handle
                // owned by this closure for the broker loop.
                match unsafe { WaitForSingleObject(process.raw(), 0) } {
                    WAIT_OBJECT_0 => {
                        let mut code = 0u32;
                        // SAFETY: the worker has exited and code
                        // is a live out slot.
                        if unsafe { GetExitCodeProcess(process.raw(), &mut code) } == 0 {
                            return Err(os_error("GetExitCodeProcess"));
                        }
                        Ok(Some(BrokerStatus::Exited(code as i32)))
                    }
                    WAIT_TIMEOUT => Ok(None),
                    _ => Err(os_error("WaitForSingleObject")),
                }
            },
            move || {
                // SAFETY: job is the live job handle owned by
                // this closure; terminating it kills the worker
                // and any process it somehow started.
                unsafe { TerminateJobObject(job.raw(), 1) };
            },
            suffix,
        )
    }

    /// Worker IPC channel: two inherited anonymous pipes, one
    /// each way. The broker passes their handle values on the
    /// reserved worker command line; inheritance preserves the
    /// values in the child.
    pub struct WorkerIpc {
        writer: std::fs::File,
    }

    impl Write for WorkerIpc {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.writer.write(buf)
        }

        fn flush(&mut self) -> std::io::Result<()> {
            self.writer.flush()
        }
    }

    /// Worker side of the handshake. Fails by name when the
    /// named handles are not pipes or the broker never speaks,
    /// so the reserved flag alone never runs guest code.
    pub fn worker_handshake(read_handle: usize, write_handle: usize) -> Result<WorkerIpc, String> {
        if read_handle == 0 || write_handle == 0 || read_handle == write_handle {
            return Err("worker IPC closed before START: --sandbox-worker needs the isolation broker".to_string());
        }
        for handle in [read_handle, write_handle] {
            let mut flags = 0u32;
            // SAFETY: handle values come from the reserved
            // worker flags; both calls only query the handle,
            // and a bogus value fails by name below instead of
            // being owned.
            let queried = unsafe { GetHandleInformation(handle as Handle, &mut flags) };
            // SAFETY: as above, query only.
            let kind = unsafe { GetFileType(handle as Handle) };
            if queried == 0 || kind != FILE_TYPE_PIPE {
                return Err("worker IPC closed before START: --sandbox-worker needs the isolation broker".to_string());
            }
        }
        // SAFETY: both handles validated as pipes above and
        // ownership moves to the Files exactly once.
        let reader = unsafe { std::fs::File::from_raw_handle(read_handle as Handle) };
        // SAFETY: as above for the write end.
        let mut writer = unsafe { std::fs::File::from_raw_handle(write_handle as Handle) };
        let mut buffered = std::io::BufReader::new(reader);
        match read_frame(&mut buffered)? {
            Some(line) if line == "START\n" => {}
            Some(line) => return Err(format!("worker handshake frame '{}' is not START", line.trim())),
            None => return Err("worker IPC closed before START: --sandbox-worker needs the isolation broker".to_string()),
        }
        writer.write_all(b"READY\n").map_err(|e| format!("worker IPC write failed: {}", e))?;
        Ok(WorkerIpc { writer })
    }

    /// Verify the broker's job actually holds this worker
    /// before guest code runs. File and network restriction
    /// stay in-process on Windows and are named unavailable in
    /// the report; a worker outside a job, or in a job without
    /// the required limits, fails by name and no guest runs.
    pub fn harden_worker(request: &HardenRequest) -> Result<WorkerHardening, String> {
        // The broker passes its job handle by inheritance.
        // Proving assignment to that exact job is the point:
        // IsProcessInJob and QueryInformationJobObject both
        // reject a null handle, and "in some job" would prove
        // nothing about the broker's limits.
        let Some(job_value) = request.job_handle.filter(|handle| *handle != 0) else {
            return Err("worker has no broker job object handle; refusing to run guest code".to_string());
        };
        let job = OwnedHandle(job_value as Handle);
        let mut in_job = 0i32;
        // SAFETY: GetCurrentProcess returns the current-process
        // pseudo handle (never closed), job is the inherited
        // broker job handle owned by this function, and in_job
        // is a live out slot.
        if unsafe { IsProcessInJob(GetCurrentProcess(), job.raw(), &mut in_job) } == 0 {
            return Err(os_error("IsProcessInJob"));
        }
        if in_job == 0 {
            return Err("worker is not in the broker Windows job object; refusing to run guest code".to_string());
        }
        let mut info = JobExtendedLimits::default();
        // SAFETY: job is the live inherited handle proven
        // above; info is a live struct of the exact ABI size.
        if unsafe {
            QueryInformationJobObject(
                job.raw(),
                JOB_OBJECT_EXTENDED_LIMIT_INFORMATION,
                (&mut info as *mut JobExtendedLimits).cast(),
                std::mem::size_of::<JobExtendedLimits>() as u32,
                std::ptr::null_mut(),
            )
        } == 0
        {
            return Err(os_error("QueryInformationJobObject"));
        }
        if info.basic.limit_flags & REQUIRED_JOB_FLAGS != REQUIRED_JOB_FLAGS || info.basic.active_process_limit != 1 {
            return Err(format!(
                "Windows job object limits are incomplete (flags={:#x} active_process_limit={}); refusing to run guest code",
                info.basic.limit_flags, info.basic.active_process_limit
            ));
        }
        // Proof done: close the worker's copy so the broker's
        // handle is the sole owner and kill-on-job-close stays
        // tied to broker death. The job itself keeps holding
        // this process; closing a handle does not unassign it.
        drop(job);
        Ok(WorkerHardening {
            landlock: "unavailable-windows".to_string(),
            seccomp: "unavailable-windows".to_string(),
            uid: "host".to_string(),
            job: "applied-active-process-1".to_string(),
        })
    }
}

#[cfg(windows)]
pub use windows::{harden_worker, run_broker, worker_handshake, WorkerIpc};

#[cfg(not(any(unix, windows)))]
pub fn harden_worker(_request: &HardenRequest) -> Result<WorkerHardening, String> {
    Err("worker hardening is not supported on this platform".to_string())
}

// The named failure carries the limits and policy quotas that
// cannot be applied, so a non-Unix run never silently drops
// them and never runs the guest in-process instead.
#[cfg(any(not(any(unix, windows)), test))]
fn broker_unavailable_message(limits: &SandboxLimits, policy: &SandboxPolicy) -> String {
    format!(
        "dalvikvm: sandbox isolation failed: process isolation is not supported on this platform; \
         sandbox limits (memory={} cpu_seconds={} file_size={} open_files={}) and policy quotas \
         (deadline={:?} output_bytes={:?}) were not applied; --sandbox still runs in-process",
        limits.memory_bytes, limits.cpu_seconds, limits.file_size_bytes, limits.open_files, policy.deadline, policy.output_bytes
    )
}

#[cfg(not(any(unix, windows)))]
pub fn run_broker_unavailable(limits: &SandboxLimits, policy: &SandboxPolicy) -> i32 {
    eprintln!("{}", broker_unavailable_message(limits, policy));
    1
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::BufReader;

    #[test]
    fn broker_unavailable_names_unapplied_limits_and_policy() {
        let limits = SandboxLimits { memory_bytes: 123, cpu_seconds: 4, file_size_bytes: 56, open_files: 7 };
        let policy = SandboxPolicy { output_bytes: Some(89), ..Default::default() };
        let message = broker_unavailable_message(&limits, &policy);
        assert!(message.contains("memory=123"), "{}", message);
        assert!(message.contains("cpu_seconds=4"), "{}", message);
        assert!(message.contains("output_bytes=Some(89)"), "{}", message);
        assert!(message.contains("were not applied"), "{}", message);
    }

    #[test]
    fn result_frame_roundtrips() {
        let result = WorkerResult {
            exit_code: 1,
            trap: Some(SandboxTrapKind::File),
            stats: Some(SandboxStats { native_calls: 7, denied: 1, traps: 1, output_bytes: 3, file_opens: 0, socket_opens: 0, threads_started: 0, fuel_steps: 1024 }),
        };
        assert_eq!(decode_result(&encode_result(&result)).unwrap(), result);
        let clean = WorkerResult { exit_code: 0, trap: None, stats: None };
        assert_eq!(decode_result(&encode_result(&clean)).unwrap(), clean);
    }

    #[test]
    fn hostile_result_frames_fail_by_name() {
        for frame in [
            "RESULT exit=0 trap=bogus stats=none\n",
            "RESULT exit=0 trap=- stats=none extra=1\n",
            "RESULT exit=x trap=- stats=none\n",
            "RESULT trap=- stats=none\n",
            "HELLO exit=0 trap=- stats=none\n",
            "RESULT exit=0 trap=- native_calls=1 stats=none\n",
        ] {
            assert!(decode_result(frame).is_err(), "{}", frame);
        }
        let big = format!("RESULT exit=0 trap=- stats=none {}\n", "x".repeat(MAX_FRAME_BYTES));
        assert!(decode_result(&big).is_err());
    }

    #[test]
    fn frame_read_is_capped() {
        let data = "x".repeat(MAX_FRAME_BYTES + 10);
        let mut reader = BufReader::new(data.as_bytes());
        assert!(read_frame(&mut reader).is_err());
        let mut empty = BufReader::new(&b""[..]);
        assert_eq!(read_frame(&mut empty).unwrap(), None);
    }
    #[cfg(target_os = "linux")]
    #[test]
    fn namespace_mask_names_what_applied() {
        use super::unix::{namespace_names, NS_IPC, NS_MOUNT, NS_NET, NS_PID, NS_PROC_MASK, NS_SYS_MASK, NS_UIDMAP, NS_USER, NS_UTS};
        assert_eq!(namespace_names(0), "none");
        assert_eq!(namespace_names(NS_USER), "user-nomap");
        let all = NS_USER | NS_UIDMAP | NS_MOUNT | NS_NET | NS_PID | NS_UTS | NS_IPC | NS_PROC_MASK | NS_SYS_MASK;
        assert_eq!(namespace_names(all), "user+uidmap,mount,net,pid,uts,ipc,proc-mask,sys-mask");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn landlock_handled_masks_follow_abi() {
        use super::unix::landlock_handled;
        assert_eq!(landlock_handled(1), ((1 << 13) - 1, 0, 0, 8));
        assert_eq!(landlock_handled(4), ((1 << 15) - 1, 0b11, 0, 16));
        assert_eq!(landlock_handled(8), ((1 << 16) - 1, 0b11, 0b11, 24));
    }

    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[test]
    fn seccomp_allowlist_shape() {
        use super::unix::syscalls;
        for list in [syscalls::ALLOWED, syscalls::ALLOWED_NET] {
            let mut sorted = list.to_vec();
            sorted.sort_unstable();
            sorted.dedup();
            assert_eq!(sorted, list, "allowlist must be sorted and unique");
        }
        for special in [syscalls::CLONE, syscalls::CLONE3, syscalls::OPENAT2, syscalls::PRCTL, syscalls::TGKILL, syscalls::MMAP, syscalls::MPROTECT, syscalls::SOCKET] {
            assert!(!syscalls::ALLOWED.contains(&special), "special {special} in plain list");
            assert!(!syscalls::ALLOWED_NET.contains(&special), "special {special} in net list");
        }
        for net in syscalls::ALLOWED_NET {
            assert!(!syscalls::ALLOWED.contains(net), "net {net} duplicated in plain list");
        }
    }

    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    #[test]
    fn seccomp_program_arch_fallbacks_and_jumps() {
        use super::unix::{seccomp_program, syscalls};
        for net_allowed in [false, true] {
            let program = seccomp_program(net_allowed, 4242);
            // Arch check first, then the x32 high-bit check.
            assert_eq!((program[0].code, program[0].k), (0x20, 4));
            assert_eq!((program[1].code, program[1].k), (0x15, syscalls::AUDIT_ARCH));
            assert_eq!(program[4].k, 0x4000_0000);
            // Every jump lands inside the program.
            for (index, insn) in program.iter().enumerate() {
                if insn.code == 0x15 || insn.code == 0x35 {
                    assert!(index + 1 + usize::from(insn.jt) < program.len(), "jt at {index}");
                    assert!(index + 1 + usize::from(insn.jf) < program.len(), "jf at {index}");
                }
            }
            // clone3/openat2 return ENOSYS for the glibc fallback.
            let enosys = program.iter().filter(|insn| insn.code == 0x06 && insn.k == 0x0005_0000 | 38).count();
            assert_eq!(enosys, 2);
            // Socket argument check exists only with network.
            let socket_checks = program.iter().filter(|insn| insn.code == 0x15 && insn.k == syscalls::SOCKET).count();
            assert_eq!(socket_checks, usize::from(net_allowed));
            // tgkill is pinned to the worker pid.
            assert!(program.iter().any(|insn| insn.code == 0x15 && insn.k == 4242));
        }
    }

    #[test]
    fn windows_command_line_quoting() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        let line = |args: &[&str]| String::from_utf16(&windows_command_line(&args.iter().map(|arg| wide(arg)).collect::<Vec<_>>())).unwrap();
        assert_eq!(line(&["plain", "two words", ""]), "plain \"two words\" \"\"\0");
        assert_eq!(line(&[r#"a"b"#]), "\"a\\\"b\"\0");
        assert_eq!(line(&[r"C:\dir with space\"]), "\"C:\\dir with space\\\\\"\0");
        assert_eq!(line(&[r"C:\plain\path"]), "C:\\plain\\path\0");
    }

    #[test]
    fn windows_env_block_sorted_and_terminated() {
        let wide = |text: &str| text.encode_utf16().collect::<Vec<u16>>();
        let block = windows_env_block(vec![(wide("zeta"), wide("1")), (wide("Alpha"), wide("2"))]);
        assert_eq!(String::from_utf16(&block).unwrap(), "Alpha=2\0zeta=1\0\0");
        assert_eq!(windows_env_block(Vec::new()), vec![0]);
    }

}
