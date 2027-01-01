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
//! unavailable by name. On Windows and other non-Unix platforms
//! isolation fails by name instead of silently running
//! in-process. The worker entry point is the
//! CLI's reserved `--sandbox-worker` flag; embedders get the
//! limits type and the frame codec, not a second VM entry point.

use std::io::{BufRead, Read};

#[cfg(any(not(unix), test))]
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
}

impl WorkerHardening {
    pub fn report(&self) -> String {
        format!("landlock={} seccomp={} uid={}", self.landlock, self.seccomp, self.uid)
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

#[cfg(unix)]
mod unix {
    use super::*;
    use std::ffi::OsString;
    use std::io::{BufReader, Write};
    use std::os::unix::io::FromRawFd;
    use std::os::unix::net::UnixStream;
    use std::os::unix::process::{CommandExt, ExitStatusExt};
    use std::path::PathBuf;
    use std::process::{Child, Command, Stdio};
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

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

    /// Everything the broker needs from the parsed CLI. The worker
    /// argv already carries the in-process sandbox flags; the
    /// broker adds the
    /// reserved worker flag and consumes the isolation flags.
    pub struct BrokerRequest {
        pub worker_args: Vec<OsString>,
        pub limits: SandboxLimits,
        pub deadline: Option<Duration>,
        pub output_cap: u64,
        pub allow_env: Vec<String>,
        pub show_stats: bool,
        // Policy allows some network reach: the worker keeps the
        // host net namespace and socket syscalls; in-process host
        // checks and Landlock port rules still gate connects.
        pub net_allowed: bool,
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
                        kill_group(&child);
                        let _ = child.wait();
                        return Err(format!("worker namespace status read failed: {}", e));
                    }
                }
            }
            #[cfg(not(target_os = "linux"))]
            0u16
        };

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
        let mut running_report: Option<String> = None;
        let mut result: Option<WorkerResult> = None;
        let mut frame_error: Option<String> = None;
        let mut killed_for: Option<&str> = None;
        // One frame handler for both drain points. Only the first
        // RUNNING starts the deadline clock: a guest that escapes
        // the in-process policy far enough to write fd 3 must not extend its
        // own deadline or forge a second result.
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
            handle_frame!(frame, false);
        }
        let _ = kill_at;
        if request.show_stats {
            let report = running_report.as_deref().filter(|r| !r.is_empty()).unwrap_or("landlock=unknown seccomp=unknown uid=unknown");
            eprintln!("dalvikvm: sandbox isolation {} namespaces={}", report, namespace_names(namespace_mask));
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
            None => Err(format!("worker exited without a result frame (exit code {}; memory limit {} bytes may have been hit)", code, limits.memory_bytes)),
        }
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
            Ok(WorkerHardening { landlock, seccomp, uid })
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = request;
            Ok(WorkerHardening {
                landlock: "unavailable-macos".to_string(),
                seccomp: "unavailable-macos".to_string(),
                uid: "host".to_string(),
            })
        }
    }

    pub fn send_running_report(stream: &mut UnixStream, hardening: &WorkerHardening) {
        let _ = stream.write_all(format!("RUNNING {}\n", hardening.report()).as_bytes());
        let _ = stream.flush();
    }
}

#[cfg(unix)]
pub use unix::{apply_limits, harden_worker, install_seccomp, run_broker, send_result, send_running, send_running_report, worker_handshake, BrokerRequest};

#[cfg(not(unix))]
pub fn harden_worker(_request: &HardenRequest) -> Result<WorkerHardening, String> {
    Err("worker hardening is not supported on this platform".to_string())
}

// The named failure carries the limits and policy quotas that
// cannot be applied, so a non-Unix run never silently drops
// them and never runs the guest in-process instead.
#[cfg(any(not(unix), test))]
fn broker_unavailable_message(limits: &SandboxLimits, policy: &SandboxPolicy) -> String {
    format!(
        "dalvikvm: sandbox isolation failed: process isolation is not supported on this platform; \
         sandbox limits (memory={} cpu_seconds={} file_size={} open_files={}) and policy quotas \
         (deadline={:?} output_bytes={:?}) were not applied; --sandbox still runs in-process",
        limits.memory_bytes, limits.cpu_seconds, limits.file_size_bytes, limits.open_files, policy.deadline, policy.output_bytes
    )
}

#[cfg(not(unix))]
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

}
