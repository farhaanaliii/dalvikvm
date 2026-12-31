// Sandbox layer 1: in-process policy for untrusted guest code.
//
// A Vm with no policy is unrestricted and keeps existing behavior
// exactly. With a policy, host access is deny-by-default: file,
// network, process, and environment natives trap unless the call is
// inside a scoped allow (a canonical root, a host, an env name) or
// the exact native identity is allowlisted. Fuel, deadline, heap,
// stack, output, and host quotas bound resource use. A trap is a
// Rust panic payload, so guest try/catch cannot catch it; embedders
// catch SandboxTrap with catch_unwind, then call
// Vm::reset_after_budget_abort before reusing or dropping the Vm.
//
// This is not OS isolation. A bug in a native body is an escape, and
// a blocking native call (socket or file I/O, sleep, monitor wait)
// is only checked again after it returns.

use super::*;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SandboxPolicy {
    pub fuel: Option<u64>,
    pub deadline: Option<Duration>,
    pub heap_bytes: Option<usize>,
    pub stack_depth: Option<usize>,
    pub output_bytes: Option<u64>,
    pub max_file_opens: Option<u64>,
    pub max_socket_opens: Option<u64>,
    pub max_threads: Option<u64>,
    pub max_native_calls: Option<u64>,
    pub allow_roots: Vec<PathBuf>,
    pub allow_hosts: Vec<String>,
    pub allow_env: Vec<String>,
    // Exact native identities, "java/io/File.exists", or a whole
    // class, "java/io/File.*". An allowlisted identity skips the
    // category deny; quotas still count it.
    pub allow_native: Vec<String>,
}

impl SandboxPolicy {
    // Deny file/net/process/env, no quotas beyond the Vm defaults
    // for heap and stack. Callers add quotas and scoped allows.
    pub fn deny_host() -> Self {
        Self::default()
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SandboxStats {
    pub native_calls: u64,
    pub denied: u64,
    pub traps: u64,
    pub output_bytes: u64,
    pub file_opens: u64,
    pub socket_opens: u64,
    pub threads_started: u64,
    pub fuel_steps: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SandboxTrapKind {
    Fuel,
    Deadline,
    Heap,
    Stack,
    Output,
    File,
    Net,
    Process,
    Env,
    Thread,
    Unsafe,
    Quota,
}

impl SandboxTrapKind {
    pub fn name(self) -> &'static str {
        match self {
            Self::Fuel => "fuel",
            Self::Deadline => "deadline",
            Self::Heap => "heap",
            Self::Stack => "stack",
            Self::Output => "output",
            Self::File => "file",
            Self::Net => "net",
            Self::Process => "process",
            Self::Env => "env",
            Self::Thread => "thread",
            Self::Unsafe => "unsafe",
            Self::Quota => "quota",
        }
    }
}

// Panic payload for every sandbox trap. Guest code cannot catch it:
// guest exceptions travel the Result channel, this unwinds past it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SandboxTrap {
    pub kind: SandboxTrapKind,
    pub detail: String,
}

impl std::fmt::Display for SandboxTrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "sandbox trap ({}): {}", self.kind.name(), self.detail)
    }
}

impl std::error::Error for SandboxTrap {}

