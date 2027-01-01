use super::*;
#[derive(Clone)]
pub struct SharedBytes(pub Arc<Vec<u8>>);
impl AsRef<[u8]> for SharedBytes {
    fn as_ref(&self) -> &[u8] {
        &self.0
    }
}
#[derive(Default)]
pub struct ExecState {
    pub(crate) call_stack: Vec<CallStackFrame>,
    pub(crate) return_val: u64,
    pub(crate) caught_exception: Option<ObjectId>,
}
thread_local! {
    static CURRENT_VM: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static CURRENT_VM_KEY: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
    static EXEC_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

// Stable per-Vm identity for owner-keyed dex caches. cache_tag packs a
// globally unique Vm number in its high half; add_dex only advances
// the low half, so the key never changes for a live Vm and is never
// reused by a later Vm at the same address.
#[inline(always)]
pub(crate) fn current_vm_key() -> u32 {
    CURRENT_VM_KEY.with(|c| c.get())
}

pub(crate) fn exec_enter(vm: &mut Vm) {
    crate::threading::set_reacquire_hook(exec_reacquire);
    CURRENT_VM.with(|c| c.set(vm as *mut Vm as usize));
    CURRENT_VM_KEY.with(|c| c.set((vm.cache_tag >> 32) as u32));
    let depth = EXEC_DEPTH.with(|c| { let d = c.get() + 1; c.set(d); d });
    if depth == 1 {
        vm.swap_exec_to_current();
    }
}

pub(crate) fn exec_exit() {
    EXEC_DEPTH.with(|c| c.set(c.get().saturating_sub(1)));
}

// Reset this thread's execution bookkeeping after an unwind that
// skipped exec_exit, such as an execution-budget abort caught by the
// embedder. Only valid on the thread that was executing, once no
// guest frame is live on it.
pub fn exec_reset() {
    EXEC_DEPTH.with(|c| c.set(0));
    CURRENT_VM.with(|c| c.set(0));
}

pub(crate) fn exec_depth() -> usize {
    EXEC_DEPTH.with(|c| c.get())
}

// Raised when a guest execution exceeds the budget set with
// Vm::set_execution_budget. Internally it unwinds guest frames as a
// panic payload so guest try/catch cannot catch it; the public
// execute_method boundary converts it to ExecuteError::Trap. Call
// Vm::reset_after_budget_abort on the same thread before reusing or
// dropping the Vm.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExecutionBudgetExceeded {
    pub limit: u64,
    pub steps: u64,
}

impl std::fmt::Display for ExecutionBudgetExceeded {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "execution budget exceeded: {} steps over a limit of {}", self.steps, self.limit)
    }
}

impl std::error::Error for ExecutionBudgetExceeded {}

// Raised when guest execution is aborted because the Vm is shutting
// down (Vm::shutdown or drop). Distinct from SandboxTrap and
// ExecutionBudgetExceeded: shutdown is the host ending the Vm
// lifecycle, not a policy or budget verdict on the guest. Guest
// try/catch cannot catch it. On a guest thread the thread runner
// ends the thread; on the calling thread the public execute_method
// boundary returns it as ExecuteError::Trap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VmShutdown;

impl std::fmt::Display for VmShutdown {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "vm shutdown: guest execution aborted")
    }
}

impl std::error::Error for VmShutdown {}

// The three typed host traps that can abort guest execution. They
// are distinct types on purpose. Internally they unwind as panic
// payloads so guest try/catch cannot catch them; the public
// boundary converts them to ExecuteError::Trap. Guest exceptions
// never travel this channel.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmTrap {
    Sandbox(crate::vm::SandboxTrap),
    Budget(ExecutionBudgetExceeded),
    Shutdown(VmShutdown),
}

impl VmTrap {
    pub fn from_payload(payload: Box<dyn std::any::Any + Send>) -> Result<Self, Box<dyn std::any::Any + Send>> {
        match payload.downcast::<crate::vm::SandboxTrap>() {
            Ok(trap) => Ok(Self::Sandbox(*trap)),
            Err(payload) => match payload.downcast::<ExecutionBudgetExceeded>() {
                Ok(exceeded) => Ok(Self::Budget(*exceeded)),
                Err(payload) => match payload.downcast::<VmShutdown>() {
                    Ok(shutdown) => Ok(Self::Shutdown(*shutdown)),
                    Err(payload) => Err(payload),
                },
            },
        }
    }
}

