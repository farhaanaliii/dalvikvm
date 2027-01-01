// In-process sandbox policy for untrusted guest code.
//
// A Vm with no policy is unrestricted and keeps existing behavior
// exactly. With a policy, every native identity is classified
// centrally below as pure, file, network, process, environment,
// thread, unsafe, or other host access, and an identity in no
// classified family is denied as unclassified. File, network, and
// environment natives trap unless the call is inside a scoped
// allow (a canonical root, a host, an env name) or the exact
// native identity is allowlisted. Fuel, deadline, heap,
// stack, output, and host quotas bound resource use. A trap unwinds
// guest frames internally, so guest try/catch cannot catch it; the
// public boundary returns it as ExecuteError::Trap. Call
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
    Host,
    Unclassified,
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
            Self::Host => "host",
            Self::Unclassified => "unclassified",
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
    Pure,
    File,
    Net,
    Process,
    Env,
    Thread,
    Unsafe,
    Host,
    Unclassified,
}

impl Category {
    fn kind(self) -> SandboxTrapKind {
        match self {
            Self::Pure => SandboxTrapKind::Host,
            Self::File => SandboxTrapKind::File,
            Self::Net => SandboxTrapKind::Net,
            Self::Process => SandboxTrapKind::Process,
            Self::Env => SandboxTrapKind::Env,
            Self::Thread => SandboxTrapKind::Thread,
            Self::Unsafe => SandboxTrapKind::Unsafe,
            Self::Host => SandboxTrapKind::Host,
            Self::Unclassified => SandboxTrapKind::Unclassified,
        }
    }
}

// First parameter type of a signature, for constructors whose host
// reach depends on the overload: PrintStream(String/File) opens a
// host file, PrintStream(OutputStream) only wraps a gated stream.
fn first_param(sig: Option<&str>) -> &str {
    let Some(sig) = sig else {
        return "";
    };
    let Some(rest) = sig.strip_prefix('(') else {
        return "";
    };
    if let Some(object) = rest.strip_prefix('L') {
        return object.split(';').next().unwrap_or("");
    }
    rest.get(..1).unwrap_or("")
}

fn is_exception(class: &str) -> bool {
    let name = class.rsplit('/').next().unwrap_or(class);
    name.ends_with("Exception") || name.ends_with("Error") || name.ends_with("Throwable")
}

// Pure families: value, collection, text, math, time, buffer,
// charset, crypto-compute, DOM, and in-memory stream natives with
// no host reach. Every host-reaching identity inside these
// packages is carved out in classify() before this is consulted,
// so a new host native in a pure package must be carved out there
// in the same change. Anything outside these families and the
// host categories is unclassified and denied.
fn is_pure_family(class: &str) -> bool {
    class.starts_with("java/lang/")
        || class.starts_with("java/util/")
        || class.starts_with("java/math/")
        || class.starts_with("java/text/")
        || class.starts_with("java/time/")
        || class.starts_with("java/nio/")
        || class.starts_with("java/io/")
        || class.starts_with("java/security/")
        || class.starts_with("javax/crypto/")
        || class.starts_with("org/w3c/dom/")
        || class.starts_with("org/xml/sax/")
        || class.starts_with("javax/xml/namespace/")
        || matches!(class, "android/os/Bundle" | "android/os/Parcelable" | "android/content/Intent" | "javax/security/auth/Destroyable" | "javax/security/auth/x500/X500Principal" | "javax/lang/model/SourceVersion" | "java/sql/Date" | "java/sql/Time" | "java/sql/Timestamp")
}