pub(crate) struct SandboxState {
    pub(crate) policy: SandboxPolicy,
    pub(crate) stats: SandboxStats,
    pub(crate) deadline_at: Option<Instant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Category {
    File,
    Net,
    Process,
    Env,
    Thread,
    Unsafe,
}

impl Category {
    fn kind(self) -> SandboxTrapKind {
        match self {
            Self::File => SandboxTrapKind::File,
            Self::Net => SandboxTrapKind::Net,
            Self::Process => SandboxTrapKind::Process,
            Self::Env => SandboxTrapKind::Env,
            Self::Thread => SandboxTrapKind::Thread,
            Self::Unsafe => SandboxTrapKind::Unsafe,
        }
    }
}

// Pure value operations on host-shaped objects: no host access, so
// no deny. Anything not listed here and in a host category traps.
fn is_pure(class: &str, method: &str) -> bool {
    match class {
        "java/io/File" => matches!(method, "getName" | "getPath" | "getParent" | "getParentFile" | "isAbsolute" | "toString" | "hashCode" | "equals" | "compareTo" | "toPath" | "toURI" | "<init>"),
        "java/nio/file/Path" => !matches!(method, "toRealPath"),
        "java/nio/file/Paths" | "java/nio/file/FileSystems" => matches!(method, "get" | "getDefault" | "getPath" | "getSeparator" | "getRootDirectories" | "getFileStores" | "supportedFileAttributeViews" | "isOpen" | "provider"),
        "java/net/URI" => !matches!(method, "toURL"),
        "java/net/URL" => !matches!(method, "openStream" | "openConnection" | "getContent"),
        "java/net/InetAddress" => matches!(method, "getByAddress" | "getLoopbackAddress" | "getAddress" | "getHostAddress" | "isAnyLocalAddress" | "isLoopbackAddress" | "isLinkLocalAddress" | "isSiteLocalAddress" | "isMulticastAddress" | "isMCNodeLocal" | "isMCLinkLocal" | "isMCSiteLocal" | "isMCOrgLocal" | "isMCGlobal" | "equals" | "hashCode" | "toString"),
        "java/net/InetSocketAddress" => matches!(method, "<init>" | "getPort" | "getHostName" | "getHostString" | "getAddress" | "isUnresolved" | "equals" | "hashCode" | "toString"),
        _ => false,
    }
}

fn classify(class: &str, method: &str) -> Option<Category> {
    if is_pure(class, method) {
        return None;
    }

    if class.contains("Unsafe") || (class == "java/lang/System" && matches!(method, "load" | "loadLibrary")) || (class == "java/lang/ClassLoader" && method.starts_with("defineClass")) {
        return Some(Category::Unsafe);
    }

    if class == "java/lang/System" && method == "getenv" {
        return Some(Category::Env);
    }

    if class.starts_with("java/lang/Process") || class == "java/lang/UNIXProcess" || (class == "java/lang/Runtime" && matches!(method, "exec" | "exit" | "halt")) || (class == "java/lang/System" && method == "exit") {
        return Some(Category::Process);
    }

    if (class == "java/lang/Thread" && method == "start")
        || (class.contains("Executor") && matches!(method, "execute" | "submit" | "invokeAll" | "invokeAny"))
        || (class == "java/util/concurrent/CompletableFuture" && matches!(method, "supplyAsync" | "runAsync"))
        || (class == "java/util/Timer" && method.starts_with("schedule"))
    {
        return Some(Category::Thread);
    }

    if class.starts_with("java/net/") || class.starts_with("javax/net/") || class.starts_with("sun/net/") || class.starts_with("jdk/internal/net") || class.starts_with("java/rmi/") || class.starts_with("javax/naming/")
        || matches!(class, "java/nio/channels/SocketChannel" | "java/nio/channels/ServerSocketChannel" | "java/nio/channels/DatagramChannel" | "java/nio/channels/AsynchronousSocketChannel" | "java/nio/channels/AsynchronousServerSocketChannel" | "java/nio/channels/Channels")
        || (class == "java/sql/DriverManager" && method == "getConnection")
    {
        return Some(Category::Net);
    }

    if class.starts_with("java/nio/file/")
        || matches!(class, "java/io/File" | "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile" | "java/io/FileReader" | "java/io/FileWriter" | "java/io/Console" | "java/nio/channels/FileChannel" | "java/nio/channels/AsynchronousFileChannel" | "java/util/zip/ZipFile" | "java/util/jar/JarFile")
        || ((class == "java/lang/ClassLoader" || class == "java/lang/Class") && matches!(method, "getResource" | "getResourceAsStream" | "findResource" | "findResources" | "getResources"))
        || (class == "java/util/ResourceBundle" && method == "getBundle")
    {
        return Some(Category::File);
    }

    None
}

fn is_file_open(class: &str, method: &str) -> bool {
    (matches!(class, "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile" | "java/io/FileReader" | "java/io/FileWriter" | "java/util/zip/ZipFile" | "java/util/jar/JarFile") && method == "<init>")
        || (class == "java/nio/file/Files" && matches!(method, "newInputStream" | "newOutputStream" | "newBufferedReader" | "newBufferedWriter" | "newByteChannel"))
        || (matches!(class, "java/nio/channels/FileChannel" | "java/nio/channels/AsynchronousFileChannel") && method == "open")
}

fn is_socket_open(class: &str, method: &str) -> bool {
    (matches!(class, "java/net/Socket" | "java/net/ServerSocket" | "java/net/DatagramSocket" | "java/net/MulticastSocket") && matches!(method, "<init>" | "connect" | "bind" | "accept" | "receive"))
        || (class.contains("SocketChannel") && matches!(method, "open" | "connect" | "bind" | "accept"))
        || (class == "java/net/URL" && matches!(method, "openStream" | "openConnection" | "getContent"))
}

impl Vm {
    // Install or remove the sandbox policy. Set it before running
    // guest code. Fuel, heap, and stack quotas apply through the
    // existing Vm limits; exit becomes a guest-visible throw so
    // System.exit cannot kill the host. Removing the policy
    // restores unlimited fuel and process exit; heap and stack
    // limits stay where the policy put them.
    pub fn set_sandbox(&mut self, policy: Option<SandboxPolicy>) {
        match policy {
            Some(policy) => {
                self.set_execution_budget(policy.fuel);
                if let Some(bytes) = policy.heap_bytes {
                    self.max_heap_bytes = bytes;
                }
                if let Some(depth) = policy.stack_depth {
                    self.max_stack_depth = depth;
                }
                self.exit_behavior = ExitBehavior::Throw;
                let deadline_at = policy.deadline.map(|d| Instant::now() + d);
                self.sandbox = Some(SandboxState { policy, stats: SandboxStats::default(), deadline_at });
            }
            None => {
                self.sandbox = None;
                self.set_execution_budget(None);
                self.exit_behavior = ExitBehavior::Process;
            }
        }
    }

