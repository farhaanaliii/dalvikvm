use super::*;
thread_local! { pub static DIAG_COUNTERS: [std::cell::Cell<u64>; 20] = const { [const { std::cell::Cell::new(0) }; 20] }; }
pub const DIAG_OBJECTS_EQUAL: usize = 0;
pub const DIAG_OBJECT_HASH: usize = 1;
pub const DIAG_KEY_HASH: usize = 2;
pub const DIAG_KEY_EQUALS: usize = 3;
pub const DIAG_KEY_COMPARE: usize = 4;
pub const DIAG_GC_COLLECTIONS: usize = 11;
pub const DIAG_HASH_CACHE_HIT: usize = 12;
pub const DIAG_HASH_CACHE_MISS: usize = 13;
pub const DIAG_COLL_HASH_CALLS: usize = 14;
pub const DIAG_OBJECT_HASH_TOP: usize = 15;
pub const DIAG_HASH_MISS_LIST: usize = 16;
pub const DIAG_HASH_MISS_SET: usize = 17;
pub const DIAG_HASH_MISS_MAP: usize = 18;
pub const DIAG_HASH_MISS_ELEMS: usize = 19;
pub fn diag_inc(idx: usize, n: u64) {
    DIAG_COUNTERS.with(|c| c[idx].set(c[idx].get() + n));
}
#[derive(Debug, Clone)]
pub struct VmProfiler {
    pub instruction_count: u64,
    pub opcode_counts: [u64; 256],
    pub method_invocations: u64,
    pub inline_cache_hits: u64,
    pub inline_cache_misses: u64,
    pub native_invocations: u64,
    pub dex_invocations: u64,
    pub tiny_inline_hits: u64,
    pub tiny_reject: [u64; 20],
    pub tiny_invokes: u64,
    pub tiny_invoke_executions: u64,
    pub native_target_invocations: u64,
    pub native_fallthroughs: u64,
    pub native_setup_ns: u64,
    pub native_body_ns: u64,
    pub native_timed_calls: u64,
    pub callback_invocations: u64,
    pub callback_native_calls: u64,
    pub callback_dex_calls: u64,
    pub resolve_method_calls: u64,
    pub class_init_checks: u64,
    pub native_counts: HashMap<(String, String), u64>,
}
impl Default for VmProfiler {
    fn default() -> Self {
        Self {
            instruction_count: 0,
            opcode_counts: [0; 256],
            method_invocations: 0,
            inline_cache_hits: 0,
            inline_cache_misses: 0,
            native_invocations: 0,
            dex_invocations: 0,
            tiny_inline_hits: 0,
            tiny_reject: [0; 20],
            tiny_invokes: 0,
            tiny_invoke_executions: 0,
            native_target_invocations: 0,
            native_fallthroughs: 0,
            native_setup_ns: 0,
            native_body_ns: 0,
            native_timed_calls: 0,
            callback_invocations: 0,
            callback_native_calls: 0,
            callback_dex_calls: 0,
            resolve_method_calls: 0,
            class_init_checks: 0,
            native_counts: HashMap::new(),
        }
    }
}