impl std::fmt::Display for VmTrap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Sandbox(trap) => write!(f, "{}", trap),
            Self::Budget(exceeded) => write!(f, "{}", exceeded),
            Self::Shutdown(shutdown) => write!(f, "{}", shutdown),
        }
    }
}

impl std::error::Error for VmTrap {}

// The error channel of the public execution boundary
// (interp::execute_method, interp::ensure_class_initialized).
// Guest is a Java-visible failure: a thrown guest exception or an
// unimplemented native, named in the VmError. Trap is a host trap:
// sandbox policy, execution budget, or Vm shutdown. The two never
// mix, and neither reaches the embedder as a panic.
#[derive(Debug, Clone)]
pub enum ExecuteError {
    Guest(VmError),
    Trap(VmTrap),
}

impl ExecuteError {
    pub fn guest(&self) -> Option<&VmError> {
        match self {
            Self::Guest(err) => Some(err),
            Self::Trap(_) => None,
        }
    }

    pub fn trap(&self) -> Option<&VmTrap> {
        match self {
            Self::Guest(_) => None,
            Self::Trap(trap) => Some(trap),
        }
    }
}

impl std::fmt::Display for ExecuteError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Guest(err) => write!(f, "{}", err),
            Self::Trap(trap) => write!(f, "{}", trap),
        }
    }
}

impl std::error::Error for ExecuteError {}

impl From<VmError> for ExecuteError {
    fn from(err: VmError) -> Self {
        Self::Guest(err)
    }
}

impl From<VmTrap> for ExecuteError {
    fn from(trap: VmTrap) -> Self {
        Self::Trap(trap)
    }
}

// Steps charged per budget checkpoint. The interpreter reaches a
// checkpoint every 1024 backward branches or invokes, so a budget
// aborts a tight guest loop within one checkpoint of the limit.
pub const BUDGET_CHECKPOINT_STEPS: u64 = 1024;

// What System.exit / Runtime.exit / Runtime.halt do. Process is the
// Java behavior and the CLI default. Throw is for embedders: the
// call raises SecurityException in guest code instead of killing
// the host process, and the requested code is recorded in
// Vm::requested_exit_code.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExitBehavior {
    #[default]
    Process,
    Throw,
}

pub(super) fn exec_reacquire() {
    let ptr = CURRENT_VM.with(|c| c.get());
    if ptr != 0 {
        // SAFETY: CURRENT_VM was set by exec_enter on this thread and reacquire only runs inside that execution, after a GIL release, while the Vm is alive on the caller's stack. The GIL is held again here.
        unsafe { (*(ptr as *mut Vm)).swap_exec_to_current() };
    }
}

pub(crate) fn next_field_epoch() -> u32 {
    static NEXT_EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let epoch = NEXT_EPOCH.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    if epoch > u32::MAX as u64 { 0 } else { epoch as u32 }
}