    pub fn sandbox_policy(&self) -> Option<&SandboxPolicy> {
        self.sandbox.as_ref().map(|state| &state.policy)
    }

    pub fn sandbox_stats(&self) -> Option<SandboxStats> {
        self.sandbox.as_ref().map(|state| {
            let mut stats = state.stats;
            stats.fuel_steps = self.budget_steps;
            stats
        })
    }

    // Noncatchable trap. Clears the same state the budget abort
    // clears, so the unwind leaves no dangling frames or monitors.
    pub(crate) fn sandbox_trap(&mut self, kind: SandboxTrapKind, detail: String) -> ! {
        if let Some(state) = &mut self.sandbox {
            state.stats.traps += 1;
            if matches!(kind, SandboxTrapKind::File | SandboxTrapKind::Net | SandboxTrapKind::Process | SandboxTrapKind::Env | SandboxTrapKind::Unsafe) {
                state.stats.denied += 1;
            }
        }
        self.call_stack.clear();
        self.release_monitors();
        self.release_reentrant_locks();
        self.gc_suppress = 0;
        std::panic::panic_any(SandboxTrap { kind, detail });
    }

    // Fuel and deadline, checked at the interpreter checkpoint.
    // Returns true when a sandbox handled the checkpoint.
    pub(crate) fn sandbox_checkpoint(&mut self) -> bool {
        let Some(state) = &self.sandbox else {
            return false;
        };

        if let Some(deadline_at) = state.deadline_at && Instant::now() >= deadline_at {
            self.sandbox_trap(SandboxTrapKind::Deadline, "deadline exceeded".to_string());
        }

        if let Some(depth) = state.policy.stack_depth && self.call_stack.len() > depth {
            let used = self.call_stack.len();
            self.sandbox_trap(SandboxTrapKind::Stack, format!("stack quota exceeded: {} frames over a limit of {}", used, depth));
        }

        if let Some(limit) = state.policy.fuel {
            self.budget_steps = self.budget_steps.saturating_add(BUDGET_CHECKPOINT_STEPS);
            if self.budget_steps > limit {
                let steps = self.budget_steps;
                self.budget_exceeded = true;
                self.sandbox_trap(SandboxTrapKind::Fuel, format!("fuel exceeded: {} steps over a limit of {}", steps, limit));
            }
        }

        true
    }

    fn guest_string(&self, id: u32) -> Option<String> {
        self.heap.get_string(id).map(|s| s.to_string())
    }

    fn field_string(&self, id: u32, field: &str) -> Option<String> {
        match self.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(field).and_then(|&fid| self.guest_string(fid)),
            _ => None,
        }
    }

