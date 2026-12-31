//! Sandbox layer 2: process isolation for untrusted guest code.
//!
//! Layer 1 (`vm::SandboxPolicy`) is in-process policy: a bug in a
//! native body is an escape from it. Layer 2 runs the guest in a
//! disposable worker process under a broker, with layer 1 still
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
//!   on Linux. After loading, before guest code runs, the worker
//!   installs a seccomp filter on Linux x86_64/aarch64 denying
//!   exec, ptrace, mount, module, reboot, keyring, bpf, and
//!   cross-process memory syscalls with `EPERM`.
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
//!   where layer 1 cannot check until it returns.
//!
//! Unix only. On other platforms isolation fails by name instead
//! of silently running in-process. The worker entry point is the
//! CLI's reserved `--sandbox-worker` flag; embedders get the
//! limits type and the frame codec, not a second VM entry point.

use std::io::{BufRead, BufReader, Read, Write};
use std::time::Duration;

use crate::vm::{SandboxStats, SandboxTrapKind};

/// OS resource limits for the disposable worker. Defaults bound a
/// hostile guest without changing layer 1 semantics for ordinary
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

/// One worker result frame: exit code, trap kind name (`-` when
/// none), and the layer 1 counters at exit.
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

#[cfg(unix)]
mod unix {
    use super::*;
    use std::ffi::OsString;
    use std::os::unix::io::FromRawFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::Instant;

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
        fn dup2(old: i32, new: i32) -> i32;
        fn kill(pid: i32, signal: i32) -> i32;
        #[cfg(target_os = "linux")]
        fn prctl(option: i32, arg2: usize, arg3: usize, arg4: usize, arg5: usize) -> i32;
    }

    fn set_limit(resource: i32, value: u64) -> Result<(), String> {
        let limit = RLimit { cur: value, max: value };
        // SAFETY: limit points to a live RLimit for the call.
        if unsafe { setrlimit(resource, &limit) } != 0 {
            return Err(format!("setrlimit({}) failed: {}", resource, std::io::Error::last_os_error()));
        }
        Ok(())
    }

    /// Everything the broker needs from the parsed CLI. The worker
    /// argv already carries the layer 1 flags; the broker adds the
    /// reserved worker flag and consumes the isolation flags.
    pub struct BrokerRequest {
        pub worker_args: Vec<OsString>,
        pub limits: SandboxLimits,
        pub deadline: Option<Duration>,
        pub output_cap: u64,
        pub allow_env: Vec<String>,
        pub show_stats: bool,
    }

    fn temp_work_dir() -> Result<PathBuf, String> {
        let base = std::env::temp_dir();
        for attempt in 0..100u32 {
            let dir = base.join(format!("dalvikvm-sandbox-{}-{}", std::process::id(), attempt));
            match std::fs::create_dir(&dir) {
                Ok(()) => {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700)).map_err(|e| format!("sandbox work dir permissions failed: {}", e))?;
                    return Ok(dir);
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(format!("sandbox work dir create failed: {}", e)),
            }
        }
        Err("sandbox work dir create failed: no free name".to_string())
    }

    fn forward(mut from: impl Read + Send + 'static, mut to: impl Write + Send + 'static, counter: Arc<AtomicU64>, cap: u64, over: Arc<AtomicBool>) -> std::thread::JoinHandle<()> {
        std::thread::spawn(move || {
            let mut buf = [0u8; 8192];
            loop {
                match from.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let total = counter.fetch_add(n as u64, Ordering::Relaxed) + n as u64;
                        if total > cap {
                            over.store(true, Ordering::Relaxed);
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

    fn kill_group(child: &Child) {
        // SAFETY: negative pid targets the worker process group,
        // created by setsid in pre_exec; SIGKILL is 9 on Unix.
        unsafe { kill(-(child.id() as i32), 9) };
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
        // SAFETY: pre_exec runs in the forked child before exec and
        // only calls async-signal-safe libc entry points: setsid,
        // dup2 of the IPC socket onto fd 3, setrlimit, and prctl.
        unsafe {
            command.pre_exec(move || {
                if setsid() < 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if dup2(worker_fd, 3) < 0 {
                    return Err(std::io::Error::last_os_error());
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
                Ok(())
            });
        }

        let mut child = command.spawn().map_err(|e| format!("worker spawn failed: {}", e))?;
        drop(worker_side);

        let counter = Arc::new(AtomicU64::new(0));
        let over_cap = Arc::new(AtomicBool::new(false));
        let out_thread = forward(child.stdout.take().expect("piped stdout"), std::io::stdout(), Arc::clone(&counter), request.output_cap, Arc::clone(&over_cap));
        let err_thread = forward(child.stderr.take().expect("piped stderr"), std::io::stderr(), Arc::clone(&counter), request.output_cap, Arc::clone(&over_cap));

        let mut ipc = BufReader::new(broker_side);
        let handshake = (|| -> Result<(), String> {
            ipc.get_mut().write_all(b"START\n").map_err(|e| format!("worker IPC write failed: {}", e))?;
            match read_frame(&mut ipc)? {
                Some(line) if line == "READY\n" => Ok(()),
                Some(line) => Err(format!("worker handshake frame '{}' is not READY", line.trim())),
                None => Err("worker closed IPC before READY".to_string()),
            }
        })();
        if let Err(message) = handshake {
            kill_group(&child);
            let _ = child.wait();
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
        let mut result: Option<WorkerResult> = None;
        let mut frame_error: Option<String> = None;
        let mut killed_for: Option<&str> = None;
        let status = loop {
            while let Ok(frame) = frame_rx.try_recv() {
                match frame {
                    Ok(Some(line)) if line == "RUNNING\n" => {
                        kill_at = request.deadline.map(|d| Instant::now() + d + Duration::from_millis(250));
                    }
                    Ok(Some(line)) => match decode_result(&line) {
                        Ok(decoded) => result = Some(decoded),
                        Err(message) => frame_error = Some(message),
                    },
                    Ok(None) => {}
                    Err(message) => frame_error = Some(message),
                }
            }
            if over_cap.load(Ordering::Relaxed) && killed_for.is_none() {
                killed_for = Some("output");
                kill_group(&child);
            }
            if let Some(at) = kill_at && Instant::now() >= at && killed_for.is_none() {
                killed_for = Some("deadline");
                kill_group(&child);
            }
            match child.try_wait().map_err(|e| format!("worker wait failed: {}", e))? {
                Some(status) => break status,
                None => std::thread::sleep(Duration::from_millis(5)),
            }
        };
        let _ = out_thread.join();
        let _ = err_thread.join();
        let _ = ipc_thread.join();
        while let Ok(frame) = frame_rx.try_recv() {
            match frame {
                Ok(Some(line)) if line == "RUNNING\n" => {}
                Ok(Some(line)) => match decode_result(&line) {
                    Ok(decoded) => result = Some(decoded),
                    Err(message) => frame_error = Some(message),
                },
                Ok(None) => {}
                Err(message) => frame_error = Some(message),
            }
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

        if let Some(signal) = status.signal() {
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

        let code = status.code().unwrap_or(1);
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
            None => Err("worker exited without a result frame".to_string()),
        }
    }

    /// Worker side of the handshake. Fails by name when fd 3 is
    /// not a broker socket, so the reserved flag alone never runs
    /// guest code. Returns the stream for the result frame.
    pub fn worker_handshake() -> Result<UnixStream, String> {
        // SAFETY: fd 3 is the broker socket dup2'ed in pre_exec;
        // ownership moves to the returned stream exactly once.
        let stream = unsafe { UnixStream::from_raw_fd(3) };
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

    pub fn send_running(stream: &mut UnixStream) {
        let _ = stream.write_all(b"RUNNING\n");
        let _ = stream.flush();
    }

    pub fn send_result(stream: &mut UnixStream, result: &WorkerResult) {
        let _ = stream.write_all(encode_result(result).as_bytes());
        let _ = stream.flush();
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

    // Seccomp deny list: syscalls guest code has no legitimate
    // use for in this VM (exec, ptrace, mount, modules, reboot,
    // swap, hostname, handle-based open, cross-process memory,
    // keyring, bpf, perf, userfaultfd, io_uring). EPERM, not
    // kill, so an unexpected caller fails visibly instead of
    // taking the worker down unnamed.
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    const DENIED_SYSCALLS: &[u32] = &[59, 322, 101, 165, 166, 155, 161, 169, 175, 313, 176, 246, 320, 167, 168, 170, 171, 172, 173, 303, 304, 310, 311, 248, 249, 250, 321, 298, 323, 425, 426, 427];
    #[cfg(all(target_os = "linux", target_arch = "aarch64"))]
    const DENIED_SYSCALLS: &[u32] = &[221, 281, 117, 40, 39, 41, 51, 142, 105, 273, 106, 104, 224, 225, 161, 162, 265, 264, 270, 271, 217, 218, 219, 280, 241, 282, 425, 426, 427];

    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    pub fn install_seccomp() -> Result<(), String> {
        // Classic BPF over seccomp_data: load nr (offset 0), for
        // each denied number jump to the EPERM return, else allow.
        #[repr(C)]
        struct SockFilter { code: u16, jt: u8, jf: u8, k: u32 }
        #[repr(C)]
        struct SockFprog { len: u16, filter: *const SockFilter }
        const BPF_LD_W_ABS: u16 = 0x20;
        const BPF_JMP_JEQ_K: u16 = 0x15;
        const BPF_RET_K: u16 = 0x06;
        const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
        const SECCOMP_RET_ERRNO_EPERM: u32 = 0x0005_0000 | 1;

        let mut program = Vec::with_capacity(DENIED_SYSCALLS.len() + 3);
        program.push(SockFilter { code: BPF_LD_W_ABS, jt: 0, jf: 0, k: 0 });
        for (index, &nr) in DENIED_SYSCALLS.iter().enumerate() {
            let remaining = (DENIED_SYSCALLS.len() - index) as u8;
            program.push(SockFilter { code: BPF_JMP_JEQ_K, jt: remaining, jf: 0, k: nr });
        }
        program.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ALLOW });
        program.push(SockFilter { code: BPF_RET_K, jt: 0, jf: 0, k: SECCOMP_RET_ERRNO_EPERM });

        let fprog = SockFprog { len: program.len() as u16, filter: program.as_ptr() };
        // SAFETY: fprog points to the live program vector for the
        // call; PR_SET_SECCOMP is 22, SECCOMP_MODE_FILTER is 2.
        if unsafe { prctl(22, 2, &fprog as *const SockFprog as usize, 0, 0) } != 0 {
            return Err(format!("seccomp install failed: {}", std::io::Error::last_os_error()));
        }
        Ok(())
    }

    #[cfg(not(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64"))))]
    pub fn install_seccomp() -> Result<(), String> {
        // No seccomp on this platform; rlimits, process group,
        // env scrub, and layer 1 still apply. Stated in docs.
        Ok(())
    }
}

#[cfg(unix)]
pub use unix::{apply_limits, install_seccomp, run_broker, send_result, send_running, worker_handshake, BrokerRequest};

#[cfg(not(unix))]
pub fn run_broker_unavailable() -> i32 {
    eprintln!("dalvikvm: sandbox isolation failed: process isolation is not supported on this platform; --sandbox layer 1 still runs in-process");
    1
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