// Value objects in host packages: path, URI, address, and enum
// forms that touch no host state until a gated operation uses them.
fn is_pure_value(class: &str, method: &str) -> bool {
    match class {
        "java/io/File" => matches!(method, "getName" | "getPath" | "getParent" | "getParentFile" | "isAbsolute" | "toString" | "hashCode" | "equals" | "compareTo" | "toPath" | "toURI" | "<init>"),
        "java/nio/file/Path" => !matches!(method, "toRealPath" | "register"),
        "java/nio/file/Paths" => method == "get",
        "java/nio/file/FileSystems" => matches!(method, "getDefault"),
        "java/nio/file/FileSystem" => matches!(method, "getPath" | "getSeparator" | "getRootDirectories" | "getFileStores" | "supportedFileAttributeViews" | "isOpen" | "provider" | "getPathMatcher" | "getUserPrincipalLookupService" | "close"),
        "java/net/URI" => method != "toURL",
        "java/net/URL" => !matches!(method, "openStream" | "openConnection" | "getContent"),
        "java/net/URLEncoder" | "java/net/URLDecoder" | "java/net/Proxy" | "java/net/SocketAddress" | "java/net/SocketPermission" | "java/net/IDN" | "java/net/ProxySelector" | "java/net/Proxy$Type" => true,
        // TLS configuration, parameters, and trust computation
        // touch no host state; the socket a factory creates is
        // the gated operation, so createSocket forms stay Net.
        "javax/net/SocketFactory" | "javax/net/ServerSocketFactory" | "javax/net/ssl/SSLSocketFactory" | "javax/net/ssl/SSLServerSocketFactory" => !matches!(method, "createSocket" | "createServerSocket"),
        "javax/net/ssl/SSLContext" | "javax/net/ssl/TrustManagerFactory" | "javax/net/ssl/KeyManagerFactory" | "javax/net/ssl/SSLParameters" | "javax/net/ssl/HostnameVerifier" | "javax/net/ssl/TrustManager" | "javax/net/ssl/X509TrustManager" | "javax/net/ssl/KeyManager" | "javax/net/ssl/X509KeyManager" => true,
        "android/os/Build" | "android/os/Build$VERSION" | "android/net/ssl/SSLSockets" | "android/security/NetworkSecurityPolicy" | "android/net/http/X509TrustManagerExtensions" => true,
        "java/net/InetAddress" => matches!(method, "getByAddress" | "getLoopbackAddress" | "getAddress" | "getHostAddress" | "isAnyLocalAddress" | "isLoopbackAddress" | "isLinkLocalAddress" | "isSiteLocalAddress" | "isMulticastAddress" | "isMCNodeLocal" | "isMCLinkLocal" | "isMCSiteLocal" | "isMCOrgLocal" | "isMCGlobal" | "equals" | "hashCode" | "toString"),
        "java/net/InetSocketAddress" => matches!(method, "<init>" | "getPort" | "getHostName" | "getHostString" | "getAddress" | "isUnresolved" | "equals" | "hashCode" | "toString"),
        _ => is_exception(class),
    }
}

