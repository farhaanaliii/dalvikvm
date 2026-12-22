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

// Panic payload raised when a guest execution exceeds the budget set
// with Vm::set_execution_budget. Embedders catch it with
// std::panic::catch_unwind around execute_method, downcast the
// payload to this type, then call Vm::reset_after_budget_abort on
// the same thread before reusing or dropping the Vm.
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
