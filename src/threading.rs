use std::cell::{Cell, UnsafeCell};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::thread::{JoinHandle, ThreadId};
use std::time::{Duration, Instant};

struct GilState {
    owner: Option<ThreadId>,
    queue: VecDeque<ThreadId>,
}

fn gil() -> &'static (Mutex<GilState>, Condvar) {
    static GIL: OnceLock<(Mutex<GilState>, Condvar)> = OnceLock::new();
    GIL.get_or_init(|| (Mutex::new(GilState { owner: None, queue: VecDeque::new() }), Condvar::new()))
}

thread_local! {
    static GIL_DEPTH: Cell<usize> = const { Cell::new(0) };
    static CURRENT_THREAD: Cell<u32> = const { Cell::new(0) };
    static THREAD_KEY: Cell<u64> = const { Cell::new(0) };
    static REGISTER_ARENA: UnsafeCell<RegisterArena> = const { UnsafeCell::new(RegisterArena::new()) };
}

struct RegisterArena {
    chunks: Vec<Box<[u32]>>,
    used: Vec<usize>,
    cur: usize,
}

impl RegisterArena {
    const fn new() -> Self {
        Self { chunks: Vec::new(), used: Vec::new(), cur: 0 }
    }

    #[inline(always)]
    fn acquire(&mut self, size: usize, zero_count: usize) -> RegSlice {
        if size == 0 {
            return RegSlice::default();
        }

        if self.chunks.is_empty() {
            self.chunks.push(vec![0; size.max(65536)].into_boxed_slice());
            self.used.push(0);
            self.cur = 0;
        }

        while self.chunks[self.cur].len() - self.used[self.cur] < size {
            self.cur += 1;
            if self.cur == self.chunks.len() {
                self.chunks.push(vec![0; size.max(65536)].into_boxed_slice());
                self.used.push(0);
            }
        }

        // SAFETY: cur indexes chunks and used together; both grow together and cur only advances to a pushed chunk, so cur is in bounds. The chunk region [start, start+size) was just reserved by the fit check above.
        let start = unsafe { *self.used.get_unchecked(self.cur) };

        // SAFETY: cur indexes chunks and used together; both grow together and cur only advances to a pushed chunk, so cur is in bounds. The chunk region [start, start+size) was just reserved by the fit check above.
        unsafe { *self.used.get_unchecked_mut(self.cur) += size };

        // SAFETY: cur indexes chunks and used together; both grow together and cur only advances to a pushed chunk, so cur is in bounds. The chunk region [start, start+size) was just reserved by the fit check above.
        let ptr = unsafe { self.chunks.get_unchecked_mut(self.cur).as_mut_ptr().add(start) };

        // SAFETY: ptr is the reserved arena region above and zero_count is clamped to size.
        unsafe { std::ptr::write_bytes(ptr, 0, zero_count.min(size)) };

        RegSlice { ptr, len: size, chunk: self.cur as u32, start: start as u32 }
    }

    #[inline(always)]
    fn release(&mut self, regs: RegSlice) {
        if regs.len == 0 {
            return;
        }

        let idx = regs.chunk as usize;
        let start = regs.start as usize;

        if idx < self.used.len() && start + regs.len == self.used[idx] {
            self.used[idx] = start;
            self.cur = idx;
        }
    }
}

pub struct RegSlice {
    ptr: *mut u32,
    len: usize,
    chunk: u32,
    start: u32,
}

impl Default for RegSlice {
    fn default() -> Self {
        Self { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0, chunk: 0, start: 0 }
    }
}

impl RegSlice {
    pub fn as_ptr(&self) -> *const u32 {
        self.ptr
    }

    // Caller owns the storage and keeps it alive while the slice is in
    // use. Chunk is out of arena range, so release is a no-op for it.
    //
    // SAFETY: ptr must be valid for len u32 reads and writes, properly
    // aligned, and exclusively owned by the returned slice while it lives.
    pub(crate) unsafe fn from_raw(ptr: *mut u32, len: usize) -> Self {
        Self { ptr, len, chunk: u32::MAX, start: 0 }
    }

    // Register operands are clamped to registers_size at predecode and
    // frames allocate max(registers_size, max_reg + 2), so every operand
    // and its wide pair stay inside the allocation.
    #[inline(always)]
    pub(crate) fn get_reg(&self, reg: usize) -> u32 {
        // SAFETY: Caller contract (pub(crate)): reg and reg+1 are inside the allocation. Predecode clamps operands to registers_size and frames allocate max(registers_size, max_reg + 2).
        unsafe { *self.ptr.add(reg) }
    }

