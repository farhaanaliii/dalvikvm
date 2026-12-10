use std::cell::{Cell, RefCell};
use std::sync::{Condvar, Mutex, OnceLock};
use std::thread::{JoinHandle, ThreadId};
use std::time::Duration;

struct GilState {
    owner: Option<ThreadId>,
}

fn gil() -> &'static (Mutex<GilState>, Condvar) {
    static GIL: OnceLock<(Mutex<GilState>, Condvar)> = OnceLock::new();
    GIL.get_or_init(|| (Mutex::new(GilState { owner: None }), Condvar::new()))
}

thread_local! {
    static GIL_DEPTH: Cell<usize> = const { Cell::new(0) };
    static CURRENT_THREAD: Cell<u32> = const { Cell::new(0) };
    static THREAD_KEY: Cell<u64> = const { Cell::new(0) };
    static REGISTER_ARENA: RefCell<RegisterArena> = const { RefCell::new(RegisterArena::new()) };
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

    fn acquire(&mut self, size: usize, zero_count: usize) -> RegSlice {
        if size == 0 {
            return RegSlice::default();
        }
        if self.chunks.is_empty() {
            self.chunks.push(vec![0; size.max(65536)].into_boxed_slice());
            self.used.push(0);
            self.cur = 0;
        }
        if self.chunks[self.cur].len() - self.used[self.cur] < size {
            self.cur += 1;
            if self.cur == self.chunks.len() {
                self.chunks.push(vec![0; size.max(65536)].into_boxed_slice());
                self.used.push(0);
            }
            self.used[self.cur] = 0;
        }
        let start = self.used[self.cur];
        self.used[self.cur] += size;
        let ptr = unsafe { self.chunks[self.cur].as_mut_ptr().add(start) };
        unsafe { std::ptr::write_bytes(ptr, 0, zero_count.min(size)) };
        RegSlice { ptr, len: size }
    }

    fn release(&mut self, regs: RegSlice) {
        if regs.len == 0 {
            return;
        }
        for idx in (0..self.chunks.len()).rev() {
            let base = self.chunks[idx].as_ptr();
            let end = unsafe { base.add(self.chunks[idx].len()) };
            if regs.ptr >= base as *mut u32 && regs.ptr < end as *mut u32 {
                let start = regs.ptr as usize - base as usize;
                let start = start / std::mem::size_of::<u32>();
                if start + regs.len == self.used[idx] {
                    self.used[idx] = start;
                    self.cur = idx;
                }
                return;
            }
        }
    }
}

pub struct RegSlice {
    ptr: *mut u32,
    len: usize,
}

impl Default for RegSlice {
    fn default() -> Self {
        Self { ptr: std::ptr::NonNull::dangling().as_ptr(), len: 0 }
    }
}

impl RegSlice {
    pub fn as_ptr(&self) -> *const u32 {
        self.ptr
    }
}

impl std::ops::Deref for RegSlice {
    type Target = [u32];
    fn deref(&self) -> &[u32] {
        unsafe { std::slice::from_raw_parts(self.ptr, self.len) }
    }
}

impl std::ops::DerefMut for RegSlice {
    fn deref_mut(&mut self) -> &mut [u32] {
        unsafe { std::slice::from_raw_parts_mut(self.ptr, self.len) }
    }
}

pub fn acquire_registers(size: usize) -> RegSlice {
    REGISTER_ARENA.with(|arena| arena.borrow_mut().acquire(size, size))
}

pub fn acquire_registers_zero_locals(size: usize, zero_count: usize) -> RegSlice {
    REGISTER_ARENA.with(|arena| arena.borrow_mut().acquire(size, zero_count))
}

pub fn release_registers(regs: RegSlice) {
    REGISTER_ARENA.with(|arena| arena.borrow_mut().release(regs));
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

    let (lock, ready) = gil();
    let mut state = lock.lock().unwrap();
    while state.owner.is_some() {
        state = ready.wait(state).unwrap();
    }

    state.owner = Some(std::thread::current().id());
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

pub fn yield_releasing() {
    if !has_spawned_threads() {
        std::thread::yield_now();
        return;
    }

    sleep_releasing(Duration::from_millis(1));
}

pub fn current_thread() -> u32 {
    CURRENT_THREAD.with(|cell| cell.get())
}

pub fn set_current_thread(id: u32) {
    CURRENT_THREAD.with(|cell| cell.set(id));
}

struct SpawnedThread {
    daemon: bool,
    handle: Option<JoinHandle<()>>,
}

fn spawned() -> &'static Mutex<Vec<SpawnedThread>> {
    static SPAWNED: OnceLock<Mutex<Vec<SpawnedThread>>> = OnceLock::new();
    SPAWNED.get_or_init(|| Mutex::new(Vec::new()))
}

pub fn register(handle: JoinHandle<()>, daemon: bool) {
    spawned().lock().unwrap().push(SpawnedThread {
        daemon,
        handle: Some(handle),
    });
}

pub fn has_spawned_threads() -> bool {
    spawned()
        .lock()
        .unwrap()
        .iter()
        .any(|thread| thread.handle.as_ref().map_or(false, |handle| !handle.is_finished()))
}

pub fn join_non_daemon() {
    loop {
        let handle = {
            let mut threads = spawned().lock().unwrap();
            let mut taken = None;
            for thread in threads.iter_mut() {
                if !thread.daemon && thread.handle.is_some() {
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