// The one classification table. Order matters: exact host
// identities first, pure values next, pure families after, and
// unclassified denied last. Dynamic shapes whose reach depends on
// argument objects (file: URLs, XML system identifiers, the
// standard input stream) are reclassified in sandbox_gate().
fn classify(class: &str, method: &str, sig: Option<&str>) -> Category {
    // Class initialization of a classified class runs no host
    // body in this VM; the operations it enables gate themselves.
    if method == "<clinit>" && (is_pure_family(class) || is_pure_value(class, method) || class.starts_with("java/net/") || class.starts_with("javax/net/") || class.starts_with("javax/xml/")) {
        return Category::Pure;
    }

    if class.contains("Unsafe")
        || class.starts_with("java/lang/instrument/")
        || matches!(class, "java/io/ObjectInputStream" | "java/io/ObjectOutputStream" | "java/security/AccessController")
        || (class == "java/lang/System" && matches!(method, "load" | "loadLibrary" | "setSecurityManager"))
        || (class == "java/lang/ClassLoader" && method.starts_with("defineClass"))
        || (class.starts_with("java/lang/invoke/MethodHandles") && matches!(method, "defineClass" | "defineHiddenClass" | "privateLookupIn"))
        || (class == "java/lang/reflect/AccessibleObject" && matches!(method, "setAccessible" | "trySetAccessible"))
    {
        return Category::Unsafe;
    }

    if (class == "java/lang/System" && matches!(method, "getenv" | "getProperty" | "setProperty" | "clearProperty" | "getProperties"))
        || (class == "java/lang/ProcessBuilder" && method == "environment")
    {
        return Category::Env;
    }

    if class.starts_with("java/lang/Process")
        || class == "java/lang/UNIXProcess"
        || (class == "java/lang/Runtime" && matches!(method, "exec" | "exit" | "halt" | "load" | "loadLibrary" | "addShutdownHook" | "removeShutdownHook"))
        || (class == "java/lang/System" && method == "exit")
    {
        return Category::Process;
    }

    if (class == "java/lang/Thread" && method == "start")
        || (class.contains("Executor") && matches!(method, "execute" | "submit" | "invokeAll" | "invokeAny" | "schedule" | "scheduleAtFixedRate" | "scheduleWithFixedDelay") || class == "java/util/concurrent/Executors" && method.starts_with("new"))
        || (class == "java/util/concurrent/ForkJoinPool" && matches!(method, "<init>" | "commonPool" | "execute" | "submit" | "invoke"))
        || (class == "java/util/concurrent/CompletableFuture" && matches!(method, "supplyAsync" | "runAsync"))
        || (class == "java/util/Timer" && method.starts_with("schedule"))
        || (class == "java/lang/Thread" && method == "startVirtualThread")
    {
        return Category::Thread;
    }

    // Other host reach with no scoped allow: console and standard
    // streams, host entropy, host clock zone, management and
    // logging output, watch and selector services, preferences.
    if matches!(class, "java/io/Console" | "java/security/SecureRandom" | "java/util/logging/Logger" | "java/util/logging/LogManager" | "java/util/logging/ConsoleHandler" | "android/util/Log" | "java/nio/file/WatchService" | "java/nio/file/WatchKey" | "java/nio/channels/Selector" | "java/nio/channels/Pipe" | "java/nio/channels/AsynchronousChannelGroup")
        || class.starts_with("java/lang/management/")
        || class.starts_with("java/util/prefs/")
        || class.starts_with("java/nio/channels/spi/")
        || (class == "java/lang/System" && matches!(method, "console" | "setIn" | "setOut" | "setErr" | "inheritedChannel"))
        || (class == "java/lang/Runtime" && method == "availableProcessors")
        || (class == "java/lang/Thread" && matches!(method, "getAllStackTraces" | "dumpStack"))
        || (class == "java/lang/ThreadGroup" && matches!(method, "enumerate" | "list"))
        || (class == "java/util/UUID" && method == "randomUUID")
        || (class == "java/time/ZoneId" && method == "systemDefault")
        || (class == "java/time/Clock" && method.starts_with("system"))
        || (class == "java/security/Security" && matches!(method, "getProperty" | "setProperty" | "getProviders" | "getProvider" | "addProvider" | "insertProviderAt" | "removeProvider"))
        || (class == "java/security/Policy" && matches!(method, "getPolicy" | "setPolicy"))
        || (class == "java/nio/file/FileSystem" && method == "newWatchService")
        || (class == "java/nio/file/Path" && method == "register")
    {
        return Category::Host;
    }

    // Constructors that open a host file only in their path forms.
    if matches!(class, "java/io/PrintStream" | "java/io/PrintWriter" | "java/util/Formatter") && method == "<init>" {
        return if matches!(first_param(sig), "java/lang/String" | "java/io/File") { Category::File } else { Category::Pure };
    }
    if class == "java/util/Scanner" && method == "<init>" {
        return if matches!(first_param(sig), "java/io/File" | "java/nio/file/Path" | "java/io/InputStream" | "java/nio/channels/ReadableByteChannel") { Category::File } else { Category::Pure };
    }

    if class.starts_with("java/net/")
        || class.starts_with("javax/net/")
        || class.starts_with("sun/net/")
        || class.starts_with("java/rmi/")
        || class.starts_with("javax/naming/")
        || matches!(class, "java/nio/channels/SocketChannel" | "java/nio/channels/ServerSocketChannel" | "java/nio/channels/DatagramChannel" | "java/nio/channels/AsynchronousSocketChannel" | "java/nio/channels/AsynchronousServerSocketChannel" | "java/sql/DriverManager")
    {
        return if is_pure_value(class, method) { Category::Pure } else { Category::Net };
    }

    if class.starts_with("java/nio/file/")
        || matches!(class, "java/io/File" | "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile" | "java/io/FileReader" | "java/io/FileWriter" | "java/nio/channels/FileChannel" | "java/nio/channels/AsynchronousFileChannel" | "java/util/zip/ZipFile" | "java/util/zip/ZipInputStream" | "java/util/jar/JarFile" | "java/util/jar/JarInputStream" | "java/util/logging/FileHandler")
        || ((class == "java/lang/ClassLoader" || class == "java/lang/Class") && matches!(method, "getResource" | "getResourceAsStream" | "findResource" | "findResources" | "getResources" | "getSystemResource" | "getSystemResourceAsStream" | "getSystemResources"))
        || (class == "java/util/ResourceBundle" && method == "getBundle")
        || (class == "java/util/ServiceLoader" && matches!(method, "load" | "loadInstalled" | "loadFromClassPath" | "stream"))
        || (matches!(class, "javax/xml/parsers/DocumentBuilder" | "javax/xml/parsers/SAXParser") && method == "parse")
        || (class == "javax/xml/transform/Transformer" && method == "transform")
    {
        return if is_pure_value(class, method) { Category::Pure } else { Category::File };
    }

    if is_pure_value(class, method) || is_pure_family(class) {
        return Category::Pure;
    }

    // XML parser and transform configuration is pure; parse and
    // transform above carry the file reach.
    if class.starts_with("javax/xml/parsers/") || class.starts_with("javax/xml/transform/") || class == "javax/xml/XMLConstants" {
        return Category::Pure;
    }

    Category::Unclassified
}