    #[inline(always)]
    pub(crate) fn set_reg(&mut self, reg: usize, val: u32) {
        // SAFETY: Caller contract (pub(crate)): reg and reg+1 are inside the allocation. Predecode clamps operands to registers_size and frames allocate max(registers_size, max_reg + 2).
        unsafe { *self.ptr.add(reg) = val; }
    }

    #[inline(always)]
    pub(crate) fn get_wide(&self, reg: usize) -> u64 {
        // SAFETY: Caller contract (pub(crate)): reg and reg+1 are inside the allocation. Predecode clamps operands to registers_size and frames allocate max(registers_size, max_reg + 2).
        unsafe { *self.ptr.add(reg) as u64 | ((*self.ptr.add(reg + 1) as u64) << 32) }
    }

    #[inline(always)]
    pub(crate) fn set_wide(&mut self, reg: usize, val: u64) {
        // SAFETY: Caller contract (pub(crate)): reg and reg+1 are inside the allocation. Predecode clamps operands to registers_size and frames allocate max(registers_size, max_reg + 2).
        unsafe {
            *self.ptr.add(reg) = val as u32;
            *self.ptr.add(reg + 1) = (val >> 32) as u32;
        }
    }
}

impl std::ops::Deref for RegSlice {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        // SAFETY: ptr/len come from the arena reservation or from_raw's caller contract; the storage outlives this slice and no other reference aliases it while borrowed.
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl std::ops::DerefMut for RegSlice {
    fn deref_mut(&mut self) -> &mut [u32] {
        // SAFETY: ptr/len come from the arena reservation or from_raw's caller contract; the storage outlives this slice and no other reference aliases it while borrowed.
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

#[inline(always)]
pub(crate) fn acquire_registers_zero_locals(size: usize, zero_count: usize) -> RegSlice {
    // SAFETY: REGISTER_ARENA is thread-local and acquire/release run no user code, so no re-entrant borrow of the UnsafeCell can occur.
    REGISTER_ARENA.with(|arena| unsafe { (*arena.get()).acquire(size, zero_count) })
}

#[inline(always)]
pub(crate) fn release_registers(regs: RegSlice) {
    // SAFETY: REGISTER_ARENA is thread-local and acquire/release run no user code, so no re-entrant borrow of the UnsafeCell can occur.
    REGISTER_ARENA.with(|arena| unsafe { (*arena.get()).release(regs) });
}

pub fn thread_key() -> u64 {
    THREAD_KEY.with(|cell| {
        if cell.get() == 0 {
            static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
            cell.set(NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed));
        }
        cell.get()
    })
}

pub fn acquire() {
    let depth = GIL_DEPTH.with(|depth| {
        let current = depth.get();
        if current > 0 {
            depth.set(current + 1);
        }
        current
    });

    if depth > 0 {
        return;
    }

    let me = std::thread::current().id();
    let (lock, ready) = gil();
    let mut state = lock.lock().unwrap();

    if state.owner.is_none() && state.queue.is_empty() {
        state.owner = Some(me);
        GIL_DEPTH.with(|depth| depth.set(1));
        return;
    }

    // FIFO queue: a thread that released the GIL to sleep, wait, or
    // contend a monitor goes to the back of the line instead of
    // barging ahead of threads that were already waiting for it.
    state.queue.push_back(me);
    while state.owner.is_some() || state.queue.front() != Some(&me) {
        state = ready.wait(state).unwrap();
    }

    state.queue.pop_front();
    state.owner = Some(me);
    GIL_DEPTH.with(|depth| depth.set(1));
}

pub fn release() {
    let depth = GIL_DEPTH.with(|cell| {
        let current = cell.get();
        if current > 0 {
            cell.set(current - 1);
        }
        current
    });

    if depth == 0 {
        return;
    }

    if depth > 1 {
        return;
    }

    let (lock, ready) = gil();
    let mut state = lock.lock().unwrap();
    state.owner = None;
    ready.notify_all();
}

pub fn release_all() -> usize {
    let depth = GIL_DEPTH.with(|cell| cell.get());
    if depth == 0 {
        return 0;
    }

    GIL_DEPTH.with(|cell| cell.set(0));
    let (lock, ready) = gil();
    let mut state = lock.lock().unwrap();
    state.owner = None;
    ready.notify_all();

    depth
}

static REACQUIRE_HOOK: OnceLock<fn()> = OnceLock::new();

pub fn set_reacquire_hook(hook: fn()) {
    let _ = REACQUIRE_HOOK.set(hook);
}

pub fn reacquire(depth: usize) {
    if depth == 0 {
        return;
    }

    acquire();
    GIL_DEPTH.with(|cell| cell.set(depth));

    if let Some(hook) = REACQUIRE_HOOK.get() {
        hook();
    }
}

pub fn sleep_releasing(duration: Duration) {
    let depth = release_all();
    std::thread::sleep(duration);
    reacquire(depth);
}

static LIVE_GUEST_THREADS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

// Counts a host thread as a live guest thread for preemption
// accounting while the guard lives. Pool workers run their own loop
// instead of run_guest_thread, so without this the checkpoint above
// sees zero live threads and a busy caller spin-waiting on a future
// starves the worker forever.
pub struct LiveGuestThread;

impl Default for LiveGuestThread {
    fn default() -> Self {
        Self::new()
    }
}

impl LiveGuestThread {
    pub fn new() -> Self {
        LIVE_GUEST_THREADS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        Self
    }
}

impl Drop for LiveGuestThread {
    fn drop(&mut self) {
        LIVE_GUEST_THREADS.fetch_sub(1, std::sync::atomic::Ordering::Relaxed);
    }
}

thread_local! {
    static LAST_PREEMPT_CHECK: Cell<Option<Instant>> = const { Cell::new(None) };
    static SLICE_START: Cell<Option<Instant>> = const { Cell::new(None) };
}

// Cooperative preemption for the interpreter: called from the
// backedge checkpoint (every 1024 backward branches) via
// Vm::maybe_collect. A busy guest thread that never blocks, sleeps,
// or yields would otherwise hold the GIL forever and starve every
// other guest thread. When another thread is queued for the GIL and
// this thread has held it for a full slice, release and reacquire:
// the FIFO queue puts this thread behind the waiters, so slices
// round-robin. Single-threaded programs pay one atomic load per
// checkpoint and never yield.
pub fn preempt_checkpoint() {
    if LIVE_GUEST_THREADS.load(std::sync::atomic::Ordering::Relaxed) == 0 {
        return;
    }

    let now = Instant::now();
    let slice_expired = SLICE_START.with(|cell| cell.get().is_none_or(|start| now.duration_since(start) >= Duration::from_millis(2)));
    if !slice_expired {
        return;
    }

    let checked_recently = LAST_PREEMPT_CHECK.with(|cell| {
        let recent = cell.get().is_some_and(|last| now.duration_since(last) < Duration::from_micros(250));
        if !recent {
            cell.set(Some(now));
        }
        recent
    });
    if checked_recently {
        return;
    }

    let has_waiters = {
        let (lock, _) = gil();
        !lock.lock().unwrap().queue.is_empty()
    };
    if !has_waiters {
        return;
    }

    let depth = release_all();
    reacquire(depth);
    SLICE_START.with(|cell| cell.set(Some(Instant::now())));
}

pub fn yield_releasing() {
    if !has_spawned_threads() {
        std::thread::yield_now();
        return;
    }

    sleep_releasing(Duration::from_millis(1));
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BlockOutcome {
    Notified,
    Interrupted,
    Timeout,
}

#[derive(Default)]
struct BlockerState {
    notified: bool,
    interrupted: bool,
}

// One guest thread blocked in wait, sleep, or join. The blocker is
// registered (in the Vm) while the GIL is still held, then the GIL is
// released and the thread parks on the condvar. A notify or interrupt
// from another guest thread needs the GIL first, so it either happens
// before registration (and is seen through the interrupted flag or
// the monitor state) or finds the registered blocker and wakes it.
// There is no window for a lost wakeup.
pub struct Blocker {
    state: Mutex<BlockerState>,
    ready: Condvar,
}

impl Blocker {
    pub fn new() -> Arc<Self> {
        Arc::new(Self { state: Mutex::new(BlockerState::default()), ready: Condvar::new() })
    }

    pub fn wake_notified(&self) {
        self.state.lock().unwrap().notified = true;
        self.ready.notify_all();
    }

    pub fn wake_interrupted(&self) {
        self.state.lock().unwrap().interrupted = true;
        self.ready.notify_all();
    }

    pub fn block(&self, timeout: Option<Duration>) -> BlockOutcome {
        let deadline = timeout.map(|duration| Instant::now() + duration);
        let mut state = self.state.lock().unwrap();
        loop {
            if state.interrupted {
                return BlockOutcome::Interrupted;
            }

            if state.notified {
                return BlockOutcome::Notified;
            }

            match deadline {
                None => {
                    state = self.ready.wait(state).unwrap();
                }
                Some(deadline) => {
                    let remaining = deadline.saturating_duration_since(Instant::now());
                    if remaining.is_zero() {
                        return BlockOutcome::Timeout;
                    }

                    state = self.ready.wait_timeout(state, remaining).unwrap().0;
                }
            }
        }
    }

    pub fn block_releasing_gil(&self, timeout: Option<Duration>) -> BlockOutcome {
        let depth = release_all();
        let outcome = self.block(timeout);
        reacquire(depth);

        outcome
    }
}

pub fn current_thread() -> u32 {
    CURRENT_THREAD.with(|cell| cell.get())
}

pub fn set_current_thread(id: u32) {
    CURRENT_THREAD.with(|cell| cell.set(id));
}

struct SpawnedThread {
    daemon: bool,
    vm_key: usize,
    handle: Option<JoinHandle<()>>,
}

fn spawned() -> &'static Mutex<Vec<SpawnedThread>> {
    static SPAWNED: OnceLock<Mutex<Vec<SpawnedThread>>> = OnceLock::new();
    SPAWNED.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register(handle: JoinHandle<()>, daemon: bool) {
    register_for(handle, daemon, 0);
}

pub fn register_for(handle: JoinHandle<()>, daemon: bool, vm_key: usize) {
    let mut threads = spawned().lock().unwrap();
    threads.retain(|thread| thread.handle.as_ref().is_some_and(|handle| !handle.is_finished()));
    threads.push(SpawnedThread { daemon, vm_key, handle: Some(handle) });
}

pub fn has_spawned_threads() -> bool {
    spawned().lock().unwrap().iter().any(|thread| thread.handle.as_ref().is_some_and(|handle| !handle.is_finished()))
}

pub fn has_live_threads() -> bool {
    has_spawned_threads()
}

fn join_matching(mut matches: impl FnMut(&SpawnedThread) -> bool) {
    loop {
        let handle = {
            let mut threads = spawned().lock().unwrap();
            let mut taken = None;
            let current = std::thread::current().id();
            for thread in threads.iter_mut() {
                let is_self = thread.handle.as_ref().is_some_and(|handle| handle.thread().id() == current);
                if matches(thread) && thread.handle.is_some() && !is_self {
                    taken = thread.handle.take();
                    break;
                }
            }

            taken
        };

        match handle {
            Some(handle) => {
                let _ = handle.join();
            }
            None => return,
        }
    }
}

pub fn join_non_daemon() {
    join_matching(|thread| !thread.daemon);
}

// Join every guest thread, daemon included. Vm::shutdown and Vm drop
// join the threads registered for that Vm; this global form remains
// for the CLI and embedders managing several Vms at once. The CLI
// exits the process once only daemon threads remain, which preserves
// Java daemon semantics without dropping the Vm under them.
pub fn join_all_threads() {
    join_matching(|_| true);
}

pub fn join_threads_for_vm(vm_key: usize) {
    join_matching(|thread| thread.vm_key == vm_key);
}

// Run a guest thread body under the GIL with a panic guard. A panic in
// guest execution must not wedge the GIL for every other thread: the
// unwind is caught here and the lock is fully released. The thread
// then dies, so its thread-local execution state dies with it; the Vm
// itself may be left inconsistent and must not be reused after a guest
// panic.
pub fn run_guest_thread(body: impl FnOnce()) {
    let _live = LiveGuestThread::new();
    acquire();
    SLICE_START.with(|cell| cell.set(Some(Instant::now())));
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    release_all();
    set_current_thread(0);

    if let Err(payload) = result
        && payload.downcast_ref::<crate::vm::VmShutdown>().is_none() {
        eprintln!("Exception in guest thread: host panic caught, thread terminated");
    }
}