    // Every path-shaped value in the call: string arguments, File
    // and Path objects (path field), and the receiver. A scoped
    // allow must cover all of them, so a second path argument
    // cannot ride along behind an allowed first one.
    fn call_paths(&self, args: &[u32]) -> Vec<String> {
        let mut paths = Vec::new();
        for &arg in args {
            if arg == 0 {
                continue;
            }
            if let Some(text) = self.guest_string(arg) {
                paths.push(text);
            } else if let Some(path) = self.field_string(arg, FIELD_PATH) {
                paths.push(path);
            }
        }
        paths
    }

    fn call_hosts(&self, args: &[u32]) -> Vec<String> {
        let mut hosts = Vec::new();
        for &arg in args {
            if arg == 0 {
                continue;
            }
            if let Some(text) = self.guest_string(arg) {
                hosts.push(text);
            }
            for field in ["host", "hostName"] {
                if let Some(host) = self.field_string(arg, field) && !host.is_empty() {
                    hosts.push(host);
                }
            }
        }
        hosts
    }

    fn path_allowed(&self, roots: &[PathBuf], raw: &str) -> bool {
        let Some(candidate) = canonical_candidate(raw) else {
            return false;
        };
        roots.iter().any(|root| {
            let Some(root) = canonical_candidate(&root.to_string_lossy()) else {
                return false;
            };
            candidate == root || candidate.starts_with(&root)
        })
    }

