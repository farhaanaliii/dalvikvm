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
    static REGISTER_POOL: RefCell<Vec<Vec<u32>>> = const { RefCell::new(Vec::new()) };
}

pub fn acquire_registers(size: usize) -> Vec<u32> {
    REGISTER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        let mut best: Option<usize> = None;
        for (i, regs) in pool.iter().enumerate() {
            if regs.capacity() >= size {
                best = Some(i);
                break;
            }
        }
        if let Some(i) = best {
            let mut regs = pool.swap_remove(i);
            regs.clear();
            regs.resize(size, 0);
            regs
        } else if let Some(mut regs) = pool.pop() {
            regs.clear();
            regs.resize(size, 0);
            regs
        } else {
            vec![0; size]
        }
    })
}

pub fn release_registers(regs: Vec<u32>) {
    REGISTER_POOL.with(|pool| {
        let mut pool = pool.borrow_mut();
        if pool.len() < 128 {
            pool.push(regs);
        }
    });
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

pub fn reacquire(depth: usize) {
    if depth == 0 {
        return;
    }

    acquire();
    GIL_DEPTH.with(|cell| cell.set(depth));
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