fn is_file_open(class: &str, method: &str, sig: Option<&str>) -> bool {
    (matches!(class, "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/RandomAccessFile" | "java/io/FileReader" | "java/io/FileWriter" | "java/io/PrintStream" | "java/io/PrintWriter" | "java/util/Formatter" | "java/util/Scanner" | "java/util/zip/ZipFile" | "java/util/zip/ZipInputStream" | "java/util/jar/JarFile" | "java/util/jar/JarInputStream" | "java/util/logging/FileHandler") && method == "<init>" && classify(class, method, sig) == Category::File)
        || (class == "java/nio/file/Files" && matches!(method, "newInputStream" | "newOutputStream" | "newBufferedReader" | "newBufferedWriter" | "newByteChannel" | "newDirectoryStream"))
        || (matches!(class, "java/nio/channels/FileChannel" | "java/nio/channels/AsynchronousFileChannel") && method == "open")
        || (matches!(class, "javax/xml/parsers/DocumentBuilder" | "javax/xml/parsers/SAXParser") && method == "parse")
}

fn is_socket_open(class: &str, method: &str) -> bool {
    (matches!(class, "java/net/Socket" | "java/net/ServerSocket" | "java/net/DatagramSocket" | "java/net/MulticastSocket") && matches!(method, "<init>" | "connect" | "bind" | "accept" | "receive"))
        || (matches!(class, "javax/net/SocketFactory" | "javax/net/ServerSocketFactory" | "javax/net/ssl/SSLSocketFactory" | "javax/net/ssl/SSLServerSocketFactory") && matches!(method, "createSocket" | "createServerSocket"))
        || (class.contains("SocketChannel") && matches!(method, "open" | "connect" | "bind" | "accept"))
        || (class == "java/net/URL" && matches!(method, "openStream" | "openConnection" | "getContent"))
        || (class == "java/net/HttpURLConnection" && matches!(method, "connect" | "getInputStream" | "getOutputStream"))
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
            if matches!(kind, SandboxTrapKind::File | SandboxTrapKind::Net | SandboxTrapKind::Process | SandboxTrapKind::Env | SandboxTrapKind::Unsafe | SandboxTrapKind::Host | SandboxTrapKind::Unclassified) {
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

    fn field_id(&self, id: u32, field: &str) -> u32 {
        match self.heap.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get(field).copied().unwrap_or(0),
            _ => 0,
        }
    }

    // Path-shaped values in the call: File and Path objects (path
    // field), XML system identifiers, file: URL paths, and the
    // first string argument of a path-opening form. Other strings
    // (charset, mode, entry name, temp prefix) are not paths and
    // must not ride into the root check. A scoped allow must cover
    // every collected path, so a second path cannot hide behind
    // an allowed first one.
    fn call_paths(&self, class: &str, method: &str, args: &[u32]) -> Vec<String> {
        let mut paths = Vec::new();
        for &arg in args {
            if arg == 0 {
                continue;
            }
            if let Some(path) = self.field_string(arg, FIELD_PATH) {
                paths.push(path);
            }
            if let Some(system_id) = self.field_string(arg, "xmlSystemId") {
                paths.push(system_id);
            }
            let url = self.field_id(arg, FIELD_URL);
            if url != 0 && let Some(path) = self.field_string(url, FIELD_PATH) {
                paths.push(path);
            }
        }
        let string_is_path = method == "<init>"
            || (matches!(class, "javax/xml/parsers/DocumentBuilder" | "javax/xml/parsers/SAXParser" | "org/xml/sax/XMLReader") && method == "parse");
        if string_is_path && let Some(text) = args.iter().find_map(|&arg| self.guest_string(arg)) {
            paths.push(text);
        }
        paths
    }

    // Host-shaped values: address object fields, the URL behind a
    // connection, and the first string of a host-naming form.
    // Header names, property keys, and other strings are not hosts.
    fn call_hosts(&self, class: &str, method: &str, args: &[u32]) -> Vec<String> {
        let mut hosts = Vec::new();
        for &arg in args {
            if arg == 0 {
                continue;
            }
            for field in ["host", "hostName", "ip"] {
                if let Some(host) = self.field_string(arg, field) && !host.is_empty() {
                    hosts.push(host);
                }
            }
            let url = self.field_id(arg, FIELD_URL);
            if url != 0 && let Some(host) = self.field_string(url, "host") && !host.is_empty() {
                hosts.push(host);
            }
        }
        let string_is_host = method == "<init>" || matches!(method, "connect" | "bind" | "getByName" | "getAllByName" | "getConnection" | "createSocket" | "createServerSocket");
        if string_is_host && class != "java/sql/DriverManager" && let Some(text) = args.iter().find_map(|&arg| self.guest_string(arg)) {
            hosts.push(text);
        }
        hosts
    }

    fn path_allowed(&self, roots: &[PathBuf], raw: &str) -> bool {
        // XML system identifiers and file: URLs name the same
        // host path with a scheme prefix; strip it before the
        // root check so the scoped allow means the same thing.
        let raw = match raw.strip_prefix("file:") {
            Some(rest) => {
                let rest = rest.strip_prefix("//").unwrap_or(rest);
                if rest.starts_with('/') || !rest.contains('/') {
                    rest
                } else {
                    match rest.find('/') {
                        Some(index) => &rest[index..],
                        None => rest,
                    }
                }
            }
            None => raw,
        };
        if raw.contains("://") {
            return false;
        }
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
        let writer = class.starts_with("java/io/") && (class.ends_with("Writer") || class.ends_with("OutputStream") || class.ends_with("PrintStream"))
            && !matches!(class, "java/io/ByteArrayOutputStream" | "java/io/StringWriter" | "java/io/CharArrayWriter");
        if !writer || !(method.starts_with("print") || method.starts_with("write") || method == "append" || method == "format" || method == "printf") {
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

    // Dynamic shapes: reach depends on argument objects, not the
    // declaring identity alone. Standard input reads, file: URL
    // opens, and XML parse/transform over a system identifier are
    // host access even though their declaring classes also carry
    // pure forms. XML over a stream or reader stays pure; the
    // stream itself was gated when it opened.
    fn dynamic_category(&self, class: &str, method: &str, sig: Option<&str>, is_static: bool, args: &[u32]) -> Option<Category> {
        // Standard-input reach is a receiver shape: instance
        // methods only. A static call's first word is an
        // argument value, and a small primitive can numerically
        // collide with the stdin object's heap id.
        let mut cur = if is_static { 0 } else { args.first().copied().unwrap_or(0) };
        for _ in 0..64 {
            if cur == 0 {
                break;
            }
            if self.field_id(cur, "stdin") != 0 {
                return Some(Category::Host);
            }
            let nested = self.field_id(cur, FIELD_IN);
            if nested == 0 || nested == cur {
                break;
            }
            cur = nested;
        }

        if matches!(method, "openStream" | "openConnection" | "getContent" | "connect" | "getInputStream" | "getOutputStream") {
            for &arg in args {
                let url = if self.field_string(arg, "protocol").is_some() { arg } else { self.field_id(arg, FIELD_URL) };
                if url != 0 && self.field_string(url, "protocol").is_some_and(|p| p == "file") {
                    return Some(Category::File);
                }
            }
        }

        let xml_io = (matches!(class, "javax/xml/parsers/DocumentBuilder" | "javax/xml/parsers/SAXParser" | "org/xml/sax/XMLReader") && method == "parse")
            || (class == "javax/xml/transform/Transformer" && method == "transform");
        if xml_io {
            if matches!(first_param(sig), "java/io/InputStream" | "java/io/Reader") {
                return Some(Category::Pure);
            }
            for &arg in args.iter().skip(1) {
                let source = if self.field_id(arg, "xmlInputSource") != 0 { self.field_id(arg, "xmlInputSource") } else { arg };
                let has_stream = ["xmlStream", "xmlReader", "xmlByteStream", "xmlCharStream"].iter().any(|field| self.field_id(source, field) != 0)
                    || self.field_id(arg, "xmlStream") != 0
                    || self.field_id(arg, "xmlReader") != 0;
                if has_stream {
                    continue;
                }
                if self.field_string(source, "xmlSystemId").is_some() || self.field_string(arg, "xmlSystemId").is_some() {
                    return Some(Category::File);
                }
            }
            if matches!(first_param(sig), "java/io/File" | "java/lang/String" | "org/xml/sax/InputSource" | "javax/xml/transform/Source") {
                return Some(Category::File);
            }
            return Some(Category::Pure);
        }

        None
    }

    // The one native gate. Every native invocation route calls it
    // before the body runs: invoke_native_body, the
    // invoke_native_target fast path, the interpreter dispatch_hit
    // direct-body path, and ancestor retries (count = false there,
    // the first call already counted). No policy, no cost beyond
    // one Option check.
    pub(crate) fn sandbox_gate(&mut self, class: &str, method: &str, sig: Option<&str>, is_static: bool, args: &[u32], count: bool) {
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

        let category = self.dynamic_category(class, method, sig, is_static, args).unwrap_or_else(|| classify(class, method, sig));
        if category == Category::Pure {
            return;
        }

        let identity = format!("{}.{}", class, method);
        let state = self.sandbox.as_ref().unwrap();
        if state.policy.allow_native.iter().any(|entry| entry == &identity || entry.strip_suffix(".*").is_some_and(|prefix| prefix == class)) {
            return;
        }

        let allowed = match category {
            Category::Pure => true,
            Category::File => {
                let paths = self.call_paths(class, method, args);
                if paths.is_empty() {
                    // Already-open stream: the open was gated, reads
                    // and writes on it carry no new path. Opening
                    // forms, static file operations, and classpath
                    // resource reads carry no scoped path and trap.
                    !is_static
                        && method != "<init>"
                        && matches!(class, "java/io/FileInputStream" | "java/io/FileOutputStream" | "java/io/FileReader" | "java/io/FileWriter" | "java/io/RandomAccessFile" | "java/io/PrintStream" | "java/io/PrintWriter" | "java/nio/channels/FileChannel" | "java/nio/channels/AsynchronousFileChannel" | "java/util/zip/ZipFile" | "java/util/jar/JarFile" | "java/util/Scanner" | "java/util/Formatter" | "java/nio/file/DirectoryStream")
                } else {
                    paths.iter().all(|path| self.path_allowed(&state.policy.allow_roots, path))
                }
            }
            Category::Net => {
                let hosts = self.call_hosts(class, method, args);
                if hosts.is_empty() {
                    // Established socket traffic and accept on an
                    // already-gated server socket carry no host.
                    // Static, opening, and lookup forms trap.
                    !is_static
                        && !matches!(method, "<init>" | "connect" | "bind" | "open" | "getByName" | "getAllByName" | "getLocalHost" | "openStream" | "openConnection" | "getContent" | "getConnection" | "createSocket" | "createServerSocket")
                        && matches!(class, "java/net/Socket" | "java/net/ServerSocket" | "java/net/DatagramSocket" | "java/net/MulticastSocket" | "java/net/SocketInputStream" | "java/net/SocketOutputStream" | "java/net/URLConnection" | "java/net/HttpURLConnection" | "sun/net/www/protocol/http/HttpURLConnection" | "javax/net/ssl/SSLSocket" | "javax/net/ssl/SSLServerSocket" | "javax/net/ssl/SSLSession" | "java/nio/channels/SocketChannel" | "java/nio/channels/ServerSocketChannel" | "java/nio/channels/DatagramChannel" | "java/nio/channels/AsynchronousSocketChannel" | "java/nio/channels/AsynchronousServerSocketChannel")
                } else {
                    self.host_allowed(&state.policy.allow_hosts, args, &hosts)
                }
            }
            Category::Env => {
                // Reads of an allowed name only; writes and whole
                // environment or property dumps always trap.
                matches!(method, "getenv" | "getProperty")
                    && args.iter().find_map(|&arg| self.guest_string(arg)).is_some_and(|name| state.policy.allow_env.iter().any(|entry| entry == &name))
            }
            Category::Process | Category::Unsafe | Category::Host | Category::Unclassified => false,
            Category::Thread => true,
        };

        if !allowed {
            let detail = if category == Category::Unclassified {
                format!("{} denied by sandbox policy: unclassified native, allowlist it by exact identity to run it", identity.replace('/', "."))
            } else {
                format!("{} denied by sandbox policy", identity.replace('/', "."))
            };
            self.sandbox_trap(category.kind(), detail);
        }

        // Quotas count allowed host operations.
        let file_open = is_file_open(class, method, sig);
        let socket_open = is_socket_open(class, method);
        let (file_used, file_limit, socket_used, socket_limit, thread_used, thread_limit) = {
            let state = self.sandbox.as_mut().unwrap();
            if file_open {
                state.stats.file_opens += 1;
            }
            if socket_open {
                state.stats.socket_opens += 1;
            }
            if category == Category::Thread {
                state.stats.threads_started += 1;
            }
            (state.stats.file_opens, state.policy.max_file_opens, state.stats.socket_opens, state.policy.max_socket_opens, state.stats.threads_started, state.policy.max_threads)
        };
        if file_open {
            self.charge_quota(file_used, file_limit, "file open");
        }
        if socket_open {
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

    let mut ancestor = absolute;
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    // Canonicalize can be denied by an OS layer (Landlock in the
    // process-sandbox worker) exactly when the symlink target is outside
    // every root. Resolve the link target lexically then, so the
    // root check still sees where the path really goes instead
    // of treating the link itself as inside the root. Bounded:
    // a symlink loop denies.
    let mut resolved = None;
    for _ in 0..40 {
        match std::fs::canonicalize(&ancestor) {
            Ok(real) => {
                resolved = Some(real);
                break;
            }
            Err(_) => {
                let is_link = std::fs::symlink_metadata(&ancestor).is_ok_and(|meta| meta.file_type().is_symlink());
                if is_link && let Ok(target) = std::fs::read_link(&ancestor) {
                    let parent = ancestor.parent().map_or_else(|| PathBuf::from("/"), Path::to_path_buf);
                    let mut next = if target.is_absolute() { target } else { parent.join(target) };
                    for part in tail.iter().rev() {
                        next.push(part);
                    }
                    tail.clear();
                    ancestor = next;
                    continue;
                }
                tail.push(ancestor.file_name()?.to_os_string());
                ancestor = ancestor.parent()?.to_path_buf();
            }
        }
    }
    let resolved = resolved?;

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

#[cfg(test)]
mod tests {
    use super::*;

    // Audit pin: every registered native class must land in a
    // classified family. A new native class outside them fails
    // here until classify() names its host reach or its pure
    // family, instead of silently running under a sandbox.
    #[test]
    fn every_registered_native_class_is_classified() {
        let unclassified: Vec<&str> = crate::native::registry::native_class_names()
            .filter(|class| classify(class, "probeMethod", None) == Category::Unclassified)
            .collect();
        assert!(unclassified.is_empty(), "unclassified native classes: {unclassified:?}");
    }

    #[test]
    fn generic_reflection_is_pure_and_unsafe_is_denied() {
        for class in ["java/lang/Record", "java/lang/reflect/RecordComponent", "java/lang/reflect/TypeVariable", "java/lang/reflect/WildcardType", "java/lang/reflect/GenericArrayType"] {
            assert_eq!(classify(class, "probeMethod", None), Category::Pure, "{class}");
        }
        assert_eq!(classify("sun/misc/Unsafe", "allocateInstance", None), Category::Unsafe);
        assert_eq!(classify("sun/misc/Unsafe", "getUnsafe", None), Category::Unsafe);
        assert_eq!(classify("sun/misc/Unsafe", "getObject", None), Category::Unsafe);
        assert_eq!(classify("sun/misc/Unsafe", "compareAndSwapInt", None), Category::Unsafe);

        for class in ["java/util/concurrent/atomic/AtomicReferenceFieldUpdater", "java/util/concurrent/atomic/AtomicIntegerFieldUpdater", "java/util/concurrent/atomic/AtomicLongFieldUpdater"] {
            assert_eq!(classify(class, "newUpdater", None), Category::Pure, "{class}");
        }
    }

    #[test]
    fn tls_config_is_pure_and_socket_creation_is_net() {
        for class in ["javax/net/ssl/SSLContext", "javax/net/ssl/TrustManagerFactory", "javax/net/ssl/SSLParameters", "javax/net/ssl/X509TrustManager", "java/net/IDN", "java/net/ProxySelector", "android/os/Build", "android/os/Build$VERSION", "android/net/ssl/SSLSockets", "android/security/NetworkSecurityPolicy", "android/net/http/X509TrustManagerExtensions"] {
            assert_eq!(classify(class, "probeMethod", None), Category::Pure, "{class}");
        }
        assert_eq!(classify("javax/net/ssl/SSLSocketFactory", "getDefault", None), Category::Pure);
        assert_eq!(classify("javax/net/ssl/SSLSocketFactory", "createSocket", None), Category::Net);
        assert_eq!(classify("javax/net/SocketFactory", "createSocket", None), Category::Net);
        assert_eq!(classify("javax/net/ssl/SSLSocket", "startHandshake", None), Category::Net);
        assert_eq!(classify("javax/net/ssl/SSLSession", "getPeerHost", None), Category::Net);
    }

    #[test]
    fn path_constructors_classify_by_overload() {
        assert_eq!(classify("java/io/PrintStream", "<init>", Some("(Ljava/lang/String;)V")), Category::File);
        assert_eq!(classify("java/io/PrintWriter", "<init>", Some("(Ljava/io/File;)V")), Category::File);
        assert_eq!(classify("java/io/PrintStream", "<init>", Some("(Ljava/io/OutputStream;)V")), Category::Pure);
        assert_eq!(classify("java/util/Scanner", "<init>", Some("(Ljava/lang/String;)V")), Category::Pure);
        assert_eq!(classify("java/util/Scanner", "<init>", Some("(Ljava/io/File;)V")), Category::File);
        assert_eq!(classify("javax/imageio/ImageIO", "read", None), Category::Unclassified);
    }
}