    fn host_allowed(&self, allowed: &[String], args: &[u32], hosts: &[String]) -> bool {
        if hosts.is_empty() {
            return false;
        }
        let ports: Vec<i64> = args.iter().map(|&arg| arg as i32 as i64).collect();
        hosts.iter().all(|host| {
            allowed.iter().any(|entry| {
                match entry.rsplit_once(':') {
                    Some((name, port)) if !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit()) => {
                        name.eq_ignore_ascii_case(host) && port.parse::<i64>().is_ok_and(|p| ports.contains(&p))
                    }
                    _ => entry.eq_ignore_ascii_case(host),
                }
            })
        })
    }

    fn charge_quota(&mut self, used: u64, limit: Option<u64>, what: &str) {
        if let Some(limit) = limit && used > limit {
            self.sandbox_trap(SandboxTrapKind::Quota, format!("{} quota exceeded: {} over a limit of {}", what, used, limit));
        }
    }

    fn charge_output(&mut self, class: &str, method: &str, args: &[u32]) {
        if !matches!(class, "java/io/PrintStream" | "java/io/PrintWriter" | "java/io/Console")
            || !(method.starts_with("print") || method.starts_with("write") || method == "append" || method == "format" || method == "printf")
        {
            return;
        }

        // Charge the visible argument: string length, byte or char
        // array length, or a fixed word for primitives. Newline
        // forms charge one extra byte.
        let mut bytes = u64::from(method.starts_with("println"));
        for &arg in args.iter().skip(1) {
            if let Some(text) = self.guest_string(arg) {
                bytes += text.len() as u64;
            } else if let Some(DalvikObject::Array { data, .. }) = self.heap.get(arg) {
                bytes += match data {
                    ArrayData::Byte(values) => values.len() as u64,
                    ArrayData::Char(values) => values.len() as u64,
                    ArrayData::Object(values) => values.len() as u64 * 8,
                    _ => 8,
                };
            } else {
                bytes += 8;
            }
        }

        let Some(state) = &mut self.sandbox else {
            return;
        };
        state.stats.output_bytes = state.stats.output_bytes.saturating_add(bytes);
        let used = state.stats.output_bytes;
        let limit = state.policy.output_bytes;
        if let Some(limit) = limit && used > limit {
            self.sandbox_trap(SandboxTrapKind::Output, format!("output quota exceeded: {} bytes over a limit of {}", used, limit));
        }
    }

    // The one native gate. Every native invocation route calls it
    // before the body runs: invoke_native_body, the
    // invoke_native_target fast path, the interpreter dispatch_hit
    // direct-body path, and ancestor retries (count = false there,
    // the first call already counted). No policy, no cost beyond
    // one Option check.
    pub(crate) fn sandbox_gate(&mut self, class: &str, method: &str, args: &[u32], count: bool) {
        if self.sandbox.is_none() {
            return;
        }

        if count {
            let state = self.sandbox.as_mut().unwrap();
            state.stats.native_calls += 1;
            let used = state.stats.native_calls;
            let limit = state.policy.max_native_calls;
            self.charge_quota(used, limit, "native call");
        }

        self.charge_output(class, method, args);

        let Some(category) = classify(class, method) else {
            return;
        };

        let identity = format!("{}.{}", class, method);
        let state = self.sandbox.as_ref().unwrap();
        if state.policy.allow_native.iter().any(|entry| entry == &identity || entry.strip_suffix(".*").is_some_and(|prefix| prefix == class)) {
            return;
        }

        let allowed = match category {
            Category::File => {
                let paths = self.call_paths(args);
                if paths.is_empty() {
                    // Already-open stream: the open was gated, reads
                    // and writes on it carry no new path. Opening
                    // forms and static file operations always carry
                    // a path, so an empty candidate set there traps.
                    method != "<init>" && !matches!(class, "java/nio/file/Files" | "java/lang/ClassLoader" | "java/lang/Class" | "java/util/ResourceBundle")
                } else {
                    paths.iter().all(|path| self.path_allowed(&state.policy.allow_roots, path))
                }
            }
            Category::Net => {
                let hosts = self.call_hosts(args);
                if hosts.is_empty() {
                    // Established socket traffic and accept on an
                    // already-gated server socket carry no host.
                    !matches!(method, "<init>" | "connect" | "bind" | "open" | "getByName" | "getAllByName" | "getLocalHost" | "openStream" | "openConnection" | "getContent" | "getConnection")
                } else {
                    self.host_allowed(&state.policy.allow_hosts, args, &hosts)
                }
            }
            Category::Env => {
                let names = self.call_hosts(args);
                !names.is_empty() && names.iter().all(|name| state.policy.allow_env.iter().any(|entry| entry == name))
            }
            Category::Process | Category::Unsafe => false,
            Category::Thread => true,
        };

        if !allowed {
            self.sandbox_trap(category.kind(), format!("{} denied by sandbox policy", identity.replace('/', ".")));
        }

        // Quotas count allowed host operations.
        let (file_used, file_limit, socket_used, socket_limit, thread_used, thread_limit) = {
            let state = self.sandbox.as_mut().unwrap();
            if is_file_open(class, method) {
                state.stats.file_opens += 1;
            }
            if is_socket_open(class, method) {
                state.stats.socket_opens += 1;
            }
            if category == Category::Thread {
                state.stats.threads_started += 1;
            }
            (state.stats.file_opens, state.policy.max_file_opens, state.stats.socket_opens, state.policy.max_socket_opens, state.stats.threads_started, state.policy.max_threads)
        };
        if is_file_open(class, method) {
            self.charge_quota(file_used, file_limit, "file open");
        }
        if is_socket_open(class, method) {
            self.charge_quota(socket_used, socket_limit, "socket open");
        }
        if category == Category::Thread && let Some(limit) = thread_limit && thread_used > limit {
            self.sandbox_trap(SandboxTrapKind::Thread, format!("thread quota exceeded: {} over a limit of {}", thread_used, limit));
        }
    }
}

// Canonical form for the root check: absolute, lexically normalized,
// with the longest existing ancestor resolved through symlinks, so
// a symlink inside an allowed root pointing out does not pass, and
// a not-yet-created file inside the root still does.
fn canonical_candidate(raw: &str) -> Option<PathBuf> {
    if raw.is_empty() {
        return None;
    }
    let path = Path::new(raw);
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().ok()?.join(path)
    };

    let mut ancestor = absolute.as_path();
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    let resolved = loop {
        match std::fs::canonicalize(ancestor) {
            Ok(real) => break real,
            Err(_) => {
                tail.push(ancestor.file_name()?.to_os_string());
                ancestor = ancestor.parent()?;
            }
        }
    };

    let mut out = resolved;
    for part in tail.iter().rev() {
        if part == ".." {
            out.pop();
        } else if part != "." {
            out.push(part);
        }
    }

    // Lexical cleanup for any .. that survived inside the tail.
    let mut clean = PathBuf::new();
    for component in out.components() {
        match component {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    Some(clean)
}