#[inline(always)]
pub(super) fn intern_hash(s: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64 ^ (s.len() as u64).wrapping_mul(0x100000001b3);
    for &byte in s.as_bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

// State for one java.util.concurrent.locks.ReentrantLock (or a Lock
// view object), keyed by the lock object's heap id in the Vm. Keeping
// it out of guest-visible fields means a forged field write or a
// repeated constructor call cannot reset ownership and break mutual
// exclusion. Waiters are (host thread key, guest Thread object id).
#[derive(Default)]
pub(crate) struct ReentrantLockState {
    pub(crate) owner_key: u64,
    pub(crate) owner_thread: ObjectId,
    pub(crate) hold_count: u32,
    pub(crate) fair: bool,
    pub(crate) waiters: VecDeque<(u64, ObjectId)>,
}

pub(crate) struct ConditionWaiter {
    pub(crate) key: u64,
    pub(crate) thread: ObjectId,
    pub(crate) blocker: Arc<crate::threading::Blocker>,
}

pub(crate) struct ConditionState {
    pub(crate) lock_id: ObjectId,
    pub(crate) waiters: VecDeque<ConditionWaiter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConditionOutcome {
    Signalled,
    Timeout,
    Interrupted,
}

// Bounded guest executor state, keyed by the executor object's heap
// id in the Vm like lock state. The queue holds guest Runnable ids
// (a FutureTask for submit and schedule, the task itself for
// execute) ordered by deadline then submission sequence, so a
// single worker drains it FIFO and a scheduled task waits for its
// deadline. Workers are real host threads serialized by the GIL:
// they wait on this condvar without the GIL and only take it to run
// one task, so tasks leave the caller thread but never execute in
// parallel with other guest code.
pub(crate) struct ExecutorTask {
    pub(crate) runnable: ObjectId,
    pub(crate) deadline: std::time::Instant,
    pub(crate) seq: u64,
}

pub(crate) struct ExecutorPoolInner {
    pub(crate) core: usize,
    pub(crate) max: usize,
    pub(crate) queue_capacity: usize,
    pub(crate) keep_alive: std::time::Duration,
    pub(crate) queue: VecDeque<ExecutorTask>,
    pub(crate) workers: usize,
    pub(crate) idle: usize,
    pub(crate) running: Vec<ObjectId>,
    pub(crate) worker_threads: Vec<ObjectId>,
    pub(crate) shutdown: bool,
    pub(crate) common: bool,
    pub(crate) daemon: bool,
    pub(crate) handler: ObjectId,
    pub(crate) factory: ObjectId,
    pub(crate) queue_id: ObjectId,
    pub(crate) next_seq: u64,
    pub(crate) next_worker: u64,
}

pub(crate) struct ExecutorPool {
    pub(crate) inner: std::sync::Mutex<ExecutorPoolInner>,
    pub(crate) ready: std::sync::Condvar,
}

impl ExecutorPool {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(core: usize, max: usize, queue_capacity: usize, keep_alive: std::time::Duration, daemon: bool, common: bool, handler: ObjectId, factory: ObjectId, queue_id: ObjectId) -> Arc<Self> {
        Arc::new(Self {
            inner: std::sync::Mutex::new(ExecutorPoolInner {
                core,
                max,
                queue_capacity,
                keep_alive,
                queue: VecDeque::new(),
                workers: 0,
                idle: 0,
                running: Vec::new(),
                worker_threads: Vec::new(),
                shutdown: false,
                common,
                daemon,
                handler,
                factory,
                queue_id,
                next_seq: 0,
                next_worker: 0,
            }),
            ready: std::sync::Condvar::new(),
        })
    }

    pub(crate) fn is_shutdown(&self) -> bool {
        self.inner.lock().unwrap().shutdown
    }

    pub(crate) fn is_terminated(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.shutdown && inner.workers == 0 && inner.queue.is_empty()
    }

    // A pool with live workers or pending work roots its executor,
    // queued and running tasks, handler, and worker Thread objects.
    // The handler is rooted for as long as the pool entry lives, even
    // while the pool is inactive: the guest may drop its own
    // reference and a later rejection must still reach the same
    // object, not a reused id. Queued and running tasks and worker
    // Thread objects root only while work is live. The executor
    // itself roots only while active (see the GC scan), so a
    // terminated idle pool still collects and the sweep drops the
    // state entry, handler root included, with it.
    pub(crate) fn root_ids(&self) -> Vec<ObjectId> {
        let inner = self.inner.lock().unwrap();
        let mut ids = Vec::with_capacity(inner.queue.len() + inner.running.len() + inner.worker_threads.len() + 1);
        ids.extend(inner.queue.iter().map(|task| task.runnable));
        ids.extend(inner.running.iter().copied());
        ids.extend(inner.worker_threads.iter().copied());
        if inner.handler != 0 {
            ids.push(inner.handler);
        }
        if inner.factory != 0 {
            ids.push(inner.factory);
        }
        if inner.queue_id != 0 {
            ids.push(inner.queue_id);
        }
        ids
    }

    pub(crate) fn is_active(&self) -> bool {
        let inner = self.inner.lock().unwrap();
        inner.workers > 0 || !inner.queue.is_empty() || !inner.running.is_empty()
    }
}
