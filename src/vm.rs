use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use crate::hash::{InternalMap, InternalSet};
use crate::dex::{CodeItem, DexFile, ProtoId};
use crate::opcode::{decode_insn, describe_insn};
use crate::native::common::clean_class_name;

pub type ObjectId = u32;

pub(crate) const FIELD_POSITION: &str = "_position";
pub(crate) const FIELD_WORDS_LEN: &str = "_words_len";
pub(crate) const FIELD_UNMODIFIABLE: &str = "_unmodifiable";
pub(crate) const FIELD_LIMIT: &str = "_limit";
pub(crate) const FIELD_CAPACITY: &str = "_capacity";
pub(crate) const FIELD_PERMITS: &str = "_permits";
pub(crate) const FIELD_OFFSET: &str = "_offset";
pub(crate) const FIELD_ARRAY: &str = "_array";
pub(crate) const FIELD_ANN_CLASS: &str = "_ann_class";
pub(crate) const FIELD_IS_ANNOTATION: &str = "_is_annotation";
pub(crate) const FIELD_VIEW_OF: &str = "_view_of";
pub(crate) const FIELD_LE: &str = "_le";
pub(crate) const FIELD_DIRECT: &str = "_direct";
pub(crate) const FIELD_READONLY: &str = "_readonly";
pub(crate) const FIELD_SHORT_BACKED: &str = "_short_backed";
pub(crate) const FIELD_SHUTDOWN: &str = "_shutdown";
pub(crate) const FIELD_READ_LOCK: &str = "_read_lock";
pub(crate) const FIELD_WRITE_LOCK: &str = "_write_lock";
pub(crate) const FIELD_CHARACTERISTICS: &str = "_characteristics";
pub(crate) const FIELD_EMPTY: &str = "_empty";
pub(crate) const FIELD_SET_FROM_MAP: &str = "_set_from_map";
pub(crate) const FIELD_ENTRYSET_VIEW: &str = "_entryset_view";
pub(crate) const FIELD_KEYSET_VIEW: &str = "_keyset_view";
pub(crate) const FIELD_VALUES_VIEW: &str = "_values_view";
pub(crate) const FIELD_DESCENDING_SET: &str = "_descending_set";
pub(crate) const FIELD_IDENTITY_SET: &str = "_identity_set";
pub(crate) const FIELD_SORTED_SET: &str = "_sorted_set";
pub(crate) const FIELD_DELEGATE_ITER: &str = "_delegate_iter";
pub(crate) const FIELD_DESCENDING: &str = "_descending";
pub(crate) const FIELD_SIZE: &str = "_size";
pub(crate) const FIELD_LOCK: &str = "_lock";
pub(crate) const FIELD_VALUE: &str = "value";
pub(crate) const FIELD_NAME: &str = "name";
pub(crate) const FIELD_POS: &str = "pos";
pub(crate) const FIELD_BUF: &str = "buf";
pub(crate) const FIELD_CLOSED: &str = "closed";
pub(crate) const FIELD_COUNT: &str = "count";
pub(crate) const FIELD_PATH: &str = "path";
pub(crate) const FIELD_VALUE_HIGH: &str = "value_high";
pub(crate) const FIELD_CURSOR: &str = "cursor";
pub(crate) const FIELD_TIME_LOW: &str = "time_low";
pub(crate) const FIELD_TIME_HIGH: &str = "time_high";
pub(crate) const FIELD_OUT: &str = "out";
pub(crate) const FIELD_IN: &str = "in";
pub(crate) const FIELD_COMPARATOR: &str = "comparator";
pub(crate) const FIELD_ORDINAL: &str = "ordinal";
pub(crate) const FIELD_PATTERN: &str = "pattern";
pub(crate) const FIELD_TARGET: &str = "target";
pub(crate) const FIELD_KEY: &str = "key";
pub(crate) const FIELD_DETAIL_MESSAGE: &str = "detailMessage";
pub(crate) const FIELD_DECLARING_CLASS: &str = "declaringClass";
pub(crate) const FIELD_ENCODED: &str = "encoded";
pub(crate) const FIELD_FIRST: &str = "first";
pub(crate) const FIELD_POS_HI: &str = "pos_hi";
pub(crate) const FIELD_TZ_ID: &str = "tz_id";
pub(crate) const FIELD_SOCKET_HANDLE: &str = "socket_handle";
pub(crate) const FIELD_DONE: &str = "done";
pub(crate) const FIELD_METHOD: &str = "method";
pub(crate) const FIELD_MODIFIERS: &str = "modifiers";
pub(crate) const FIELD_CHARSET: &str = "charset";
pub(crate) const FIELD_PARAMETER_TYPES: &str = "parameterTypes";
pub(crate) const FIELD_RAW_OFFSET: &str = "raw_offset";
pub(crate) const FIELD_AFTER: &str = "after";
pub(crate) const FIELD_IS_ERR: &str = "is_err";
pub(crate) const FIELD_ALIVE: &str = "alive";
pub(crate) const FIELD_URL: &str = "url";

pub(crate) const METHOD_TO_STRING: &str = "toString";
pub(crate) const METHOD_EQUALS: &str = "equals";
pub(crate) const METHOD_HASH_CODE: &str = "hashCode";
pub(crate) const METHOD_SIZE: &str = "size";
pub(crate) const METHOD_IS_EMPTY: &str = "isEmpty";
pub(crate) const METHOD_ITERATOR: &str = "iterator";
pub(crate) const METHOD_COMPARE_TO: &str = "compareTo";
pub(crate) const METHOD_VALUE_OF: &str = "valueOf";
pub(crate) const METHOD_HAS_NEXT: &str = "hasNext";
pub(crate) const METHOD_NEXT: &str = "next";
pub(crate) const METHOD_GET: &str = "get";
pub(crate) const METHOD_REMOVE: &str = "remove";
pub(crate) const METHOD_ADD: &str = "add";
pub(crate) const METHOD_FOR_EACH: &str = "forEach";
pub(crate) const METHOD_CLEAR: &str = "clear";
pub(crate) const METHOD_ACCEPT: &str = "accept";
pub(crate) const METHOD_PUT: &str = "put";
pub(crate) const METHOD_CLOSE: &str = "close";

/// Structured interpreter error. The message is the Java-visible error
/// identity; the fault report is attached once by the innermost
/// interpreter frame and carried separately, never embedded in (or
/// detected by searching) the message string. Display renders the
/// message followed by the report, exactly once.
#[derive(Debug, Clone)]
pub struct VmError {
    message: String,
    fault_report: Option<String>,
}

impl VmError {
    pub fn new(message: String) -> Self {
        Self { message, fault_report: None }
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn into_message(self) -> String {
        self.message
    }

    pub fn fault_attached(&self) -> bool {
        self.fault_report.is_some()
    }

    pub fn fault_report(&self) -> Option<&str> {
        self.fault_report.as_deref()
    }

    pub fn attach_fault(&mut self, report: String) {
        if self.fault_report.is_none() {
            self.fault_report = Some(report);
        }
    }
}

impl std::fmt::Display for VmError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)?;
        if let Some(report) = &self.fault_report {
            write!(f, "\n{}", report)?;
        }
        Ok(())
    }
}

impl std::error::Error for VmError {}

impl From<String> for VmError {
    fn from(message: String) -> Self {
        Self::new(message)
    }
}

impl From<&str> for VmError {
    fn from(message: &str) -> Self {
        Self::new(message.to_string())
    }
}

impl std::ops::Deref for VmError {
    type Target = str;

    fn deref(&self) -> &str {
        &self.message
    }
}

impl PartialEq<str> for VmError {
    fn eq(&self, other: &str) -> bool {
        self.message == other
    }
}

impl PartialEq<&str> for VmError {
    fn eq(&self, other: &&str) -> bool {
        self.message == *other
    }
}

#[derive(Debug, Clone)]
pub enum ArrayData {
    Boolean(Vec<u8>),
    Byte(Vec<i8>),
    Char(Vec<u16>),
    Short(Vec<i16>),
    Int(Vec<i32>),
    Long(Vec<i64>),
    Float(Vec<f32>),
    Double(Vec<f64>),
    Object(Vec<ObjectId>),
}

impl ArrayData {
    pub fn len(&self) -> usize {
        match self {
            ArrayData::Boolean(v) => v.len(),
            ArrayData::Byte(v) => v.len(),
            ArrayData::Char(v) => v.len(),
            ArrayData::Short(v) => v.len(),
            ArrayData::Int(v) => v.len(),
            ArrayData::Long(v) => v.len(),
            ArrayData::Float(v) => v.len(),
            ArrayData::Double(v) => v.len(),
            ArrayData::Object(v) => v.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

}

#[derive(Debug, Clone)]
pub enum NativeResource {
    Hasher(String, Vec<u8>),
    Buffer(Vec<u8>),
    Stream(Vec<u32>),
    IntStream(Vec<u32>),
    LongStream(Vec<u64>),
    DoubleStream(Vec<u64>),
    Crc32(crc32fast::Hasher),
    Deflater(std::sync::Arc<std::sync::Mutex<flate2::Compress>>),
    Inflater(std::sync::Arc<std::sync::Mutex<flate2::Decompress>>),
    // Zip stream entries: name, data, method, time millis, comment.
    ZipArchive(Vec<(String, Vec<u8>, i32, i64, Option<String>)>),
}

#[derive(Debug, Clone, Default)]
pub struct FieldLayout {
    pub(crate) name_slots: InternalMap<Box<str>, u32>,
    pub(crate) sorted_slots: Vec<(Box<str>, u32, i32)>,
    pub(crate) has_coll_names: bool,
    pub(crate) class_id: u32,
    pub(crate) num_slots: usize,
    pub(crate) value_slot: Option<u32>,
    pub(crate) value_high_slot: Option<u32>,
    pub(crate) name_slot: Option<u32>,
    // One bit per declared slot: set when the field type is a
    // reference. GC marks only these slots; a primitive field value
    // is not an object id, and marking it as one roots whatever
    // object happens to carry that id. With millions of live ids
    // that false graph retained most of the heap and OOMed programs
    // whose real Java heap fits in a fraction of the limit.
    pub(crate) ref_mask: Vec<u64>,
}

// The one definition of Java String.hashCode: the 31-fold over UTF-16
// code units, so supplementary characters contribute both surrogates.
// The ASCII chunked path is the same fold with the powers of 31
// precomputed; every other hash site in the tree calls this.
#[inline]
pub(crate) fn java_string_hash(s: &str) -> i32 {
    if s.is_ascii() {
        let bytes = s.as_bytes();
        let mut acc = 0i32;
        let mut chunks = bytes.chunks_exact(4);

        for chunk in &mut chunks {
            acc = acc.wrapping_mul(923521).wrapping_add((chunk[0] as i32).wrapping_mul(29791)).wrapping_add((chunk[1] as i32).wrapping_mul(961)).wrapping_add((chunk[2] as i32).wrapping_mul(31)).wrapping_add(chunk[3] as i32);
        }

        chunks.remainder().iter().fold(acc, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as i32))
    } else {
        s.encode_utf16().fold(0i32, |acc, unit| acc.wrapping_mul(31).wrapping_add(unit as i32))
    }
}

impl FieldLayout {
    pub(crate) fn new(name_slots: InternalMap<Box<str>, u32>, class_id: u32, num_slots: usize, ref_mask: Vec<u64>) -> Self {
        let mut sorted_slots: Vec<(Box<str>, u32, i32)> = name_slots.iter().map(|(name, slot)| (name.clone(), *slot, java_string_hash(name))).collect();
        sorted_slots.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let has_coll_names = name_slots.keys().any(|name| coll_index(name).is_some());
        let value_slot = name_slots.get(FIELD_VALUE).copied();
        let value_high_slot = name_slots.get(FIELD_VALUE_HIGH).copied();
        let name_slot = name_slots.get(FIELD_NAME).copied();

        Self { name_slots, sorted_slots, has_coll_names, class_id, num_slots, value_slot, value_high_slot, name_slot, ref_mask }
    }
}

fn class_name_table() -> &'static std::sync::RwLock<InternalMap<&'static str, u32>> {
    static TABLE: std::sync::OnceLock<std::sync::RwLock<InternalMap<&'static str, u32>>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::sync::RwLock::new(InternalMap::default()))
}

thread_local! {
    static CLASS_INTERN_CACHE: std::cell::RefCell<Box<[Option<(&'static str, u32)>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
    static STRING_INTERN_CACHE: std::cell::RefCell<Box<[Option<&'static str>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
}

#[inline(always)]
fn intern_cache_idx(name: &str) -> usize {
    let bytes = name.as_bytes();
    let len = bytes.len();
    if len == 0 {
        return 0;
    }

    let sample = (bytes[0] as u32)
        | ((bytes[len / 4] as u32) << 8)
        | ((bytes[len / 2] as u32) << 16)
        | ((bytes[(3 * len) / 4] as u32) << 24);

    ((sample.wrapping_mul(0x9e3779b1) >> 24) as usize ^ len) & 255
}

pub fn intern_class_id(name: &str) -> u32 {
    let idx = intern_cache_idx(name);
    if let Some(id) = CLASS_INTERN_CACHE.with(|cache| {
        let cache = cache.borrow();
        match &cache[idx] {
            Some((stored, id)) if *stored == name => Some(*id),
            _ => None,
        }
    }) {
        return id;
    }

    let table = class_name_table();
    let (stored, id) = {
        if let Some((&stored, &id)) = table.read().unwrap().get_key_value(name) {
            (stored, id)
        } else {
            let mut write = table.write().unwrap();
            if let Some((&stored, &id)) = write.get_key_value(name) {
                (stored, id)
            } else {
                let stored: &'static str = Box::leak(name.to_string().into_boxed_str());
                let id = write.len() as u32 + 1;
                write.insert(stored, id);

                (stored, id)
            }
        }
    };

    CLASS_INTERN_CACHE.with(|cache| cache.borrow_mut()[idx] = Some((stored, id)));
    id
}

#[inline(always)]
pub fn iterator_class_id() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| intern_class_id("Ljava/util/Iterator;"))
}

#[inline(always)]
pub fn unmodifiable_list_class_id() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| intern_class_id("Ljava/util/Collections$UnmodifiableList;"))
}

pub fn iterator_class_name() -> &'static str {
    static NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    *NAME.get_or_init(|| intern_class_name("Ljava/util/Iterator;"))
}

pub fn unmodifiable_list_class_name() -> &'static str {
    static NAME: std::sync::OnceLock<&'static str> = std::sync::OnceLock::new();
    *NAME.get_or_init(|| intern_class_name("Ljava/util/Collections$UnmodifiableList;"))
}

pub fn string_class_id() -> u32 {
    static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    *ID.get_or_init(|| intern_class_id("Ljava/lang/String;"))
}

#[inline(always)]
pub(crate) fn wrapper_kind(class_id: u32) -> Option<usize> {
    let ids = wrapper_class_ids();
    if class_id == ids[4] {
        Some(4)
    } else if class_id == ids[5] {
        Some(5)
    } else if class_id == ids[0] {
        Some(0)
    } else if class_id == ids[1] {
        Some(1)
    } else if class_id == ids[2] {
        Some(2)
    } else if class_id == ids[3] {
        Some(3)
    } else if class_id == ids[6] {
        Some(6)
    } else if class_id == ids[7] {
        Some(7)
    } else {
        None
    }
}

// Boolean, Byte, Character, Short, Integer, Long, Float, Double.
pub(crate) fn wrapper_class_ids() -> &'static [u32; 8] {
    static IDS: std::sync::OnceLock<[u32; 8]> = std::sync::OnceLock::new();
    IDS.get_or_init(|| [
        intern_class_id("Ljava/lang/Boolean;"),
        intern_class_id("Ljava/lang/Byte;"),
        intern_class_id("Ljava/lang/Character;"),
        intern_class_id("Ljava/lang/Short;"),
        intern_class_id("Ljava/lang/Integer;"),
        intern_class_id("Ljava/lang/Long;"),
        intern_class_id("Ljava/lang/Float;"),
        intern_class_id("Ljava/lang/Double;"),
    ])
}

pub fn intern_class_name(name: &str) -> &'static str {
    let idx = intern_cache_idx(name);
    if let Some(stored) = CLASS_INTERN_CACHE.with(|cache| {
        let cache = cache.borrow();
        match &cache[idx] {
            Some((stored, _)) if *stored == name => Some(*stored),
            _ => None,
        }
    }) {
        return stored;
    }

    let table = class_name_table();
    let (stored, id) = {
        if let Some((&stored, &id)) = table.read().unwrap().get_key_value(name) {
            (stored, id)
        } else {
            let mut write = table.write().unwrap();
            if let Some((&stored, &id)) = write.get_key_value(name) {
                (stored, id)
            } else {
                let stored: &'static str = Box::leak(name.to_string().into_boxed_str());
                let id = write.len() as u32 + 1;
                write.insert(stored, id);

                (stored, id)
            }
        }
    };

    CLASS_INTERN_CACHE.with(|cache| cache.borrow_mut()[idx] = Some((stored, id)));
    stored
}

fn string_table() -> &'static std::sync::RwLock<InternalMap<&'static str, ()>> {
    static TABLE: std::sync::OnceLock<std::sync::RwLock<InternalMap<&'static str, ()>>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::sync::RwLock::new(InternalMap::default()))
}

pub fn intern_string(name: &str) -> &'static str {
    let idx = intern_cache_idx(name);
    if let Some(stored) = STRING_INTERN_CACHE.with(|cache| {
        let cache = cache.borrow();
        match &cache[idx] {
            Some(stored) if *stored == name => Some(*stored),
            _ => None,
        }
    }) {
        return stored;
    }

    let table = string_table();
    let stored = {
        if let Some((&stored, _)) = table.read().unwrap().get_key_value(name) {
            stored
        } else {
            let mut write = table.write().unwrap();
            if let Some((&stored, _)) = write.get_key_value(name) {
                stored
            } else {
                let stored: &'static str = Box::leak(name.to_string().into_boxed_str());
                write.insert(stored, ());
                stored
            }
        }
    };

    STRING_INTERN_CACHE.with(|cache| cache.borrow_mut()[idx] = Some(stored));
    stored
}

fn field_name_table() -> &'static std::sync::RwLock<(InternalMap<&'static str, u32>, Vec<&'static str>)> {
    static TABLE: std::sync::OnceLock<std::sync::RwLock<(InternalMap<&'static str, u32>, Vec<&'static str>)>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::sync::RwLock::new((InternalMap::default(), vec![""])))
}

thread_local! {
    static FIELD_INTERN_CACHE: std::cell::RefCell<Box<[Option<(&'static str, u32)>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
    static FIELD_NAME_CACHE: std::cell::RefCell<Box<[Option<(u32, &'static str)>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
}

pub fn intern_field_id(name: &str) -> u32 {
    let idx = intern_cache_idx(name);
    if let Some(id) = FIELD_INTERN_CACHE.with(|cache| {
        let cache = cache.borrow();
        match &cache[idx] {
            Some((stored, id)) if *stored == name => Some(*id),
            _ => None,
        }
    }) {
        return id;
    }

    let table = field_name_table();
    let (stored, id) = {
        if let Some((&stored, &id)) = table.read().unwrap().0.get_key_value(name) {
            (stored, id)
        } else {
            let mut write = table.write().unwrap();
            if let Some((&stored, &id)) = write.0.get_key_value(name) {
                (stored, id)
            } else {
                let stored: &'static str = Box::leak(name.to_string().into_boxed_str());
                let id = write.1.len() as u32;
                write.0.insert(stored, id);
                write.1.push(stored);

                (stored, id)
            }
        }
    };

    FIELD_INTERN_CACHE.with(|cache| cache.borrow_mut()[idx] = Some((stored, id)));
    id
}

pub fn field_name(id: u32) -> &'static str {
    let idx = (id as usize) & 255;
    if let Some(name) = FIELD_NAME_CACHE.with(|cache| {
        let cache = cache.borrow();
        match &cache[idx] {
            Some((stored_id, name)) if *stored_id == id => Some(*name),
            _ => None,
        }
    }) {
        return name;
    }

    let name = field_name_table().read().unwrap().1.get(id as usize).copied().unwrap_or("");
    FIELD_NAME_CACHE.with(|cache| cache.borrow_mut()[idx] = Some((id, name)));
    name
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CollKind {
    #[default]
    List,
    Set,
    Map,
}

#[derive(Debug, Clone)]
pub enum Bucket {
    Empty,
    One(usize),
    Many(Vec<usize>),
}

impl Bucket {
    fn push(&mut self, idx: usize) {
        match self {
            Bucket::Empty => *self = Bucket::One(idx),
            Bucket::One(first) => *self = Bucket::Many(vec![*first, idx]),
            Bucket::Many(idxs) => idxs.push(idx),
        }
    }

    fn remove(&mut self, idx: usize) -> bool {
        match self {
            Bucket::Empty => true,
            Bucket::One(slot) => *slot == idx,
            Bucket::Many(idxs) => {
                idxs.retain(|&x| x != idx);
                idxs.is_empty()
            }
        }
    }

    fn replace(&mut self, old: usize, new: usize) {
        match self {
            Bucket::Empty => {}
            Bucket::One(slot) => {
                if *slot == old {
                    *slot = new;
                }
            }

            Bucket::Many(idxs) => {
                for slot in idxs.iter_mut() {
                    if *slot == old {
                        *slot = new;
                        break;
                    }
                }
            }
        }
    }
}

pub const BUCKET_DEFER_MAX: usize = 16;

#[derive(Debug, Clone)]
pub struct CollState {
    pub(crate) kind: CollKind,
    pub(crate) elems: Vec<u32>,
    pub(crate) keys: Vec<u32>,
    pub(crate) vals: Vec<u32>,
    pub(crate) is_identity: bool,
    pub(crate) sorted: bool,
    pub(crate) enum_keys: bool,
    pub(crate) comparator: u32,
    pub(crate) buckets: InternalMap<u32, Bucket>,
    pub(crate) entry_hashes: Vec<u32>,
    // When true, entry_hashes is a valid prefix of the entry hashes
    // and only the tail from entry_hashes.len() on still needs
    // computing in ensure_map/ensure_set. Only paths that maintain
    // that prefix set it; a length desync without it means the
    // prefix cannot be trusted and every hash is recomputed.
    pub(crate) hashes_dirty: bool,
    pub(crate) weak_keys: bool,
    pub(crate) ensured: bool,
    // Bumped on every content mutation. A backed view (map keySet,
    // values, entrySet, or a set backed by a map) records the backing
    // map id and version it last synced from in synced_map and
    // synced_version, so a read on the view is O(1) when the backing
    // map has not changed instead of rescanning both sides. Fresh
    // states start from a unique high half so a replaced CollState
    // never matches a stamp recorded against its predecessor.
    pub(crate) version: u64,
    pub(crate) synced_map: u32,
    pub(crate) synced_version: u64,
    pub(crate) cached_hash_version: std::cell::Cell<u64>,
    pub(crate) cached_hash_value: std::cell::Cell<u32>,
    pub(crate) prefix_version: u64,
    pub(crate) prefix_valid_len: std::cell::Cell<usize>,
    pub(crate) cached_list_hash: std::cell::RefCell<Option<Box<(u64, Vec<u32>)>>>,
}

static NEXT_COLL_VERSION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Default for CollState {
    fn default() -> Self {
        Self {
            kind: CollKind::default(),
            elems: Vec::new(),
            keys: Vec::new(),
            vals: Vec::new(),
            is_identity: false,
            sorted: false,
            enum_keys: false,
            comparator: 0,
            buckets: InternalMap::default(),
            entry_hashes: Vec::new(),
            hashes_dirty: false,
            weak_keys: false,
            ensured: false,
            version: NEXT_COLL_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32,
            synced_map: 0,
            synced_version: 0,
            cached_hash_version: std::cell::Cell::new(u64::MAX),
            cached_hash_value: std::cell::Cell::new(0),
            prefix_version: NEXT_COLL_VERSION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32,
            prefix_valid_len: std::cell::Cell::new(usize::MAX),
            cached_list_hash: std::cell::RefCell::new(None),
        }
    }
}

impl CollState {
    pub fn kind(&self) -> CollKind {
        self.kind
    }

    pub fn comparator(&self) -> u32 {
        self.comparator
    }

    pub fn len(&self) -> usize {
        match self.kind {
            CollKind::Map => self.keys.len(),
            CollKind::List | CollKind::Set => self.elems.len(),
        }
    }

    pub(crate) fn bump_version(&mut self) {
        self.version = self.version.wrapping_add(1);
        self.prefix_version = self.prefix_version.wrapping_add(1);
        self.prefix_valid_len.set(0);
    }

    pub(crate) fn bump_version_at(&mut self, idx: usize) {
        self.version = self.version.wrapping_add(1);
        if idx < self.prefix_valid_len.get() {
            self.prefix_valid_len.set(idx);
        }
    }

    pub(crate) fn bump_version_append(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    pub(crate) fn bump_version_truncate(&mut self) {
        self.version = self.version.wrapping_add(1);
    }

    pub fn clear_entries(&mut self) {
        self.bump_version();
        self.elems.clear();
        self.keys.clear();
        self.vals.clear();
        self.buckets.clear();
        self.entry_hashes.clear();
        self.hashes_dirty = false;
    }

    // Entries from idx on changed (or were appended past the old
    // length old_len), so their hashes are unknown. If the hashes
    // were synced or already a valid dirty prefix, keep the prefix
    // before idx and let ensure compute only the tail. Otherwise
    // the prefix cannot be trusted, so drop it and let ensure
    // recompute every hash instead of trusting a stale prefix that
    // happens to line up in length.
    pub(crate) fn hashes_synced(&self, entries_len: usize) -> bool {
        !self.hashes_dirty && self.entry_hashes.len() == entries_len
    }

    pub(crate) fn invalidate_hashes_from(&mut self, idx: usize, old_len: usize) {
        if self.hashes_dirty || self.entry_hashes.len() == old_len {
            self.entry_hashes.truncate(idx);
            self.hashes_dirty = true;
        } else {
            self.entry_hashes.clear();
            self.hashes_dirty = false;
        }
    }

    // The entry vec shrank to new_len with its prefix untouched, so
    // hashes for the surviving prefix stay valid.
    pub(crate) fn truncate_hashes(&mut self, new_len: usize, old_len: usize) {
        if self.hashes_dirty || self.entry_hashes.len() == old_len {
            self.entry_hashes.truncate(new_len);
            self.hashes_dirty = self.entry_hashes.len() < new_len;
        } else {
            self.entry_hashes.clear();
            self.hashes_dirty = false;
        }
    }

    pub fn rebuild_buckets(&mut self) {
        self.buckets.clear();
        if self.entry_hashes.len() <= BUCKET_DEFER_MAX {
            return;
        }

        for idx in 0..self.entry_hashes.len() {
            let hash = self.entry_hashes[idx];
            self.bucket_insert(hash, idx);
        }
    }

    fn bucket_remove(&mut self, hash: u32, idx: usize) {
        if let Some(bucket) = self.buckets.get_mut(&hash) {
            if bucket.remove(idx) {
                *bucket = Bucket::Empty;
            }
        }
    }

    fn bucket_insert(&mut self, hash: u32, idx: usize) {
        match self.buckets.get_mut(&hash) {
            Some(bucket) => bucket.push(idx),
            None => {
                self.buckets.insert(hash, Bucket::One(idx));
            }
        }
    }

    fn bucket_push(&mut self, hash: u32, idx: usize) {
        if !self.buckets.is_empty() {
            self.bucket_insert(hash, idx);
        } else if idx >= BUCKET_DEFER_MAX {
            for prev in 0..self.entry_hashes.len() {
                let prev_hash = self.entry_hashes[prev];
                self.bucket_insert(prev_hash, prev);
            }
            self.bucket_insert(hash, idx);
        }
    }
}

#[derive(Debug, Clone)]
pub enum DeclaredSlots {
    Inline { buf: [u32; 7], len: u8 },
    Heap(Vec<u32>),
}

impl Default for DeclaredSlots {
    fn default() -> Self {
        DeclaredSlots::Inline { buf: [0; 7], len: 0 }
    }
}

impl DeclaredSlots {
    #[inline(always)]
    fn inline_len(len: u8) -> usize {
        (len as usize).min(7)
    }

    #[inline(always)]
    pub fn get_slot(&self, slot: usize) -> Option<u32> {
        match self {
            DeclaredSlots::Inline { buf, len } => {
                if slot < Self::inline_len(*len) {
                    // SAFETY: slot < inline_len(len) <= 7, the buf length.
                    Some(unsafe { *buf.get_unchecked(slot) })
                } else {
                    None
                }
            }

            DeclaredSlots::Heap(vec) => {
                if slot < vec.len() {
                    // SAFETY: slot was bounds-checked against vec.len() immediately above.
                    Some(unsafe { *vec.get_unchecked(slot) })
                } else {
                    None
                }
            }
        }
    }

    #[inline(always)]
    pub fn set_slot(&mut self, slot: usize, val: u32) -> bool {
        match self {
            DeclaredSlots::Inline { buf, len } => {
                if slot < Self::inline_len(*len) {
                    // SAFETY: slot < inline_len(len) <= 7, the buf length.
                    unsafe { *buf.get_unchecked_mut(slot) = val };
                    true
                } else {
                    false
                }
            }

            DeclaredSlots::Heap(vec) => {
                if slot < vec.len() {
                    // SAFETY: slot was bounds-checked against vec.len() immediately above.
                    unsafe { *vec.get_unchecked_mut(slot) = val };
                    true
                } else {
                    false
                }
            }
        }
    }

    #[inline(always)]
    pub fn get_wide_slot(&self, slot: usize) -> Option<u64> {
        let slice: &[u32] = match self {
            DeclaredSlots::Inline { buf, len } => &buf[..Self::inline_len(*len)],
            DeclaredSlots::Heap(vec) => vec,
        };

        if slot < slice.len() {
            let low = slice[slot] as u64;
            let high = if slot + 1 < slice.len() { slice[slot + 1] } else { 0 } as u64;
            Some(low | (high << 32))
        } else {
            None
        }
    }

    #[inline(always)]
    pub fn set_wide_slot(&mut self, slot: usize, val: u64) -> bool {
        let slice: &mut [u32] = match self {
            DeclaredSlots::Inline { buf, len } => &mut buf[..Self::inline_len(*len)],
            DeclaredSlots::Heap(vec) => vec,
        };

        if slot + 1 < slice.len() {
            slice[slot] = val as u32;
            slice[slot + 1] = (val >> 32) as u32;
            true
        } else {
            false
        }
    }

    pub fn resize(&mut self, new_len: usize, value: u32) {
        match self {
            DeclaredSlots::Inline { buf, len } => {
                if new_len <= 7 {
                    if new_len > Self::inline_len(*len) {
                        buf[Self::inline_len(*len)..new_len].fill(value);
                    }
                    *len = new_len as u8;
                } else {
                    let mut vec = buf[..Self::inline_len(*len)].to_vec();
                    vec.resize(new_len, value);
                    *self = DeclaredSlots::Heap(vec);
                }
            }

            DeclaredSlots::Heap(vec) => vec.resize(new_len, value),
        }
    }
}

impl std::ops::Deref for DeclaredSlots {
    type Target = [u32];

    fn deref(&self) -> &[u32] {
        match self {
            DeclaredSlots::Inline { buf, len } => &buf[..Self::inline_len(*len)],
            DeclaredSlots::Heap(vec) => vec,
        }
    }
}

impl std::ops::DerefMut for DeclaredSlots {
    fn deref_mut(&mut self) -> &mut [u32] {
        match self {
            DeclaredSlots::Inline { buf, len } => &mut buf[..Self::inline_len(*len)],
            DeclaredSlots::Heap(vec) => vec,
        }
    }
}

#[derive(Debug, Clone, Default)]
pub enum ExtraFields {
    #[default]
    Empty,
    One(u32, u32),
    Many(Box<InternalMap<&'static str, u32>>),
}

const _: () = assert!(std::mem::size_of::<ExtraFields>() == 16);

pub enum ExtraIter<'a> {
    Empty,
    One(std::option::IntoIter<(&'static str, &'a u32)>),
    Many(std::collections::hash_map::Iter<'a, &'static str, u32>),
}

impl<'a> Iterator for ExtraIter<'a> {
    type Item = (&'static str, &'a u32);

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            ExtraIter::Empty => None,
            ExtraIter::One(iter) => iter.next(),
            ExtraIter::Many(iter) => iter.next().map(|(name, val)| (*name, val)),
        }
    }
}

pub enum ExtraKeys<'a> {
    Empty,
    One(std::option::IntoIter<&'static str>),
    Many(std::collections::hash_map::Keys<'a, &'static str, u32>),
}

impl<'a> Iterator for ExtraKeys<'a> {
    type Item = &'static str;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            ExtraKeys::Empty => None,
            ExtraKeys::One(iter) => iter.next(),
            ExtraKeys::Many(iter) => iter.next().copied(),
        }
    }
}

pub enum ExtraValues<'a> {
    Empty,
    One(std::option::IntoIter<&'a u32>),
    Many(std::collections::hash_map::Values<'a, &'static str, u32>),
}

impl<'a> Iterator for ExtraValues<'a> {
    type Item = &'a u32;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            ExtraValues::Empty => None,
            ExtraValues::One(iter) => iter.next(),
            ExtraValues::Many(iter) => iter.next(),
        }
    }
}

impl ExtraFields {
    #[inline(always)]
    pub fn is_empty(&self) -> bool {
        matches!(self, ExtraFields::Empty) || matches!(self, ExtraFields::Many(map) if map.is_empty())
    }

    #[inline(always)]
    pub fn len(&self) -> usize {
        match self {
            ExtraFields::Empty => 0,
            ExtraFields::One(..) => 1,
            ExtraFields::Many(map) => map.len(),
        }
    }

    #[inline(always)]
    pub fn get(&self, name: &str) -> Option<&u32> {
        match self {
            ExtraFields::Empty => None,
            ExtraFields::One(key, val) => {
                if *key == intern_field_id(name) {
                    Some(val)
                } else {
                    None
                }
            }

            ExtraFields::Many(map) => map.get(name),
        }
    }

    #[inline(always)]
    pub fn get_mut(&mut self, name: &str) -> Option<&mut u32> {
        match self {
            ExtraFields::Empty => None,
            ExtraFields::One(key, val) => {
                if *key == intern_field_id(name) {
                    Some(val)
                } else {
                    None
                }
            }

            ExtraFields::Many(map) => map.get_mut(name),
        }
    }

    #[inline(always)]
    pub fn contains_key(&self, name: &str) -> bool {
        self.get(name).is_some()
    }

    pub fn insert(&mut self, name: String, val: u32) -> Option<u32> {
        let id = intern_field_id(&name);
        match std::mem::take(self) {
            ExtraFields::Empty => {
                *self = ExtraFields::One(id, val);
                None
            }
            ExtraFields::One(key, old) => {
                if key == id {
                    *self = ExtraFields::One(key, val);
                    Some(old)
                } else {
                    let mut map = InternalMap::default();
                    map.insert(field_name(key), old);
                    map.insert(field_name(id), val);
                    *self = ExtraFields::Many(Box::new(map));

                    None
                }
            }

            ExtraFields::Many(mut map) => {
                let old = map.insert(field_name(id), val);
                *self = ExtraFields::Many(map);
                old
            }
        }
    }

    pub fn remove(&mut self, name: &str) -> Option<u32> {
        match self {
            ExtraFields::Empty => None,
            ExtraFields::One(key, val) => {
                if *key == intern_field_id(name) {
                    let old = *val;
                    *self = ExtraFields::Empty;
                    Some(old)
                } else {
                    None
                }
            }

            ExtraFields::Many(map) => map.remove(name),
        }
    }

    pub fn clear(&mut self) {
        *self = ExtraFields::Empty;
    }

    pub fn retain<F: FnMut(&&'static str, &mut u32) -> bool>(&mut self, mut f: F) {
        match self {
            ExtraFields::Empty => {}
            ExtraFields::One(key, val) => {
                let name = field_name(*key);
                if !f(&name, val) {
                    *self = ExtraFields::Empty;
                }
            }

            ExtraFields::Many(map) => map.retain(f),
        }
    }

    #[inline(always)]
    pub fn iter(&self) -> ExtraIter<'_> {
        match self {
            ExtraFields::Empty => ExtraIter::Empty,
            ExtraFields::One(key, val) => ExtraIter::One(Some((field_name(*key), val)).into_iter()),
            ExtraFields::Many(map) => ExtraIter::Many(map.iter()),
        }
    }

    #[inline(always)]
    pub fn keys(&self) -> ExtraKeys<'_> {
        match self {
            ExtraFields::Empty => ExtraKeys::Empty,
            ExtraFields::One(key, _) => ExtraKeys::One(Some(field_name(*key)).into_iter()),
            ExtraFields::Many(map) => ExtraKeys::Many(map.keys()),
        }
    }

    #[inline(always)]
    pub fn values(&self) -> ExtraValues<'_> {
        match self {
            ExtraFields::Empty => ExtraValues::Empty,
            ExtraFields::One(_, val) => ExtraValues::One(Some(val).into_iter()),
            ExtraFields::Many(map) => ExtraValues::Many(map.values()),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct InstanceFields {
    pub declared: DeclaredSlots,
    pub(crate) extra: ExtraFields,
    pub(crate) layout: Option<&'static FieldLayout>,
    pub(crate) coll: Option<Box<CollState>>,
}

#[inline(always)]
fn coll_index(name: &str) -> Option<(u8, usize)> {
    if !matches!(name.as_bytes().first(), Some(b'e' | b'k' | b'v')) {
        return None;
    }

    for (kind, prefix) in [(0u8, "elem_"), (1, "key_"), (2, "val_")] {
        if let Some(rest) = name.strip_prefix(prefix) {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                return rest.parse().ok().map(|i| (kind, i));
            }

            return None;
        }
    }

    None
}

impl InstanceFields {
    pub fn coll_state(&self) -> Option<&CollState> {
        self.coll.as_deref()
    }


    #[inline(always)]
    pub fn set_declared(&mut self, slot: usize, val: u32) {
        if !self.declared.set_slot(slot, val) {
            self.declared.resize(slot + 1, 0);
            self.declared[slot] = val;
        }
    }

    pub fn init_declared(&mut self, num_slots: usize) {
        if self.declared.len() < num_slots {
            self.declared.resize(num_slots, 0);
        }
    }

    #[inline(always)]
    pub fn with_layout(layout: Option<&'static FieldLayout>, num_slots: usize) -> Self {
        let mut fields = Self::default();
        fields.init_declared(num_slots);
        if let Some(layout) = layout.filter(|l| !l.name_slots.is_empty()) {
            fields.layout = Some(layout);
        }
        fields
    }

    fn wrapper_layout(wide: bool) -> &'static FieldLayout {
        static NARROW: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        static WIDE: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        let cell = if wide { &WIDE } else { &NARROW };
        cell.get_or_init(|| {
            let mut name_slots = InternalMap::default();
            name_slots.insert(Box::from(FIELD_VALUE), 0);
            if wide {
                name_slots.insert(Box::from(FIELD_VALUE_HIGH), 1);
            }
            FieldLayout::new(name_slots, 0, if wide { 2 } else { 1 }, vec![0])
        })
    }

    pub fn wrapper(low: u32, high: Option<u32>) -> Self {
        Self { declared: DeclaredSlots::Inline { buf: [low, high.unwrap_or(0), 0, 0, 0, 0, 0], len: if high.is_some() { 2 } else { 1 } }, extra: ExtraFields::Empty, layout: Some(Self::wrapper_layout(high.is_some())), coll: None }
    }

    fn iterator_layout() -> &'static FieldLayout {
        static LAYOUT: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        LAYOUT.get_or_init(|| {
            let mut name_slots = InternalMap::default();
            name_slots.insert(Box::from(FIELD_TARGET), 0);
            name_slots.insert(Box::from(FIELD_CURSOR), 1);
            name_slots.insert(Box::from("lastret"), 2);
            name_slots.insert(Box::from(FIELD_DELEGATE_ITER), 3);
            name_slots.insert(Box::from(FIELD_UNMODIFIABLE), 4);

            FieldLayout::new(name_slots, 0, 5, vec![0b01001])
        })
    }

    pub fn iterator(target: u32, cursor: u32, delegate: u32, unmodifiable: bool) -> Self {
        Self { declared: DeclaredSlots::Inline { buf: [target, cursor, u32::MAX, delegate, unmodifiable as u32, 0, 0], len: 5 }, extra: ExtraFields::Empty, layout: Some(Self::iterator_layout()), coll: None }
    }

    pub fn iterator_descending(target: u32, cursor: u32, unmodifiable: bool) -> Self {
        Self { declared: DeclaredSlots::Inline { buf: [target, cursor, u32::MAX, 0, (unmodifiable as u32) | 2, 0, 0], len: 5 }, extra: ExtraFields::Empty, layout: Some(Self::iterator_layout()), coll: None }
    }

    #[inline(always)]
    pub fn view_target(&self) -> Option<u32> {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::view_layout()) {
                if let DeclaredSlots::Inline { buf, len } = &self.declared {
                    if *len >= 1 {
                        return if buf[0] == 0 { None } else { Some(buf[0]) };
                    }
                }
                return self.declared.get_slot(0).filter(|&t| t != 0);
            }
        }

        self.get(FIELD_VIEW_OF).copied().filter(|&t| t != 0)
    }

    #[inline(always)]
    pub fn view_unmodifiable(&self) -> bool {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::view_layout()) {
                if let DeclaredSlots::Inline { buf, len } = &self.declared {
                    if *len >= 2 {
                        return buf[1] != 0;
                    }
                }
                return self.declared.get_slot(1).unwrap_or(0) != 0;
            }
        }

        self.get(FIELD_UNMODIFIABLE).copied().unwrap_or(0) & 1 != 0
    }

    #[inline(always)]
    pub fn extra_is_empty(&self) -> bool {
        self.extra.is_empty()
    }

    #[inline(always)]
    pub fn iterator_state(&self) -> (Option<u32>, u32, u32, bool) {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::iterator_layout()) {
                if let DeclaredSlots::Inline { buf, len } = &self.declared {
                    if *len >= 5 {
                        let delegate = buf[3];
                        return (if delegate == 0 { None } else { Some(delegate) }, buf[0], buf[1], buf[4] & 2 != 0);
                    }
                }
                let delegate = self.declared.get_slot(3).unwrap_or(0);
                return (if delegate == 0 { None } else { Some(delegate) }, self.declared.get_slot(0).unwrap_or(0), self.declared.get_slot(1).unwrap_or(0), self.declared.get_slot(4).unwrap_or(0) & 2 != 0);
            }
        }

        (self.get(FIELD_DELEGATE_ITER).copied().filter(|&d| d != 0), self.get(FIELD_TARGET).copied().unwrap_or(0), self.get(FIELD_CURSOR).copied().unwrap_or(0), self.get(FIELD_DESCENDING).copied().unwrap_or(0) != 0)
    }

    #[inline(always)]
    pub fn set_iterator_cursor(&mut self, cursor: u32, lastret: u32) {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::iterator_layout()) {
                if let DeclaredSlots::Inline { buf, len } = &mut self.declared {
                    if *len >= 3 {
                        buf[1] = cursor;
                        buf[2] = lastret;
                        return;
                    }
                }
                self.set_declared(1, cursor);
                self.set_declared(2, lastret);
                return;
            }
        }

        match self.get_mut(FIELD_CURSOR) { Some(v) => *v = cursor, None => { self.insert(FIELD_CURSOR.to_string(), cursor); } }
        match self.get_mut("lastret") { Some(v) => *v = lastret, None => { self.insert("lastret".to_string(), lastret); } }
    }

    #[inline(always)]
    pub fn value_field(&self) -> u32 {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::wrapper_layout(false)) || std::ptr::eq(layout, Self::wrapper_layout(true)) {
                return self.declared.get_slot(0).unwrap_or(0);
            }
            if std::ptr::eq(layout, Self::entry_layout()) {
                return self.declared.get_slot(1).unwrap_or(0);
            }
        }

        self.get(FIELD_VALUE).copied().unwrap_or(0)
    }

    fn entry_layout() -> &'static FieldLayout {
        static LAYOUT: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        LAYOUT.get_or_init(|| {
            let mut name_slots = InternalMap::default();
            name_slots.insert(Box::from(FIELD_KEY), 0);
            name_slots.insert(Box::from(FIELD_VALUE), 1);
            name_slots.insert(Box::from("map_id"), 2);

            FieldLayout::new(name_slots, 0, 3, vec![0b00111])
        })
    }

    fn view_layout() -> &'static FieldLayout {
        static LAYOUT: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        LAYOUT.get_or_init(|| {
            let mut name_slots = InternalMap::default();
            name_slots.insert(Box::from(FIELD_VIEW_OF), 0);
            name_slots.insert(Box::from(FIELD_UNMODIFIABLE), 1);

            FieldLayout::new(name_slots, 0, 2, vec![0b00001])
        })
    }

    pub fn view(target: u32, unmodifiable: bool) -> Self {
        Self { declared: DeclaredSlots::Inline { buf: [target, unmodifiable as u32, 0, 0, 0, 0, 0], len: 2 }, extra: ExtraFields::Empty, layout: Some(Self::view_layout()), coll: None }
    }

    pub fn entry(key: u32, value: u32, map_id: u32) -> Self {
        Self { declared: DeclaredSlots::Inline { buf: [key, value, map_id, 0, 0, 0, 0], len: 3 }, extra: ExtraFields::Empty, layout: Some(Self::entry_layout()), coll: None }
    }

    fn buffer_layout() -> &'static FieldLayout {
        static LAYOUT: std::sync::OnceLock<FieldLayout> = std::sync::OnceLock::new();
        LAYOUT.get_or_init(|| {
            let mut name_slots = InternalMap::default();
            for (slot, name) in [FIELD_ARRAY, FIELD_OFFSET, FIELD_POSITION, FIELD_LIMIT, FIELD_CAPACITY, FIELD_LE, FIELD_DIRECT, FIELD_READONLY, FIELD_SHORT_BACKED].into_iter().enumerate() {
                name_slots.insert(Box::from(name), slot as u32);
            }

            FieldLayout::new(name_slots, 0, 9, vec![0b000000001])
        })
    }

    pub fn buffer(state: [u32; 9]) -> Self {
        Self { declared: DeclaredSlots::Heap(state.to_vec()), extra: ExtraFields::Empty, layout: Some(Self::buffer_layout()), coll: None }
    }

    #[inline(always)]
    pub fn buffer_state(&self) -> Option<[u32; 9]> {
        if !self.layout.is_some_and(|layout| std::ptr::eq(layout, Self::buffer_layout())) {
            return None;
        }

        match &self.declared {
            DeclaredSlots::Heap(slots) if slots.len() >= 9 => Some(slots[..9].try_into().unwrap()),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn set_buffer_position(&mut self, position: u32) -> bool {
        if !self.layout.is_some_and(|layout| std::ptr::eq(layout, Self::buffer_layout())) {
            return false;
        }

        self.set_declared(2, position);
        true
    }

    pub fn init_entry(&mut self, key: u32, value: u32) {
        let map_id = self.get("map_id").copied().unwrap_or(0);
        self.layout = Some(Self::entry_layout());
        self.set_declared(0, key);
        self.set_declared(1, value);
        self.set_declared(2, map_id);
        self.extra.remove(FIELD_KEY);
        self.extra.remove(FIELD_VALUE);
        self.extra.remove("map_id");
    }

    #[inline(always)]
    pub fn entry_parts(&self) -> (u32, u32, u32) {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::entry_layout()) {
                return (self.declared.get_slot(0).unwrap_or(0), self.declared.get_slot(1).unwrap_or(0), self.declared.get_slot(2).unwrap_or(0));
            }
        }

        (self.get(FIELD_KEY).copied().unwrap_or(0), self.get(FIELD_VALUE).copied().unwrap_or(0), self.get("map_id").copied().unwrap_or(0))
    }

    #[inline(always)]
    pub fn wrapper_wide(&self) -> u64 {
        if let Some(layout) = self.layout {
            if std::ptr::eq(layout, Self::wrapper_layout(true)) {
                let low = self.declared.get_slot(0).unwrap_or(0) as u64;
                let high = self.declared.get_slot(1).unwrap_or(0) as u64;
                return low | (high << 32);
            }
        }

        let low = self.get(FIELD_VALUE).copied().unwrap_or(0) as u64;
        let high = self.get(FIELD_VALUE_HIGH).copied().unwrap_or(0) as u64;
        low | (high << 32)
    }

    #[inline(always)]
    fn layout_slot(&self, name: &str) -> Option<usize> {
        self.layout.as_ref().and_then(|l| l.name_slots.get(name).copied()).map(|s| s as usize)
    }

    fn coll_vec(&self, kind: u8) -> Option<&Vec<u32>> {
        self.coll.as_ref().map(|c| match kind { 0 => &c.elems, 1 => &c.keys, _ => &c.vals })
    }

    // Write one coll entry (0 elems, 1 keys, 2 vals). Rewriting the
    // value already there changes nothing, so it neither bumps the
    // version nor invalidates hashes; a real write keeps the hash
    // prefix before idx and marks the tail dirty for ensure.
    fn set_coll_entry(&mut self, kind: u8, idx: usize, val: u32) -> Option<u32> {
        let coll = self.coll.get_or_insert_with(|| Box::new(CollState::default()));
        let vec_len = match kind { 0 => coll.elems.len(), 1 => coll.keys.len(), _ => coll.vals.len() };
        let old = match kind { 0 => coll.elems.get(idx).copied(), 1 => coll.keys.get(idx).copied(), _ => coll.vals.get(idx).copied() };
        let kind_change = kind != 0 && coll.kind != CollKind::Map;

        if old == Some(val) && !kind_change {
            return old;
        }

        if kind == 0 && !kind_change { coll.bump_version_at(idx); } else { coll.bump_version(); }
        if kind_change {
            coll.kind = CollKind::Map;
            coll.entry_hashes.clear();
            coll.hashes_dirty = false;
        }

        let vec = match kind { 0 => &mut coll.elems, 1 => &mut coll.keys, _ => &mut coll.vals };
        if idx >= vec.len() {
            vec.resize(idx + 1, 0);
        }
        vec[idx] = val;

        if !kind_change && (kind == 1 || (kind == 0 && coll.kind != CollKind::Map)) {
            coll.invalidate_hashes_from(idx, vec_len);
        }

        old
    }

    // Sparse entry removal: the last entry pops, any other slot is
    // zeroed in place. Removing an already-zero slot changes
    // nothing and does not bump the version.
    fn remove_coll_entry(&mut self, kind: u8, idx: usize) -> Option<u32> {
        let coll = self.coll.as_mut()?;
        let vec_len = match kind { 0 => coll.elems.len(), 1 => coll.keys.len(), _ => coll.vals.len() };
        let old = match kind { 0 => coll.elems.get(idx).copied(), 1 => coll.keys.get(idx).copied(), _ => coll.vals.get(idx).copied() }?;

        if idx + 1 < vec_len && old == 0 {
            return Some(old);
        }

        if kind == 0 { coll.bump_version_at(idx); } else { coll.bump_version(); }
        let hashed = kind == 1 || (kind == 0 && coll.kind != CollKind::Map);
        let vec = match kind { 0 => &mut coll.elems, 1 => &mut coll.keys, _ => &mut coll.vals };
        if idx + 1 == vec_len {
            vec.pop();
            if hashed {
                coll.truncate_hashes(vec_len - 1, vec_len);
            }
        } else {
            vec[idx] = 0;
            if hashed {
                coll.invalidate_hashes_from(idx, vec_len);
            }
        }

        Some(old)
    }

    #[inline(always)]
    pub fn get(&self, name: &str) -> Option<&u32> {
        if name.as_bytes().first() == Some(&b'_') {
            if let Some(val) = self.extra.get(name) {
                return Some(val);
            }
            if let Some(slot) = self.layout_slot(name) {
                return self.declared.get(slot);
            }

            return None;
        }

        if let Some((kind, idx)) = coll_index(name) {
            return self.coll_vec(kind).and_then(|v| v.get(idx));
        }
        if let Some(slot) = self.layout_slot(name) {
            if let Some(val) = self.declared.get(slot) {
                return Some(val);
            }
        }

        self.extra.get(name)
    }

    #[inline]
    pub fn get_mut(&mut self, name: &str) -> Option<&mut u32> {
        if let Some((kind, idx)) = coll_index(name) {
            return self.coll.as_mut().and_then(|c| {
                let vec_len = match kind { 0 => c.elems.len(), 1 => c.keys.len(), _ => c.vals.len() };
                if idx >= vec_len {
                    return None;
                }

                if kind == 0 { c.bump_version_at(idx); } else { c.bump_version(); }
                if kind == 1 || (kind == 0 && c.kind != CollKind::Map) {
                    c.invalidate_hashes_from(idx, vec_len);
                }
                match kind { 0 => c.elems.get_mut(idx), 1 => c.keys.get_mut(idx), _ => c.vals.get_mut(idx) }
            });
        }
        if let Some(slot) = self.layout_slot(name) {
            self.init_declared(slot + 1);
            return self.declared.get_mut(slot);
        }

        self.extra.get_mut(name)
    }

    #[inline]
    pub fn insert(&mut self, name: String, val: u32) -> Option<u32> {
        if let Some((kind, idx)) = coll_index(&name) {
            return self.set_coll_entry(kind, idx, val);
        }

        if let Some(slot) = self.layout_slot(&name) {
            let old = self.declared.get(slot).copied();
            self.set_declared(slot, val);
            return old;
        }

        self.extra.insert(name, val)
    }

    pub fn remove(&mut self, name: &str) -> Option<u32> {
        if let Some((kind, idx)) = coll_index(name) {
            return self.remove_coll_entry(kind, idx);
        }

        if let Some(slot) = self.layout_slot(name) {
            let old = self.declared.get(slot).copied()?;
            self.declared[slot] = 0;
            return Some(old);
        }

        self.extra.remove(name)
    }

    pub fn remove_extra(&mut self, name: &str) -> Option<u32> {
        self.extra.remove(name)
    }

    pub fn coll_len(&self) -> usize {
        self.coll.as_ref().map_or(0, |c| c.len())
    }

    pub fn elem_ref(&self, idx: usize) -> Option<&u32> {
        self.coll.as_ref().and_then(|c| c.elems.get(idx))
    }

    pub fn key_ref(&self, idx: usize) -> Option<&u32> {
        self.coll.as_ref().and_then(|c| c.keys.get(idx))
    }

    pub fn val_ref(&self, idx: usize) -> Option<&u32> {
        self.coll.as_ref().and_then(|c| c.vals.get(idx))
    }

    pub fn set_elem(&mut self, idx: usize, val: u32) {
        self.set_coll_entry(0, idx, val);
    }

    pub fn set_key(&mut self, idx: usize, val: u32) {
        self.set_coll_entry(1, idx, val);
    }

    pub fn set_val(&mut self, idx: usize, val: u32) {
        self.set_coll_entry(2, idx, val);
    }

    pub fn remove_elem(&mut self, idx: usize) -> Option<u32> {
        self.remove_coll_entry(0, idx)
    }


    pub fn push_elem(&mut self, val: u32) {
        let coll = self.coll.get_or_insert_with(|| Box::new(CollState::default()));
        let old_len = coll.elems.len();
        coll.bump_version_append();
        coll.elems.push(val);
        if coll.kind != CollKind::Map {
            coll.invalidate_hashes_from(old_len, old_len);
        }
        if !self.extra.is_empty() {
            self.extra.remove(FIELD_SIZE);
        }
    }

    // Shift insertion (deque/queue addFirst is insert_elem(0, val)):
    // one memmove of the tail. The new entry hash is unknown here,
    // so hashes keep the prefix before idx and ensure computes the
    // tail once.
    pub fn insert_elem(&mut self, idx: usize, val: u32) {
        let coll = self.coll.get_or_insert_with(|| Box::new(CollState::default()));
        let old_len = coll.elems.len();
        if idx == old_len { coll.bump_version_append(); } else { coll.bump_version_at(idx); }
        coll.elems.insert(idx, val);
        if coll.kind != CollKind::Map {
            coll.invalidate_hashes_from(idx, old_len);
        }
        if !self.extra.is_empty() {
            self.extra.remove(FIELD_SIZE);
        }
    }

    pub fn set_coll_len(&mut self, len: usize) {
        let coll = self.coll.get_or_insert_with(|| Box::new(CollState::default()));
        let old_len = coll.len();
        let vals_len_ok = coll.kind != CollKind::Map || coll.vals.len() == len;

        if len != old_len || !vals_len_ok {
            coll.bump_version();
            match coll.kind {
                CollKind::Map => {
                    coll.keys.resize(len, 0);
                    coll.vals.resize(len, 0);
                }

                CollKind::List | CollKind::Set => {
                    coll.elems.resize(len, 0);
                }
            }

            if len < old_len {
                coll.truncate_hashes(len, old_len);
            } else if len > old_len {
                coll.invalidate_hashes_from(old_len, old_len);
            }
            if !coll.buckets.is_empty() {
                coll.rebuild_buckets();
            }
        }

        if !self.extra.is_empty() {
            self.extra.remove(FIELD_SIZE);
        }
    }

    #[inline]
    pub fn contains_key(&self, name: &str) -> bool {
        if let Some((kind, idx)) = coll_index(name) {
            return self.coll_vec(kind).map_or(false, |v| idx < v.len());
        }
        if self.layout_slot(name).is_some() {
            return true;
        }

        self.extra.contains_key(name)
    }

    pub fn keys(&self) -> ExtraKeys<'_> {
        self.extra.keys()
    }

    pub fn values(&self) -> ExtraValues<'_> {
        self.extra.values()
    }

    pub fn iter(&self) -> ExtraIter<'_> {
        self.extra.iter()
    }

    pub fn clear(&mut self) {
        self.extra.clear();
        if let Some(coll) = &mut self.coll {
            coll.clear_entries();
        }
    }

    pub fn retain<F: FnMut(&&'static str, &mut u32) -> bool>(&mut self, f: F) {
        self.extra.retain(f);
    }


    #[inline(always)]
    pub fn slot_value(&self, slot: Option<u32>, name: &str) -> Option<u32> {
        if let Some(slot) = slot {
            if let Some(val) = self.declared.get(slot as usize) {
                return Some(*val);
            }
        }

        self.extra.get(name).copied()
    }

    pub fn sorted_layout(&self) -> Option<&'static FieldLayout> {
        if self.extra.is_empty() && self.coll.is_none() {
            if let Some(layout) = self.layout {
                if !layout.has_coll_names {
                    return Some(layout);
                }
            }
        }

        None
    }

    pub fn named_entry_refs(&self) -> Vec<(std::borrow::Cow<'_, str>, u32)> {
        self.named_entry_refs_sorted().0
    }

    pub fn named_entry_refs_sorted(&self) -> (Vec<(std::borrow::Cow<'_, str>, u32)>, bool) {
        if self.extra.is_empty() && self.coll.is_none() {
            if let Some(layout) = &self.layout {
                if !layout.has_coll_names {
                    let out = layout.sorted_slots.iter().map(|(name, slot, _)| (std::borrow::Cow::Borrowed(name.as_ref()), self.declared.get(*slot as usize).copied().unwrap_or(0))).collect();
                    return (out, true);
                }
            }
        }

        let coll_len = self.coll.as_ref().map_or(0, |c| c.elems.len() + c.keys.len() + c.vals.len());
        let layout_len = self.layout.as_ref().map_or(0, |l| l.name_slots.len());
        let mut out = Vec::with_capacity(self.extra.len() + layout_len + coll_len);

        for (k, v) in self.extra.iter() {
            let resolved = if k.as_bytes().first() == Some(&b'_') {
                *v
            } else if let Some((kind, idx)) = coll_index(k) {
                self.coll_vec(kind).and_then(|vec| vec.get(idx)).copied().unwrap_or(0)
            } else if let Some(slot) = self.layout_slot(k) {
                self.declared.get(slot).copied().unwrap_or(*v)
            } else {
                *v
            };

            out.push((std::borrow::Cow::Borrowed(k), resolved));
        }

        if let Some(layout) = &self.layout {
            for (name, slot) in &layout.name_slots {
                if !self.extra.contains_key(name.as_ref()) {
                    let resolved = if name.as_bytes().first() != Some(&b'_') {
                        match coll_index(name) {
                            Some((kind, idx)) => self.coll_vec(kind).and_then(|vec| vec.get(idx)).copied().unwrap_or(0),
                            None => self.declared.get(*slot as usize).copied().unwrap_or(0),
                        }
                    } else {
                        self.declared.get(*slot as usize).copied().unwrap_or(0)
                    };

                    out.push((std::borrow::Cow::Borrowed(name.as_ref()), resolved));
                }
            }
        }

        if let Some(coll) = &self.coll {
            for (i, v) in coll.elems.iter().enumerate() {
                out.push((std::borrow::Cow::Owned(format!("elem_{}", i)), *v));
            }
            for (i, v) in coll.keys.iter().enumerate() {
                out.push((std::borrow::Cow::Owned(format!("key_{}", i)), *v));
            }
            for (i, v) in coll.vals.iter().enumerate() {
                out.push((std::borrow::Cow::Owned(format!("val_{}", i)), *v));
            }
        }

        (out, false)
    }

    pub fn attach_layout(&mut self, layout: &'static FieldLayout, num_slots: usize) {
        self.init_declared(num_slots);
        if self.extra.is_empty() {
            self.layout = Some(layout);
            return;
        }

        let migrated: Vec<(&'static str, u32)> = self.extra.iter().filter(|(name, _)| layout.name_slots.contains_key(*name)).map(|(n, v)| (n, *v)).collect();
        self.layout = Some(layout);
        for (name, val) in migrated {
            self.extra.remove(name);
            self.insert(name.to_string(), val);
        }
    }
}

impl std::ops::Index<&str> for InstanceFields {
    type Output = u32;
    fn index(&self, name: &str) -> &u32 {
        self.get(name).expect("no entry found for key")
    }
}

impl std::ops::Index<&String> for InstanceFields {
    type Output = u32;
    fn index(&self, name: &String) -> &u32 {
        self.get(name).expect("no entry found for key")
    }
}

impl From<InternalMap<String, u32>> for InstanceFields {
    fn from(extra: InternalMap<String, u32>) -> Self {
        let mut fields = Self::default();
        for (name, val) in extra {
            fields.insert(name, val);
        }
        fields
    }
}

impl FromIterator<(String, u32)> for InstanceFields {
    fn from_iter<T: IntoIterator<Item = (String, u32)>>(iter: T) -> Self {
        let mut fields = Self::default();
        for (name, val) in iter {
            fields.insert(name, val);
        }
        fields
    }
}

#[derive(Debug, Clone)]
pub enum DalvikObject {
    Instance {
        class_name: &'static str,
        fields: InstanceFields,
    },
    Array {
        element_type: &'static str,
        data: ArrayData,
    },
    String(String),
    Class(String),
    Native(NativeResource),
}

const _: () = assert!(std::mem::size_of::<CollState>() == 208);

pub const DEFAULT_MAX_HEAP_BYTES: usize = 256 * 1024 * 1024;
pub const WEAK_REF_FLAG: u8 = 8;
pub const SOFT_REF_FLAG: u8 = 16;
pub const MAX_ZIP_CACHE_ENTRIES: usize = 32;
pub const MAX_ZIP_CACHE_BYTES: usize = 64 * 1024 * 1024;

// Sizes model a Java heap, not the Rust representation: an object
// header plus one word per field, a backing array header plus one
// word per slot for collections, and compact-string bytes. Counting
// Rust struct and hash-map overhead instead inflated the live set
// several-fold and OOMed programs whose real Java heap fits.
#[inline(always)]
fn approx_object_bytes(obj: &DalvikObject) -> usize {
    match obj {
        DalvikObject::Instance { fields, .. } => {
            let mut bytes = 32 + fields.declared.len() * 4 + fields.extra.len() * 16;
            if let Some(coll) = &fields.coll {
                bytes += 32 + (coll.elems.len() + coll.keys.len() + coll.vals.len() + coll.entry_hashes.len()) * 4 + coll.buckets.len() * 16;
            }

            bytes
        }

        DalvikObject::Array { data, .. } => {
            let elem_bytes = match data {
                ArrayData::Boolean(_) | ArrayData::Byte(_) => 1,
                ArrayData::Char(_) | ArrayData::Short(_) => 2,
                ArrayData::Int(_) | ArrayData::Float(_) | ArrayData::Object(_) => 4,
                ArrayData::Long(_) | ArrayData::Double(_) => 8,
            };

            16 + data.len() * elem_bytes
        }

        DalvikObject::String(s) | DalvikObject::Class(s) => 32 + s.len(),

        DalvikObject::Native(resource) => 32 + match resource {
            NativeResource::Hasher(_, buf) | NativeResource::Buffer(buf) => buf.len(),
            NativeResource::Stream(ids) | NativeResource::IntStream(ids) => ids.len() * 4,
            NativeResource::LongStream(ids) | NativeResource::DoubleStream(ids) => ids.len() * 8,
            NativeResource::Crc32(_) | NativeResource::Deflater(_) | NativeResource::Inflater(_) => 256,
            NativeResource::ZipArchive(entries) => entries.iter().map(|e| e.0.len() + e.1.len() + 64).sum(),
        },
    }
}

pub struct Heap {
    objects: Vec<Option<DalvikObject>>,
    receiver_words: Vec<u64>,
    pub(crate) class_objects: InternalMap<String, ObjectId>,
    pub(crate) string_meta: Vec<u64>,
    pub(crate) class_object_by_id: Vec<ObjectId>,
    pub(crate) valueof_cache: InternalMap<(&'static str, u64), ObjectId>,
    pub(crate) integer_cache: Vec<ObjectId>,
    pub(crate) empty_iterator_id: ObjectId,
    free_list: Vec<ObjectId>,
    recent: Vec<ObjectId>,
    recent_idx: usize,
    pub(crate) live_count: usize,
    pub(crate) post_gc_live: usize,
    pub(crate) allocs_since_gc: usize,
    pub allocated_bytes: usize,
    pub post_gc_bytes: usize,
    pub(crate) max_bytes: usize,
    pub oom_pending: bool,
}

fn intern_wrapped_id(prefix: u8, body: &str, suffix: Option<u8>, dots_to_slashes: bool) -> u32 {
    let mut buf = [0u8; 192];
    let total = 1 + body.len() + suffix.is_some() as usize;
    if total > buf.len() {
        let body = if dots_to_slashes { body.replace('.', "/") } else { body.to_string() };
        return match suffix {
            Some(suffix) => intern_class_id(&format!("{}{}{}", prefix as char, body, suffix as char)),
            None => intern_class_id(&format!("{}{}", prefix as char, body)),
        };
    }

    buf[0] = prefix;
    for (i, b) in body.bytes().enumerate() {
        buf[1 + i] = if dots_to_slashes && b == b'.' { b'/' } else { b };
    }
    if let Some(suffix) = suffix {
        buf[total - 1] = suffix;
    }
    intern_class_id(std::str::from_utf8(&buf[..total]).unwrap())
}

impl Heap {
    pub fn new() -> Self {
        Self {
            objects: vec![None],
            receiver_words: vec![0],
            class_objects: InternalMap::default(),
            string_meta: vec![0],
            class_object_by_id: vec![0],
            valueof_cache: InternalMap::default(),
            integer_cache: vec![0; 8321],
            empty_iterator_id: 0,
            free_list: Vec::new(),
            recent: vec![0; 8192],
            recent_idx: 0,
            live_count: 0,
            post_gc_live: 0,
            allocs_since_gc: 0,
            allocated_bytes: 0,
            post_gc_bytes: 0,
            max_bytes: DEFAULT_MAX_HEAP_BYTES,
            oom_pending: false,
        }
    }

    pub fn live_count(&self) -> usize {
        self.live_count
    }

    pub fn post_gc_live(&self) -> usize {
        self.post_gc_live
    }

    pub fn allocs_since_gc(&self) -> usize {
        self.allocs_since_gc
    }

    pub fn max_bytes(&self) -> usize {
        self.max_bytes
    }

    pub fn get_or_create_class_object(&mut self, desc: &str) -> ObjectId {
        let inner = desc.strip_prefix('L').and_then(|s| s.strip_suffix(';')).unwrap_or(desc);
        if !inner.contains('.') {
            if let Some(&id) = self.class_objects.get(inner) {
                return id;
            }
        }

        let norm = inner.replace('.', "/");
        if let Some(&id) = self.class_objects.get(&norm) {
            return id;
        }

        let formatted = if desc.starts_with('[') || (desc.len() == 1 && matches!(desc.as_bytes()[0], b'Z' | b'B' | b'C' | b'S' | b'I' | b'J' | b'F' | b'D' | b'V')) {
            desc.to_string()
        } else {
            format!("L{};", norm)
        };

        let id = self.alloc(DalvikObject::Class(formatted));
        if id != 0 {
            self.class_objects.insert(norm, id);
        }
        id
    }

    pub fn class_object_for(&mut self, id: ObjectId) -> Option<ObjectId> {
        let class_id = self.class_id(id);
        if class_id == 0 || self.get(id).is_none() {
            return None;
        }
        if let Some(&cached) = self.class_object_by_id.get(class_id as usize) {
            if cached != 0 {
                return Some(cached);
            }
        }

        let desc = match self.get(id) {
            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
            Some(DalvikObject::String(_)) => intern_class_name("Ljava/lang/String;"),
            Some(DalvikObject::Class(_)) => intern_class_name("Ljava/lang/Class;"),
            Some(DalvikObject::Array { element_type, .. }) => intern_class_name(&format!("[{}", element_type)),
            _ => return None,
        };

        let obj_id = self.get_or_create_class_object(&desc);
        if class_id as usize >= self.class_object_by_id.len() {
            self.class_object_by_id.resize(class_id as usize + 1, 0);
        }
        self.class_object_by_id[class_id as usize] = obj_id;
        Some(obj_id)
    }

    pub fn alloc(&mut self, obj: DalvikObject) -> ObjectId {
        self.alloc_with_class_id(obj, 0)
    }

    pub fn integer_value_of(&mut self, val: u32) -> ObjectId {
        let v = val as i32;
        if (-128..=8192).contains(&v) {
            let idx = (v + 128) as usize;
            let cached = self.integer_cache[idx];
            if cached != 0 {
                return cached;
            }

            let id = self.alloc(DalvikObject::Instance {
                class_name: intern_class_name("Ljava/lang/Integer;"),
                fields: InstanceFields::wrapper(val, None),
            });
            self.integer_cache[idx] = id;
            return id;
        }

        self.alloc(DalvikObject::Instance {
            class_name: intern_class_name("Ljava/lang/Integer;"),
            fields: InstanceFields::wrapper(val, None),
        })
    }

    pub fn empty_iterator(&mut self) -> ObjectId {
        if self.empty_iterator_id != 0 {
            return self.empty_iterator_id;
        }

        let id = self.alloc_with_class_id(DalvikObject::Instance {
            class_name: iterator_class_name(),
            fields: InstanceFields::iterator(0, 0, 0, true),
        }, iterator_class_id());
        self.empty_iterator_id = id;

        id
    }

    #[cold]
    fn derive_class_id(obj: &DalvikObject) -> u32 {
        match &obj {
            DalvikObject::Instance { class_name, .. } => {
                if class_name.starts_with('L') && class_name.ends_with(';') {
                    intern_class_id(class_name)
                } else if class_name.starts_with('[') {
                    intern_class_id(class_name)
                } else {
                    intern_wrapped_id(b'L', clean_class_name(class_name), Some(b';'), true)
                }
            }

            DalvikObject::String(_) => string_class_id(),
            DalvikObject::Class(_) => {
                static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
                *ID.get_or_init(|| intern_class_id("Ljava/lang/Class;"))
            }
            DalvikObject::Array { element_type, .. } => match &**element_type {
                "B" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[B")) }
                "C" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[C")) }
                "I" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[I")) }
                "J" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[J")) }
                "Z" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[Z")) }
                "S" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[S")) }
                "F" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[F")) }
                "D" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[D")) }
                "Ljava/lang/String;" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[Ljava/lang/String;")) }
                "Ljava/lang/Object;" => { static ID: std::sync::OnceLock<u32> = std::sync::OnceLock::new(); *ID.get_or_init(|| intern_class_id("[Ljava/lang/Object;")) }
                _ => intern_wrapped_id(b'[', element_type, None, false),
            },

            _ => 0,
        }
    }

    #[inline]
    pub fn alloc_with_class_id(&mut self, obj: DalvikObject, class_id: u32) -> ObjectId {
        let hard_cap = self.max_bytes.saturating_add(self.max_bytes / 2);
        if self.allocated_bytes > hard_cap {
            self.oom_pending = true;
            return 0;
        }

        let bytes = approx_object_bytes(&obj);

        let class_id = if class_id != 0 {
            class_id
        } else {
            Self::derive_class_id(&obj)
        };

        let id = match self.free_list.pop() {
            Some(id) => {
                // SAFETY: free-list ids were live object indices, and objects and receiver_words grow together and never shrink, so id is in bounds for both.
                unsafe {
                    *self.objects.get_unchecked_mut(id as usize) = Some(obj);
                    *self.receiver_words.get_unchecked_mut(id as usize) = class_id as u64;
                }
                id
            }

            None => {
                let id = self.objects.len() as u32;
                self.objects.push(Some(obj));
                self.receiver_words.push(class_id as u64);
                self.string_meta.push(0);

                id
            }
        };

        self.live_count += 1;
        self.allocs_since_gc += 1;
        self.allocated_bytes = self.allocated_bytes.saturating_add(bytes);
        // SAFETY: recent is built with 8192 entries and recent_idx is masked to 8191 on every write, so the index is in bounds.
        unsafe { *self.recent.get_unchecked_mut(self.recent_idx) = id };
        self.recent_idx = (self.recent_idx + 1) & 8191;

        id
    }

    #[inline(always)]
    pub fn get_slot(&self, id: ObjectId, slot: usize) -> Option<u32> {
        if id == 0 || id as usize >= self.objects.len() {
            return None;
        }

        // SAFETY: id was bounds-checked against objects.len() immediately above.
        match unsafe { self.objects.get_unchecked(id as usize) } {
            Some(DalvikObject::Instance { fields, .. }) => fields.declared.get_slot(slot),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn get_wide_slot(&self, id: ObjectId, slot: usize) -> Option<u64> {
        if id == 0 || id as usize >= self.objects.len() {
            return None;
        }

        // SAFETY: id was bounds-checked against objects.len() immediately above.
        match unsafe { self.objects.get_unchecked(id as usize) } {
            Some(DalvikObject::Instance { fields, .. }) => fields.declared.get_wide_slot(slot),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn receiver_word(&self, id: ObjectId) -> u64 {
        self.receiver_words.get(id as usize).copied().unwrap_or(0)
    }

    #[inline(always)]
    pub fn class_id(&self, id: ObjectId) -> u32 {
        self.receiver_word(id) as u32
    }

    #[inline(always)]
    pub fn has_object_flag(&self, id: ObjectId, flag: u8) -> bool {
        (self.receiver_word(id) >> 32) as u8 & flag != 0
    }

    pub fn set_object_flag(&mut self, id: ObjectId, flag: u8) {
        if let Some(word) = self.receiver_words.get_mut(id as usize) {
            *word |= (flag as u64) << 32;
        }
    }

    pub fn clone_slots(&mut self, src_id: ObjectId, dst_id: ObjectId) {
        let cloned_fields = match self.get(src_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.clone(),
            _ => return,
        };

        if let Some(DalvikObject::Instance { fields, .. }) = self.get_mut(dst_id) {
            *fields = cloned_fields;
        }
        if (src_id as usize) < self.receiver_words.len() && (dst_id as usize) < self.receiver_words.len() {
            self.receiver_words[dst_id as usize] = self.receiver_words[src_id as usize];
        }
    }

    pub(crate) fn copy_byte_range(&mut self, src_id: ObjectId, src_pos: usize, dst_id: ObjectId, dst_pos: usize, length: usize) {
        if src_id == dst_id {
            if let Some(DalvikObject::Array { data: ArrayData::Byte(v), .. }) = self.get_mut(src_id) {
                if src_pos.checked_add(length).is_some_and(|end| end <= v.len()) {
                    v.copy_within(src_pos..src_pos + length, dst_pos);
                }
            }

            return;
        }

        let (src_obj, dst_obj) = if src_id < dst_id {
            if dst_id as usize >= self.objects.len() {
                return;
            }

            let (left, right) = self.objects.split_at_mut(dst_id as usize);
            (left.get(src_id as usize).and_then(|o| o.as_ref()), right.first_mut().and_then(|o| o.as_mut()))
        } else {
            if src_id as usize >= self.objects.len() {
                return;
            }

            let (left, right) = self.objects.split_at_mut(src_id as usize);
            (right.first().and_then(|o| o.as_ref()), left.get_mut(dst_id as usize).and_then(|o| o.as_mut()))
        };

        if let (Some(DalvikObject::Array { data: ArrayData::Byte(src), .. }), Some(DalvikObject::Array { data: ArrayData::Byte(dst), .. })) = (src_obj, dst_obj) {
            if src_pos.checked_add(length).is_some_and(|end| end <= src.len()) {
                dst[dst_pos..dst_pos + length].copy_from_slice(&src[src_pos..src_pos + length]);
            }
        }
    }

    pub fn arraycopy(
        &mut self,
        src_id: ObjectId,
        src_pos: usize,
        dst_id: ObjectId,
        dst_pos: usize,
        length: usize,
    ) -> Result<(), String> {
        if src_id == 0 || dst_id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }
        if length == 0 {
            return Ok(());
        }

        if src_id == dst_id {
            let obj = self.objects.get_mut(src_id as usize)
                .and_then(|o| o.as_mut())
                .ok_or_else(|| "java.lang.ArrayStoreException: src is not an array".to_string())?;

            match obj {
                DalvikObject::Array { data, .. } => match data {
                    ArrayData::Int(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Byte(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Boolean(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Char(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Short(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Long(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Float(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Double(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    ArrayData::Object(v) => {
                        if src_pos + length <= v.len() && dst_pos + length <= v.len() {
                            v.copy_within(src_pos..src_pos + length, dst_pos);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }
                },

                _ => return Err("java.lang.ArrayStoreException: src is not an array".to_string()),
            }

            return Ok(());
        }

        let (src_obj, dst_obj) = if src_id < dst_id {
            if (dst_id as usize) >= self.objects.len() {
                return Err("java.lang.ArrayStoreException: dst is not an array".to_string());
            }

            let (left, right) = self.objects.split_at_mut(dst_id as usize);
            let s = left.get(src_id as usize).and_then(|o| o.as_ref());
            let d = right.first_mut().and_then(|o| o.as_mut());
            match (s, d) {
                (Some(s), Some(d)) => (s, d),
                (None, _) => return Err("java.lang.ArrayStoreException: src is not an array".to_string()),
                (_, None) => return Err("java.lang.ArrayStoreException: dst is not an array".to_string()),
            }
        } else {
            if (src_id as usize) >= self.objects.len() {
                return Err("java.lang.ArrayStoreException: src is not an array".to_string());
            }

            let (left, right) = self.objects.split_at_mut(src_id as usize);
            let s = right.first().and_then(|o| o.as_ref());
            let d = left.get_mut(dst_id as usize).and_then(|o| o.as_mut());
            match (s, d) {
                (Some(s), Some(d)) => (s, d),
                (None, _) => return Err("java.lang.ArrayStoreException: src is not an array".to_string()),
                (_, None) => return Err("java.lang.ArrayStoreException: dst is not an array".to_string()),
            }
        };

        match (src_obj, dst_obj) {
            (DalvikObject::Array { data: src_data, .. }, DalvikObject::Array { data: dst_data, .. }) => {
                match (src_data, dst_data) {
                    (ArrayData::Int(s), ArrayData::Int(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Byte(s), ArrayData::Byte(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Boolean(s), ArrayData::Boolean(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Char(s), ArrayData::Char(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Short(s), ArrayData::Short(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Long(s), ArrayData::Long(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Float(s), ArrayData::Float(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Double(s), ArrayData::Double(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    (ArrayData::Object(s), ArrayData::Object(d)) => {
                        if src_pos + length <= s.len() && dst_pos + length <= d.len() {
                            d[dst_pos..dst_pos + length].copy_from_slice(&s[src_pos..src_pos + length]);
                        } else {
                            return Err("java.lang.ArrayIndexOutOfBoundsException".to_string());
                        }
                    }

                    _ => return Err("java.lang.ArrayStoreException: incompatible array types".to_string()),
                }
            }

            (DalvikObject::Array { .. }, _) => return Err("java.lang.ArrayStoreException: dst is not an array".to_string()),
            (_, _) => return Err("java.lang.ArrayStoreException: src is not an array".to_string()),
        }

        Ok(())
    }

    #[inline(always)]
    pub fn set_slot(&mut self, id: ObjectId, slot: usize, val: u32) {
        if id == 0 || id as usize >= self.objects.len() {
            return;
        }

        // SAFETY: id was bounds-checked against objects.len() immediately above.
        if let Some(DalvikObject::Instance { fields, .. }) = unsafe { self.objects.get_unchecked_mut(id as usize) } {
            fields.set_declared(slot, val);
        }
    }

    #[inline(always)]
    pub fn set_wide_slot(&mut self, id: ObjectId, slot: usize, val: u64) {
        if id == 0 || id as usize >= self.objects.len() {
            return;
        }

        // SAFETY: id was bounds-checked against objects.len() immediately above.
        if let Some(DalvikObject::Instance { fields, .. }) = unsafe { self.objects.get_unchecked_mut(id as usize) } {
            if !fields.declared.set_wide_slot(slot, val) {
                fields.set_declared(slot, val as u32);
                fields.set_declared(slot + 1, (val >> 32) as u32);
            }
        }
    }

    #[inline(always)]
    pub fn coll(&self, id: ObjectId) -> Option<&CollState> {
        match self.get(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.coll.as_deref(),
            _ => None,
        }
    }

    pub fn coll_mut(&mut self, id: ObjectId) -> Option<&mut CollState> {
        match self.get_mut(id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.coll.as_deref_mut(),
            _ => None,
        }
    }

    pub fn ensure_coll(&mut self, id: ObjectId, kind: CollKind) -> Option<&mut CollState> {
        match self.get_mut(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let coll = fields.coll.get_or_insert_with(|| Box::new(CollState::default()));
                if coll.kind != kind {
                    coll.bump_version();
                    coll.kind = kind;
                    coll.ensured = false;
                    coll.entry_hashes.clear();
                    coll.hashes_dirty = false;
                    coll.buckets.clear();
                }
                Some(coll)
            }

            _ => None,
        }
    }

    pub fn coll_is_backed(&self, id: ObjectId) -> bool {
        self.coll(id).is_some()
    }

    pub fn coll_is_map(&self, id: ObjectId) -> bool {
        self.coll(id).map_or(false, |c| c.kind == CollKind::Map)
    }

    pub fn coll_is_set(&self, id: ObjectId) -> bool {
        self.coll(id).map_or(false, |c| c.kind == CollKind::Set)
    }

    #[inline(always)]
    pub fn coll_len(&self, id: ObjectId) -> Option<usize> {
        self.coll(id).map(|c| c.len())
    }

    #[inline(always)]
    pub fn coll_get(&self, id: ObjectId, idx: usize) -> Option<u32> {
        self.coll(id).map(|c| c.elems.get(idx).copied().unwrap_or(0))
    }

    #[inline(always)]
    pub fn coll_elem_at(&self, id: ObjectId, idx: usize) -> Option<u32> {
        self.coll(id).and_then(|c| if idx < c.len() { Some(c.elems.get(idx).copied().unwrap_or(0)) } else { None })
    }

    #[inline(always)]
    pub fn coll_kind_len(&self, id: ObjectId) -> Option<(CollKind, usize)> {
        self.coll(id).map(|c| (c.kind(), c.len()))
    }

    #[inline(always)]
    pub fn coll_len_elem(&self, id: ObjectId, idx: usize) -> Option<(usize, u32)> {
        self.coll(id).map(|c| (c.len(), c.elems.get(idx).copied().unwrap_or(0)))
    }

    pub fn coll_elems(&self, id: ObjectId) -> Option<Vec<u32>> {
        self.coll(id).map(|c| c.elems.clone())
    }

    pub fn map_entries(&self, id: ObjectId) -> Vec<(u32, u32)> {
        match self.coll(id) {
            Some(coll) => coll.keys.iter().copied().zip(coll.vals.iter().copied()).collect(),
            None => Vec::new(),
        }
    }

    pub fn coll_replace(&mut self, id: ObjectId, elems: &[u32]) {
        if let Some(coll) = self.ensure_coll(id, CollKind::List) {
            if coll.elems.as_slice() != elems {
                coll.bump_version();
                coll.elems.clear();
                coll.elems.extend_from_slice(elems);
                coll.entry_hashes.clear();
                coll.hashes_dirty = false;
                coll.buckets.clear();
            }
        }
    }

    pub fn alloc_list(&mut self, class_name: &str, elems: &[u32]) -> ObjectId {
        let mut fields = InstanceFields::default();
        fields.coll = Some(Box::new(CollState { kind: CollKind::List, elems: elems.to_vec(), ..CollState::default() }));
        self.alloc(DalvikObject::Instance { class_name: intern_class_name(class_name), fields })
    }



    pub fn alloc_string(&mut self, s: &str) -> ObjectId {
        let meta = Self::string_meta_value(s);
        let id = self.alloc_with_class_id(DalvikObject::String(s.to_string()), string_class_id());
        if id != 0 {
            self.string_meta[id as usize] = Self::pack_string_meta(meta);
        }

        id
    }

    pub fn alloc_string_owned(&mut self, s: String) -> ObjectId {
        let meta = Self::string_meta_value(&s);
        let id = self.alloc_with_class_id(DalvikObject::String(s), string_class_id());
        if id != 0 {
            self.string_meta[id as usize] = Self::pack_string_meta(meta);
        }

        id
    }

    pub fn alloc_string_clone(&mut self, src_id: ObjectId) -> Option<ObjectId> {
        let text = match self.get(src_id) {
            Some(DalvikObject::String(s)) => s.clone(),
            _ => return None,
        };

        let packed = self.string_meta.get(src_id as usize).copied().unwrap_or(0);
        let id = self.alloc_with_class_id(DalvikObject::String(text), string_class_id());
        if id != 0 {
            self.string_meta[id as usize] = if packed != 0 {
                packed
            } else {
                let meta = match self.get(id) {
                    Some(DalvikObject::String(s)) => Self::string_meta_value(s),
                    _ => (0, 0, true, true),
                };
                Self::pack_string_meta(meta)
            };
        }

        Some(id)
    }

    fn string_meta_value(s: &str) -> (u32, i32, bool, bool) {
        let bytes = s.as_bytes();
        let mut or_acc = 0u8;
        let mut hash = 0i32;
        let mut chunks = bytes.chunks_exact(4);

        for chunk in &mut chunks {
            or_acc |= chunk[0] | chunk[1] | chunk[2] | chunk[3];
            hash = hash.wrapping_mul(923521).wrapping_add((chunk[0] as i32).wrapping_mul(29791)).wrapping_add((chunk[1] as i32).wrapping_mul(961)).wrapping_add((chunk[2] as i32).wrapping_mul(31)).wrapping_add(chunk[3] as i32);
        }

        for &byte in chunks.remainder() {
            or_acc |= byte;
            hash = hash.wrapping_mul(31).wrapping_add(byte as i32);
        }

        if or_acc < 128 {
            return (bytes.len() as u32, hash, true, true);
        }

        let mut len = 0u32;
        let mut hash = 0i32;
        for unit in s.encode_utf16() {
            len += 1;
            hash = hash.wrapping_mul(31).wrapping_add(unit as i32);
        }

        (len, hash, false, true)
    }

    // Packed per heap slot: hash in the high word, then length in
    // 30 bits, ascii and hash-valid bits. Zero means no cached meta;
    // a length that does not fit simply stays uncached and every
    // reader recomputes, so packing never changes observable values.
    #[inline(always)]
    fn pack_string_meta(meta: (u32, i32, bool, bool)) -> u64 {
        if meta.0 >= (1 << 30) {
            return 0;
        }

        ((meta.1 as u32 as u64) << 32) | ((meta.0 as u64) << 2) | ((meta.2 as u64) << 1) | (meta.3 as u64)
    }

    #[inline(always)]
    fn unpack_string_meta(packed: u64) -> Option<(u32, i32, bool, bool)> {
        if packed == 0 {
            return None;
        }

        Some((((packed >> 2) & ((1 << 30) - 1)) as u32, (packed >> 32) as u32 as i32, packed & 2 != 0, packed & 1 != 0))
    }

    #[inline(always)]
    fn string_meta_slot(&self, id: ObjectId) -> Option<(u32, i32, bool, bool)> {
        self.string_meta.get(id as usize).copied().and_then(Self::unpack_string_meta)
    }

    #[inline(always)]
    fn restore_builder_meta(&mut self, id: ObjectId, meta: Option<(u32, i32, bool, bool)>, add_len: u32, add_ascii: bool) {
        if let Some(meta) = meta {
            if let Some(slot) = self.string_meta.get_mut(id as usize) {
                *slot = Self::pack_string_meta((meta.0 + add_len, 0, meta.2 && add_ascii, false));
            }
        }
    }

    pub fn append_str_to_string(&mut self, dst_id: ObjectId, text: &str) -> bool {
        let meta = self.string_meta_slot(dst_id);
        let (add_len, add_ascii) = if meta.is_some() {
            if text.is_ascii() { (text.len() as u32, true) } else { (text.encode_utf16().count() as u32, false) }
        } else {
            (0, true)
        };

        if let Some(DalvikObject::String(s)) = self.get_mut(dst_id) {
            s.push_str(text);
            self.restore_builder_meta(dst_id, meta, add_len, add_ascii);
            true
        } else {
            false
        }
    }

    pub fn append_to_string(&mut self, dst_id: ObjectId, src_id: ObjectId) -> bool {
        if dst_id == 0 {
            return false;
        }

        let mut resolved_src = src_id;
        let direct_src = matches!(self.get(src_id), Some(DalvikObject::String(_)));
        for _ in 0..if direct_src { 0 } else { 32 } {
            match self.get(resolved_src) {
                Some(DalvikObject::Instance { fields, .. }) if self.class_id(resolved_src) == string_class_id() => {
                    let vid = fields.get(FIELD_VALUE).copied().unwrap_or(0);
                    if vid == 0 || vid == resolved_src {
                        break;
                    }

                    resolved_src = vid;
                }

                _ => break,
            }
        }

        if resolved_src == dst_id {
            let meta = self.string_meta_slot(dst_id);
            if let Some(DalvikObject::String(s)) = self.get_mut(dst_id) {
                let copy = s.clone();
                s.push_str(&copy);
                if let Some(meta) = meta {
                    self.restore_builder_meta(dst_id, Some(meta), meta.0, meta.2);
                }
                return true;
            }

            return false;
        }

        let meta = self.string_meta_slot(dst_id);
        let src_meta = if meta.is_some() { self.string_meta_slot(resolved_src) } else { None };
        let src = match self.get_string(src_id) {
            Some(s) => s as *const str,
            None => return false,
        };

        let (add_len, add_ascii) = match (meta, src_meta) {
            (Some(_), Some(src_meta)) => (src_meta.0, src_meta.2),
            (Some(_), None) => {
                // SAFETY: src points into a different heap string object than dst (self-append is handled above), no code runs between capturing it and this read, and growing dst cannot move src's allocation.
                let text = unsafe { &*src };
                if text.is_ascii() { (text.len() as u32, true) } else { (text.encode_utf16().count() as u32, false) }
            }

            _ => (0, true),
        };

        if let Some(DalvikObject::String(s)) = self.get_mut(dst_id) {
            // SAFETY: src points into a different heap string object than dst (self-append is handled above), no code runs between capturing it and this read, and growing dst cannot move src's allocation.
            s.push_str(unsafe { &*src });
            self.restore_builder_meta(dst_id, meta, add_len, add_ascii);
            true
        } else {
            false
        }
    }

    pub fn push_to_string(&mut self, dst_id: ObjectId, ch: char) -> bool {
        let meta = self.string_meta_slot(dst_id);
        if let Some(DalvikObject::String(s)) = self.get_mut(dst_id) {
            s.push(ch);
            self.restore_builder_meta(dst_id, meta, ch.len_utf16() as u32, ch.is_ascii());
            true
        } else {
            false
        }
    }

    pub fn alloc_enum(&mut self, class_name: &str, name: &str, ordinal: u32) -> ObjectId {
        let name_id = self.alloc_string(name);
        let mut fields = crate::hash::InternalMap::default();
        fields.insert(FIELD_NAME.to_string(), name_id);
        fields.insert(FIELD_ORDINAL.to_string(), ordinal);
        self.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name(&class_name),
            fields: fields.into(),
        })
    }

    #[inline(always)]
    pub fn get(&self, id: ObjectId) -> Option<&DalvikObject> {
        if id == 0 {
            None
        } else {
            self.objects.get(id as usize).and_then(|o| o.as_ref())
        }
    }

    #[inline(always)]
    pub fn get_mut(&mut self, id: ObjectId) -> Option<&mut DalvikObject> {
        if id == 0 {
            return None;
        }

        let obj = self.objects.get_mut(id as usize).and_then(|o| o.as_mut())?;
        if matches!(obj, DalvikObject::String(_)) {
            if let Some(meta) = self.string_meta.get_mut(id as usize) {
                *meta = 0;
            }
        }
        Some(obj)
    }

    #[inline(always)]
    pub fn get_array_data(&self, id: ObjectId) -> Option<&ArrayData> {
        match self.get(id) {
            Some(DalvikObject::Array { data, .. }) => Some(data),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn get_array_data_mut(&mut self, id: ObjectId) -> Option<&mut ArrayData> {
        if id == 0 {
            return None;
        }

        match self.objects.get_mut(id as usize).and_then(|o| o.as_mut()) {
            Some(DalvikObject::Array { data, .. }) => Some(data),
            _ => None,
        }
    }

    #[inline(always)]
    pub fn string_len_cached(&self, id: ObjectId) -> Option<u32> {
        self.string_meta_slot(id).map(|meta| meta.0)
    }

    pub fn string_ascii_cached(&self, id: ObjectId) -> Option<bool> {
        self.string_meta_slot(id).map(|meta| meta.2)
    }

    #[inline(always)]
    pub fn string_len_ascii_cached(&self, id: ObjectId) -> Option<(u32, bool)> {
        self.string_meta_slot(id).map(|meta| (meta.0, meta.2))
    }

    #[inline(always)]
    pub fn string_len_hash_cached(&self, id: ObjectId) -> Option<(u32, Option<i32>)> {
        self.string_meta_slot(id).map(|meta| (meta.0, if meta.3 { Some(meta.1) } else { None }))
    }

    #[inline(always)]
    pub fn string_hash_cached(&self, id: ObjectId) -> Option<i32> {
        self.string_meta_slot(id).filter(|meta| meta.3).map(|meta| meta.1)
    }

    pub fn string_len_ascii(&mut self, id: ObjectId) -> Option<(u32, bool)> {
        if let Some(meta) = self.string_meta_slot(id) {
            return Some((meta.0, meta.2));
        }

        let (len, ascii) = match self.get(id) {
            Some(DalvikObject::String(s)) => {
                if s.is_ascii() { (s.len() as u32, true) } else { (s.encode_utf16().count() as u32, false) }
            }
            Some(DalvikObject::Instance { .. }) if self.class_id(id) == string_class_id() => {
                let text = self.get_string(id)?;
                if text.is_ascii() { (text.len() as u32, true) } else { (text.encode_utf16().count() as u32, false) }
            }

            _ => return None,
        };

        if let Some(slot) = self.string_meta.get_mut(id as usize) {
            *slot = Self::pack_string_meta((len, 0, ascii, false));
        }
        Some((len, ascii))
    }

    pub fn string_meta(&mut self, id: ObjectId) -> Option<(u32, i32, bool)> {
        if let Some(meta) = self.string_meta_slot(id) {
            if meta.3 {
                return Some((meta.0, meta.1, meta.2));
            }
        }

        let (len, ascii) = self.string_len_ascii(id)?;
        let s = self.get_string(id)?;
        let hash = java_string_hash(s);

        if let Some(slot) = self.string_meta.get_mut(id as usize) {
            *slot = Self::pack_string_meta((len, hash, ascii, true));
        }
        Some((len, hash, ascii))
    }

    #[inline(always)]
    pub fn get_string(&self, id: ObjectId) -> Option<&str> {
        match self.get(id) {
            Some(DalvikObject::String(s)) => Some(s.as_str()),
            Some(DalvikObject::Instance { .. }) if self.class_id(id) == string_class_id() => {
                self.get_string_value(id)
            }
            _ => None,
        }
    }

    #[cold]
    fn get_string_value(&self, id: ObjectId) -> Option<&str> {
        let mut current = id;
        for _ in 0..32 {
            match self.get(current) {
                Some(DalvikObject::String(s)) => return Some(s.as_str()),
                Some(DalvikObject::Instance { fields, .. }) if self.class_id(current) == string_class_id() => {
                    let vid = fields.get(FIELD_VALUE).copied().unwrap_or(0);
                    if vid == 0 || vid == current {
                        return None;
                    }

                    current = vid;
                }

                _ => return None,
            }
        }

        None
    }
}

pub struct CallFrame<'a> {
    pub(crate) registers: crate::threading::RegSlice,
    pub(crate) pc: usize,
    pub(crate) class_name: &'a str,
    pub(crate) method_name: &'a str,
    pub(crate) proto: &'a ProtoId,
    pub(crate) code: &'a CodeItem,
}

impl<'a> CallFrame<'a> {
    #[inline(always)]
    pub fn new(
        class_name: &'a str,
        method_name: &'a str,
        proto: &'a ProtoId,
        code: &'a CodeItem,
        registers: crate::threading::RegSlice,
    ) -> Self {
        Self {
            registers,
            pc: 0,
            class_name,
            method_name,
            proto,
            code,
        }
    }

    pub fn class_name(&self) -> &'a str {
        self.class_name
    }

    pub fn method_name(&self) -> &'a str {
        self.method_name
    }

    pub fn pc(&self) -> usize {
        self.pc
    }

    // Register allocation is padded past the highest register operand in
    // the predecoded code, so operand registers are always in bounds.
    #[inline(always)]
    pub(crate) fn get_reg(&self, reg: impl Into<u32>) -> u32 {
        self.registers.get_reg(reg.into() as usize)
    }

    #[inline(always)]
    pub(crate) fn set_reg(&mut self, reg: impl Into<u32>, val: u32) {
        self.registers.set_reg(reg.into() as usize, val);
    }

    #[inline(always)]
    pub(crate) fn get_wide(&self, reg: impl Into<u32>) -> u64 {
self.registers.get_wide(reg.into() as usize)
    }

    #[inline(always)]
    pub(crate) fn set_wide(&mut self, reg: impl Into<u32>, val: u64) {
self.registers.set_wide(reg.into() as usize, val);
    }
}

#[derive(Debug, Clone, Default)]
pub struct VerboseFlags {
    pub class: bool,
}

#[derive(Clone, Copy)]
pub struct FrameInfo {
    pub(crate) class_ptr: *const u8,
    pub(crate) method_ptr: *const u8,
    pub(crate) debug_info_off: u32,
    pub(crate) class_len: u16,
    pub(crate) method_len: u16,
}

impl FrameInfo {
    #[inline(always)]
    pub(crate) fn new(class_name: &str, method_name: &str, debug_info_off: u32) -> Self {
        Self { class_ptr: class_name.as_ptr(), method_ptr: method_name.as_ptr(), debug_info_off, class_len: Self::name_len(class_name), method_len: Self::name_len(method_name) }
    }

    #[inline(always)]
    fn name_len(name: &str) -> u16 {
        if name.len() <= u16::MAX as usize {
            name.len() as u16
        } else {
            Self::truncated_name_len(name)
        }
    }

    #[cold]
    fn truncated_name_len(name: &str) -> u16 {
        let mut len = u16::MAX as usize;
        while !name.is_char_boundary(len) {
            len -= 1;
        }
        len as u16
    }

    #[inline(always)]
    pub fn class_name(&self) -> &str {
        // SAFETY: ptr/len were taken from a live &str truncated on a char boundary in FrameInfo::new, and the caller keeps the backing name alive for the whole activation.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.class_ptr, self.class_len as usize)) }
    }

    #[inline(always)]
    pub fn method_name(&self) -> &str {
        // SAFETY: ptr/len were taken from a live &str truncated on a char boundary in FrameInfo::new, and the caller keeps the backing name alive for the whole activation.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts(self.method_ptr, self.method_len as usize)) }
    }
}

#[derive(Clone, Copy, Default)]
struct SyncMethodEntry {
    class_name: &'static str,
    method_name: &'static str,
    debug_info_off: u32,
    kind: u8,
    this_reg: u16,
    class_object: ObjectId,
}

#[derive(Clone, Copy)]
pub struct CallStackFrame {
    pub(crate) info: *const FrameInfo,
    pub(crate) reg_ptr: usize,
    pub(crate) pc: u32,
    pub(crate) reg_len: u32,
    pub(crate) sync_monitor: u32,
}

const _: () = assert!(std::mem::size_of::<CallStackFrame>() == 32);

impl CallStackFrame {
    #[inline(always)]
    pub fn class_name(&self) -> &str {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame; its ptr/len were taken from a live &str truncated on a char boundary, and the backing name outlives the frame.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts((*self.info).class_ptr, (*self.info).class_len as usize)) }
    }

    #[inline(always)]
    pub fn method_name(&self) -> &str {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame; its ptr/len were taken from a live &str truncated on a char boundary, and the backing name outlives the frame.
        unsafe { std::str::from_utf8_unchecked(std::slice::from_raw_parts((*self.info).method_ptr, (*self.info).method_len as usize)) }
    }

    #[inline(always)]
    pub fn debug_info_off(&self) -> u32 {
        // SAFETY: info points to a FrameInfo owned by the executing method activation, which outlives this frame.
        unsafe { (*self.info).debug_info_off }
    }
}

#[derive(Clone, Debug)]
pub struct StackFrameInfo {
    pub class_name: String,
    pub method_name: String,
    pub pc: usize,
    pub debug_info_off: u32,
}

impl CollState {
    #[inline(always)]
    fn map_hash_key(&self, vm: &mut Vm, key: u32) -> u32 {
        if self.is_identity {
            (key as u64).wrapping_mul(0x9E3779B9) as u32
        } else {
            vm.key_hash(key)
        }
    }

    #[inline(always)]
    fn map_keys_equal(&self, vm: &mut Vm, k1: u32, k2: u32) -> bool {
        if self.is_identity {
            k1 == k2
        } else {
            vm.key_equals(k1, k2)
        }
    }

    fn map_compare_keys(&self, vm: &mut Vm, a: u32, b: u32) -> i32 {
        if self.enum_keys {
            let ord_of = |id: u32| -> i32 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(FIELD_ORDINAL).copied().unwrap_or(0) as i32,
                    _ => 0,
                }
            };

            return ord_of(a).cmp(&ord_of(b)) as i32 * 1;
        }

        vm.key_compare(self.comparator, a, b)
    }

    fn map_sorted_search(&self, vm: &mut Vm, key: u32) -> Result<usize, usize> {
        let mut lo = 0usize;
        let mut hi = self.keys.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let ord = self.map_compare_keys(vm, self.keys[mid], key);
            if ord == 0 {
                return Ok(mid);
            }
            if ord < 0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        Err(lo)
    }

    fn map_sorted_index(&self, vm: &mut Vm, key: u32) -> Option<usize> {
        self.map_sorted_search(vm, key).ok()
    }

    pub fn map_get_index(&self, vm: &mut Vm, key: u32) -> Option<usize> {
        if self.sorted {
            return self.map_sorted_index(vm, key);
        }

        if Self::expensive_coll_key(vm, key) {
            if let Some(idx) = self.keys.iter().position(|&k| k == key) {
                return Some(idx);
            }
        }

        let hash = self.map_hash_key(vm, key);
        self.map_get_index_hashed(vm, key, hash)
    }

    fn map_get_index_hashed(&self, vm: &mut Vm, key: u32, hash: u32) -> Option<usize> {
        if self.buckets.is_empty() {
            for (idx, &entry_hash) in self.entry_hashes.iter().enumerate() {
                if entry_hash == hash {
                    if let Some(&k) = self.keys.get(idx) {
                        if self.map_keys_equal(vm, k, key) {
                            return Some(idx);
                        }
                    }
                }
            }

            return None;
        }

        if let Some(bucket) = self.buckets.get(&hash) {
            let (first, rest) = match bucket {
                Bucket::Empty => return None,
                Bucket::One(idx) => (*idx, &[][..]),
                Bucket::Many(idxs) => (idxs[0], &idxs[1..]),
            };

            for idx in std::iter::once(first).chain(rest.iter().copied()) {
                if let Some(&k) = self.keys.get(idx) {
                    if self.map_keys_equal(vm, k, key) {
                        return Some(idx);
                    }
                }
            }
        }

        None
    }


    pub fn map_find_index(&mut self, vm: &mut Vm, key: u32) -> Option<usize> {
        if self.sorted {
            return self.map_sorted_index(vm, key);
        }

        self.map_get_index(vm, key)
    }

    fn map_insert_new(&mut self, vm: &mut Vm, key: u32, val: u32) -> usize {
        let hash = self.map_hash_key(vm, key);
        self.map_insert_new_hashed(vm, key, val, hash)
    }

    fn map_insert_new_hashed(&mut self, vm: &mut Vm, key: u32, val: u32, hash: u32) -> usize {
        self.bump_version();
        if self.sorted {
            let old_len = self.keys.len();
            let synced = self.hashes_synced(old_len);
            let pos = self.map_sorted_search(vm, key).unwrap_or_else(|pos| pos);
            self.keys.insert(pos, key);
            self.vals.insert(pos, val);
            if synced {
                self.entry_hashes.insert(pos, hash);
            } else {
                self.invalidate_hashes_from(pos, old_len);
            }

            return pos;
        }

        let idx = self.keys.len();
        let synced = self.hashes_synced(idx);
        self.keys.push(key);
        self.vals.push(val);
        if synced {
            self.bucket_push(hash, idx);
            self.entry_hashes.push(hash);
        } else if !self.hashes_dirty {
            self.entry_hashes.clear();
        }

        idx
    }

    pub fn map_put_state(&mut self, vm: &mut Vm, key: u32, val: u32) -> (Option<u32>, usize) {
        if self.sorted {
            return match self.map_sorted_index(vm, key) {
                Some(idx) => {
                    let old = self.vals[idx];
                    if old != val {
                        self.bump_version();
                        self.vals[idx] = val;
                    }
                    (Some(old), idx)
                }

                None => (None, self.map_insert_new(vm, key, val)),
            };
        }

        if Self::expensive_coll_key(vm, key) {
            if let Some(idx) = self.keys.iter().position(|&k| k == key) {
                let old = self.vals[idx];
                if old != val {
                    self.bump_version();
                    self.vals[idx] = val;
                }
                return (Some(old), idx);
            }
        }

        let hash = self.map_hash_key(vm, key);
        match self.map_get_index_hashed(vm, key, hash) {
            Some(idx) => {
                let old = self.vals[idx];
                if old != val {
                    self.bump_version();
                    self.vals[idx] = val;
                }
                (Some(old), idx)
            }

            None => (None, self.map_insert_new_hashed(vm, key, val, hash)),
        }
    }


    pub fn map_put_if_absent_state(&mut self, vm: &mut Vm, key: u32, val: u32) -> (Option<u32>, Option<usize>) {
        if self.sorted {
            return match self.map_sorted_index(vm, key) {
                Some(idx) => (Some(self.vals[idx]), None),
                None => (None, Some(self.map_insert_new(vm, key, val))),
            };
        }

        let hash = self.map_hash_key(vm, key);
        match self.map_get_index_hashed(vm, key, hash) {
            Some(idx) => (Some(self.vals[idx]), None),
            None => (None, Some(self.map_insert_new_hashed(vm, key, val, hash))),
        }
    }

    pub fn map_remove_at(&mut self, idx: usize) -> u32 {
        self.bump_version();
        let old_val = self.vals[idx];
        let old_len = self.keys.len();
        if !self.hashes_synced(old_len) {
            self.keys.swap_remove(idx);
            self.vals.swap_remove(idx);
            self.invalidate_hashes_from(idx, old_len);
            return old_val;
        }

        let old_hash = self.entry_hashes[idx];
        self.bucket_remove(old_hash, idx);
        let last_idx = old_len - 1;
        if idx < last_idx {
            let moved_hash = self.entry_hashes[last_idx];
            if let Some(b) = self.buckets.get_mut(&moved_hash) {
                b.replace(last_idx, idx);
            }
        }

        self.keys.swap_remove(idx);
        self.vals.swap_remove(idx);
        self.entry_hashes.swap_remove(idx);

        old_val
    }

    pub fn map_remove_state(&mut self, vm: &mut Vm, key: u32) -> (Option<u32>, Option<usize>) {
        let result = if let Some(idx) = self.map_find_index(vm, key) {
            if self.sorted {
                self.bump_version();
                let old_val = self.vals[idx];
                let old_len = self.keys.len();
                let synced = self.hashes_synced(old_len);
                self.keys.remove(idx);
                self.vals.remove(idx);
                if synced {
                    self.entry_hashes.remove(idx);
                } else {
                    self.invalidate_hashes_from(idx, old_len);
                }

                return (Some(old_val), Some(idx));
            }

            (Some(self.map_remove_at(idx)), Some(idx))
        } else {
            (None, None)
        };

        result
    }

    pub fn map_clear_state(&mut self) {
        self.bump_version();
        self.keys.clear();
        self.vals.clear();
        self.buckets.clear();
        self.entry_hashes.clear();
        self.hashes_dirty = false;
    }
}

impl CollState {
    fn expensive_coll_key(vm: &Vm, id: u32) -> bool {
        vm.heap.coll(id).map_or(false, |coll| coll.len() > 1024)
    }

    #[inline(always)]
    fn set_hash_elem(&self, vm: &mut Vm, elem: u32) -> u32 {
        if self.is_identity {
            (elem as u64).wrapping_mul(0x9E3779B9) as u32
        } else {
            vm.key_hash(elem)
        }
    }

    #[inline(always)]
    fn set_elems_equal(&self, vm: &mut Vm, a: u32, b: u32) -> bool {
        if self.is_identity {
            a == b
        } else {
            vm.key_equals(a, b)
        }
    }

    fn set_compare_elems(&self, vm: &mut Vm, a: u32, b: u32) -> i32 {
        if self.enum_keys {
            let ord_of = |id: u32| -> i32 {
                match vm.heap.get(id) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.get(FIELD_ORDINAL).copied().unwrap_or(0) as i32,
                    _ => 0,
                }
            };

            return match ord_of(a).cmp(&ord_of(b)) {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
        }

        vm.key_compare(self.comparator, a, b)
    }

    fn set_sorted_search(&self, vm: &mut Vm, elem: u32) -> Result<usize, usize> {
        let mut lo = 0usize;
        let mut hi = self.elems.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let ord = self.set_compare_elems(vm, self.elems[mid], elem);
            if ord == 0 {
                return Ok(mid);
            }
            if ord < 0 {
                lo = mid + 1;
            } else {
                hi = mid;
            }
        }

        Err(lo)
    }

    fn set_sorted_index(&self, vm: &mut Vm, elem: u32) -> Option<usize> {
        self.set_sorted_search(vm, elem).ok()
    }

    pub fn set_get_index(&self, vm: &mut Vm, elem: u32) -> Option<usize> {
        if self.sorted {
            return self.set_sorted_index(vm, elem);
        }

        if Self::expensive_coll_key(vm, elem) {
            if let Some(idx) = self.elems.iter().position(|&item| item == elem) {
                return Some(idx);
            }
        }

        let hash = self.set_hash_elem(vm, elem);
        self.set_get_index_hashed(vm, elem, hash)
    }

    fn set_get_index_hashed(&self, vm: &mut Vm, elem: u32, hash: u32) -> Option<usize> {
        if self.buckets.is_empty() {
            for (idx, &entry_hash) in self.entry_hashes.iter().enumerate() {
                if entry_hash == hash {
                    if let Some(&item) = self.elems.get(idx) {
                        if self.set_elems_equal(vm, item, elem) {
                            return Some(idx);
                        }
                    }
                }
            }

            return None;
        }

        if let Some(bucket) = self.buckets.get(&hash) {
            let (first, rest) = match bucket {
                Bucket::Empty => return None,
                Bucket::One(idx) => (*idx, &[][..]),
                Bucket::Many(idxs) => (idxs[0], &idxs[1..]),
            };

            for idx in std::iter::once(first).chain(rest.iter().copied()) {
                if let Some(&item) = self.elems.get(idx) {
                    if self.set_elems_equal(vm, item, elem) {
                        return Some(idx);
                    }
                }
            }
        }

        None
    }


    pub fn set_find_index(&mut self, vm: &mut Vm, elem: u32) -> Option<usize> {
        if self.sorted {
            return self.set_sorted_index(vm, elem);
        }

        self.set_get_index(vm, elem)
    }

    fn set_insert_new(&mut self, vm: &mut Vm, elem: u32) -> usize {
        let hash = self.set_hash_elem(vm, elem);
        self.set_insert_new_hashed(vm, elem, hash)
    }

    fn set_insert_new_hashed(&mut self, vm: &mut Vm, elem: u32, hash: u32) -> usize {
        self.bump_version();
        if self.sorted {
            let old_len = self.elems.len();
            let synced = self.hashes_synced(old_len);
            let pos = self.set_sorted_search(vm, elem).unwrap_or_else(|pos| pos);
            self.elems.insert(pos, elem);
            if synced {
                self.entry_hashes.insert(pos, hash);
            } else {
                self.invalidate_hashes_from(pos, old_len);
            }

            return pos;
        }

        let idx = self.elems.len();
        let synced = self.hashes_synced(idx);
        self.elems.push(elem);
        if synced {
            self.bucket_push(hash, idx);
            self.entry_hashes.push(hash);
        } else if !self.hashes_dirty {
            self.entry_hashes.clear();
        }

        idx
    }

    pub fn set_add_state(&mut self, vm: &mut Vm, elem: u32) -> (bool, usize) {
        if self.sorted {
            return match self.set_sorted_index(vm, elem) {
                Some(idx) => (false, idx),
                None => (true, self.set_insert_new(vm, elem)),
            };
        }

        if Self::expensive_coll_key(vm, elem) {
            if let Some(idx) = self.elems.iter().position(|&item| item == elem) {
                return (false, idx);
            }
        }

        let hash = self.set_hash_elem(vm, elem);
        match self.set_get_index_hashed(vm, elem, hash) {
            Some(idx) => (false, idx),
            None => (true, self.set_insert_new_hashed(vm, elem, hash)),
        }
    }

    pub fn set_extend_exact_state(&mut self, vm: &mut Vm, elems: &[u32]) {
        for &elem in elems {
            if self.sorted {
                if self.set_sorted_index(vm, elem).is_none() {
                    self.set_insert_new(vm, elem);
                }
            } else {
                self.bump_version();
                let idx = self.elems.len();
                let synced = self.hashes_synced(idx);
                let hash = self.set_hash_elem(vm, elem);
                self.elems.push(elem);
                if synced {
                    self.bucket_push(hash, idx);
                    self.entry_hashes.push(hash);
                } else if !self.hashes_dirty {
                    self.entry_hashes.clear();
                }
            }
        }
    }

    pub fn set_remove_at(&mut self, idx: usize) {
        self.bump_version();
        let old_len = self.elems.len();
        if !self.hashes_synced(old_len) {
            self.elems.swap_remove(idx);
            self.invalidate_hashes_from(idx, old_len);
            return;
        }

        let old_hash = self.entry_hashes[idx];
        self.bucket_remove(old_hash, idx);
        let last_idx = old_len - 1;
        if idx < last_idx {
            let moved_hash = self.entry_hashes[last_idx];
            if let Some(b) = self.buckets.get_mut(&moved_hash) {
                b.replace(last_idx, idx);
            }
        }

        self.elems.swap_remove(idx);
        self.entry_hashes.swap_remove(idx);
    }

    pub fn set_remove_state(&mut self, vm: &mut Vm, elem: u32) -> (bool, Option<usize>) {
        let result = if let Some(idx) = self.set_find_index(vm, elem) {
            if self.sorted {
                self.bump_version();
                let old_len = self.elems.len();
                let synced = self.hashes_synced(old_len);
                self.elems.remove(idx);
                if synced {
                    self.entry_hashes.remove(idx);
                } else {
                    self.invalidate_hashes_from(idx, old_len);
                }
                return (true, Some(idx));
            }

            self.set_remove_at(idx);
            (true, Some(idx))
        } else {
            (false, None)
        };

        result
    }

    pub fn set_clear_state(&mut self) {
        self.bump_version();
        self.elems.clear();
        self.buckets.clear();
        self.entry_hashes.clear();
        self.hashes_dirty = false;
    }
}

#[derive(Debug, Clone)]
pub struct ZipEntryMeta {
    pub(crate) local_offset: u64,
    pub(crate) method: u16,
    pub(crate) comp_size: u64,
    pub(crate) size: u64,
    pub(crate) mod_time_ms: i64,
}

#[derive(Debug, Clone, Default)]
pub struct ZipDir {
    pub(crate) order: Vec<String>,
    pub(crate) entries: InternalMap<String, ZipEntryMeta>,
}

impl ZipEntryMeta {
    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn comp_size(&self) -> u64 {
        self.comp_size
    }

    pub fn method(&self) -> u16 {
        self.method
    }

    pub fn local_offset(&self) -> u64 {
        self.local_offset
    }

    pub fn mod_time_ms(&self) -> i64 {
        self.mod_time_ms
    }
}

impl ZipDir {
    pub fn order(&self) -> &[String] {
        &self.order
    }

    pub fn entries(&self) -> &InternalMap<String, ZipEntryMeta> {
        &self.entries
    }
}

// ZIP stores entry timestamps as DOS date/time in local time with
// two-second resolution. Convert through the local timezone the way
// java.util.zip.ZipEntry.getTime does; an unset or invalid DOS stamp
// is -1, matching the Java unset value.
fn dos_datetime_to_epoch_ms(dos_date: u16, dos_time: u16) -> i64 {
    use chrono::TimeZone as _;

    let day = (dos_date & 0x1f) as u32;
    let month = ((dos_date >> 5) & 0x0f) as u32;
    let year = ((dos_date >> 9) & 0x7f) as i32 + 1980;
    let second = ((dos_time & 0x1f) as u32) * 2;
    let minute = ((dos_time >> 5) & 0x3f) as u32;
    let hour = ((dos_time >> 11) & 0x1f) as u32;
    let Some(naive) = chrono::NaiveDate::from_ymd_opt(year, month, day).and_then(|date| date.and_hms_opt(hour, minute, second)) else {
        return -1;
    };

    chrono::Local.from_local_datetime(&naive).earliest().map(|dt| dt.timestamp_millis()).unwrap_or(-1)
}

pub fn parse_zip_dir(bytes: &[u8]) -> Option<ZipDir> {
    let len = bytes.len();
    if len < 22 {
        return None;
    }

    let rd16 = |b: &[u8], o: usize| u16::from_le_bytes([b[o], b[o + 1]]);
    let rd32 = |b: &[u8], o: usize| u32::from_le_bytes([b[o], b[o + 1], b[o + 2], b[o + 3]]);
    let rd64 = |b: &[u8], o: usize| u64::from_le_bytes(b[o..o + 8].try_into().unwrap());
    let tail_start = len.saturating_sub(65557);
    let mut eocd = None;
    let mut i = len - 22;

    loop {
        if bytes[i..i + 4] == [0x50, 0x4b, 0x05, 0x06] {
            eocd = Some(i);
            break;
        }
        if i <= tail_start {
            break;
        }

        i -= 1;
    }

    let eocd = eocd?;
    let mut total = rd16(bytes, eocd + 10) as u64;
    let mut cd_offset = rd32(bytes, eocd + 16) as u64;
    if total == 0xFFFF || cd_offset == 0xFFFF_FFFF {
        if eocd < 20 {
            return None;
        }

        let loc = eocd - 20;
        if bytes[loc..loc + 4] != [0x50, 0x4b, 0x06, 0x07] {
            return None;
        }

        let z64 = rd64(bytes, loc + 8) as usize;
        if z64 + 56 > len || bytes[z64..z64 + 4] != [0x50, 0x4b, 0x06, 0x06] {
            return None;
        }

        total = rd64(bytes, z64 + 32);
        cd_offset = rd64(bytes, z64 + 48);
    }

    let mut dir = ZipDir::default();
    let mut p = cd_offset as usize;
    for _ in 0..total {
        if p + 46 > len || bytes[p..p + 4] != [0x50, 0x4b, 0x01, 0x02] {
            return None;
        }

        let flags = rd16(bytes, p + 8);
        if flags & 0x1 != 0 {
            return None;
        }

        let method = rd16(bytes, p + 10);
        let mod_time_ms = dos_datetime_to_epoch_ms(rd16(bytes, p + 14), rd16(bytes, p + 12));
        let mut comp_size = rd32(bytes, p + 20) as u64;
        let mut size = rd32(bytes, p + 24) as u64;
        let name_len = rd16(bytes, p + 28) as usize;
        let extra_len = rd16(bytes, p + 30) as usize;
        let comment_len = rd16(bytes, p + 32) as usize;
        let mut local_offset = rd32(bytes, p + 42) as u64;
        let name_start = p + 46;
        if name_start + name_len + extra_len + comment_len > len {
            return None;
        }

        let name = String::from_utf8_lossy(&bytes[name_start..name_start + name_len]).into_owned();
        if comp_size == 0xFFFF_FFFF || size == 0xFFFF_FFFF || local_offset == 0xFFFF_FFFF {
            let extra_start = name_start + name_len;
            let extra_end = extra_start + extra_len;
            let mut q = extra_start;
            let mut ok = false;

            while q + 4 <= extra_end {
                let tag = rd16(bytes, q);
                let sz = rd16(bytes, q + 2) as usize;
                if tag == 0x0001 {
                    let mut r = q + 4;
                    if size == 0xFFFF_FFFF {
                        size = rd64(bytes, r);
                        r += 8;
                    }
                    if comp_size == 0xFFFF_FFFF {
                        comp_size = rd64(bytes, r);
                        r += 8;
                    }
                    if local_offset == 0xFFFF_FFFF {
                        local_offset = rd64(bytes, r);
                    }
                    ok = true;
                    break;
                }

                q += 4 + sz;
            }

            if !ok {
                return None;
            }
        }

        dir.order.push(name.clone());
        dir.entries.insert(name, ZipEntryMeta { local_offset, method, comp_size, size, mod_time_ms });
        p = name_start + name_len + extra_len + comment_len;
    }

    Some(dir)
}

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

fn exec_reacquire() {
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
fn intern_hash(s: &str) -> u64 {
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

pub struct Vm {
    pub(crate) cache_tag: u64,
    pub(crate) field_epoch: u32,
    pub dex_files: Vec<Arc<DexFile>>,
    pub heap: Heap,
    pub static_fields: InternalMap<String, InternalMap<String, u64>>,
    pub(crate) static_slots: Vec<u64>,
    pub(crate) static_slot_ids: InternalMap<String, u32>,
    pub(crate) static_resolved_slots: InternalMap<u64, u32>,
    pub return_val: u64,
    pub caught_exception: Option<ObjectId>,
    pub stdout_buffer: Option<String>,
    pub max_stack_depth: usize,
    pub max_heap_bytes: usize,
    pub verbose: VerboseFlags,
    pub properties: HashMap<String, String>,
    pub(crate) initialized_classes: InternalSet<String>,
    pub(crate) class_initializing: InternalMap<String, u64>,
    pub(crate) class_init_failed: InternalSet<String>,
    pub(crate) initialized_cache: Box<[Option<&'static str>; 512]>,
    pub enum_values: HashMap<String, Vec<ObjectId>>,
    pub(crate) parallel_streams: InternalSet<ObjectId>,
    // Concurrent maps with a compute-family remapping callback in
    // flight, as (map id, owning guest thread). A mutating call on
    // the same map from the same thread is the recursive update the
    // JDK rejects with IllegalStateException.
    pub(crate) active_map_computes: Vec<(ObjectId, u64)>,
    pub call_stack: Vec<CallStackFrame>,
    pub(crate) has_synchronized_methods: bool,
    sync_method_cache: Vec<SyncMethodEntry>,
    pub(crate) exec_owner: u64,
    pub(crate) exec_states: InternalMap<u64, ExecState>,
    pub(crate) exception_traces: InternalMap<ObjectId, Vec<StackFrameInfo>>,
    pub(crate) method_cache: InternalMap<u64, Vec<(&'static str, &'static str, &'static str, Option<&'static str>, Option<bool>, ResolvedMethodTarget)>>,
    pub(crate) mega_cache: InternalMap<u64, (u64, &'static crate::opcode::CallsiteEntry)>,
    pub(crate) callback_cache: InternalMap<u64, Vec<CallbackEntry>>,
    pub(crate) callback_slots: Vec<Option<CallbackEntry>>,
    coll_meta_cache: InternalMap<(usize, usize), u8>,
    pub(crate) type_compat_cache: std::cell::RefCell<InternalMap<u64, Vec<(String, String, bool)>>>,
    pub(crate) receiver_belongs_cache: std::cell::RefCell<InternalMap<u64, Vec<(String, String, bool)>>>,
    pub open_files: InternalMap<u32, std::fs::File>,
    pub(crate) interned_strings: InternalMap<u64, ObjectId>,
    pub(crate) interned_overflow: InternalMap<String, ObjectId>,
    pub unimplemented_natives: InternalMap<String, UnimplementedNativeInfo>,
    pub(crate) class_field_layouts: InternalMap<String, InternalMap<String, u32>>,
    pub(crate) class_slot_names: InternalMap<String, Vec<&'static str>>,
    pub(crate) class_layouts: InternalMap<String, &'static FieldLayout>,
    pub(crate) class_instance_field_counts: InternalMap<String, usize>,
    pub(crate) key_override_cache: InternalMap<String, (bool, bool)>,
    pub(crate) key_override_by_id: Vec<Option<(bool, bool, u8)>>,
    pub(crate) dex_receiver_cache: std::cell::RefCell<InternalMap<(&'static str, &'static str), bool>>,
    pub zip_cache: InternalMap<String, SharedBytes>,
    pub(crate) zip_dirs: InternalMap<String, Option<Arc<ZipDir>>>,
    pub profiling: bool,
    pub report_unimplemented: bool,
    pub(crate) profiler: VmProfiler,
    pub(crate) monitors: InternalMap<ObjectId, (u64, u32)>,
    pub(crate) monitor_waiters: InternalMap<ObjectId, VecDeque<u64>>,
    pub(crate) wait_sets: InternalMap<ObjectId, VecDeque<Arc<crate::threading::Blocker>>>,
    pub(crate) reentrant_locks: InternalMap<ObjectId, ReentrantLockState>,
    pub(crate) condition_states: InternalMap<ObjectId, ConditionState>,
    pub(crate) thread_blockers: InternalMap<ObjectId, Arc<crate::threading::Blocker>>,
    pub(crate) weak_refs: Vec<ObjectId>,
    pub execution_budget: Option<u64>,
    pub(crate) budget_steps: u64,
    pub(crate) budget_exceeded: bool,
    pub exit_behavior: ExitBehavior,
    pub requested_exit_code: Option<i32>,
    pub pending_oom: bool,
    pub(crate) gc_suppress: usize,
    pub(crate) callback_gc_counter: u32,
    pub(crate) pinned_roots: Vec<ObjectId>,
    pub(crate) gc_mark_buf: Vec<bool>,
    pub(crate) gc_stack_buf: Vec<ObjectId>,
}

thread_local! { pub static DIAG_COUNTERS: [std::cell::Cell<u64>; 20] = [const { std::cell::Cell::new(0) }; 20]; }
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

#[derive(Debug, Clone)]
pub struct UnimplementedNativeInfo {
    pub class_name: String,
    pub method_name: String,
    pub signature: String,
    pub count: usize,
}

#[derive(Clone)]
pub enum ResolvedMethodTarget {
    Dex {
        dex: Arc<DexFile>,
        code: Arc<CodeItem>,
        proto: Arc<ProtoId>,
    },
    Native(&'static str),
    NotFound,
}

impl std::fmt::Debug for ResolvedMethodTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ResolvedMethodTarget::Dex { .. } => write!(f, "Dex"),
            ResolvedMethodTarget::Native(s) => write!(f, "Native({})", s),
            ResolvedMethodTarget::NotFound => write!(f, "NotFound"),
        }
    }
}

#[derive(Clone, Copy)]
pub struct BakedPre(pub(crate) *const crate::opcode::PredecodedCode);

// SAFETY: BakedPre points into PredecodedCode owned by an Arc<CodeItem> held
// alongside it in every target that carries one. The pointee is immutable
// except for atomic cache cells, and execution is serialized by the GIL.
unsafe impl Send for BakedPre {}
unsafe impl Sync for BakedPre {}

#[derive(Clone, Copy)]
pub struct CalleeLayout {
    pub(crate) reg_count: u32,
    pub(crate) ins_count: u32,
    pub(crate) start_reg: u32,
    pub(crate) alloc_count: u32,
}

impl CalleeLayout {
    pub fn compute(code: &CodeItem, pre: &crate::opcode::PredecodedCode) -> Self {
        let reg_count = code.registers_size as u32;
        let ins_count = code.ins_size as u32;
        Self {
            reg_count,
            ins_count,
            start_reg: reg_count.saturating_sub(ins_count),
            alloc_count: reg_count.max(pre.max_reg + 2),
        }
    }
}

pub struct DexTarget {
    pub(crate) dex: Arc<DexFile>,
    pub(crate) code: Arc<CodeItem>,
    pub(crate) proto: Arc<ProtoId>,
    pub(crate) pre: BakedPre,
    pub(crate) tiny: crate::opcode::TinyPlan,
    pub(crate) layout: CalleeLayout,
}

#[derive(Clone, Copy)]
pub enum InlineTarget {
    Dex(&'static DexTarget),
    Native(&'static NativeTarget),
}

const _: () = assert!(std::mem::size_of::<InlineTarget>() == 16);

pub const TARGET_DEX: u8 = 0;

pub const TARGET_NATIVE: u8 = 1;

impl InlineTarget {
    #[inline(always)]
    pub fn kind_payload(self) -> (u8, usize) {
        match self {
            InlineTarget::Dex(t) => (TARGET_DEX, t as *const DexTarget as usize),
            // NativeTarget is 8-aligned, so the low payload bits
            // carry the hit proof: exact body, receiver exact and
            // unproven. A hit reads them without loading proof.
            InlineTarget::Native(b) => (TARGET_NATIVE, b as *const NativeTarget as usize
                | if b.exact_body() { 1 } else { 0 }
                | if b.receiver_exact() { 2 } else { 0 }
                | if b.expected_args() == u32::MAX { 4 } else { 0 }),
        }
    }
}

// One resolved native target: canonical declaring identity, the
// one registered body for that identity, and the validation proof
// established at resolution. Invocation performs no registry
// lookup and no route discovery; it checks the proof, builds a
// NativeCall, and runs body.
pub struct NativeTarget {
    pub(crate) body: crate::native::NativeBodyFn,
    pub(crate) identity: &'static crate::native::NativeIdentity<'static>,
    // Resolution-time dispatch proof packed in one word so a hit
    // loads it once: expected arg count in the low half (0xffff
    // when the reference did not prevalidate, and such calls always
    // take full validation with its exact errors), then exact-body,
    // receiver-exact and allow-short-args bits. The identity
    // generation is the resolving Vm cache_tag (unique per Vm,
    // advanced by add_dex), so a proof is never reused under a
    // different dex set.
    pub(crate) proof: u32,
    // Polymorphic sites pin the receiver class id proven at
    // resolution; the callsite guard already matches that id. Zero
    // means unpinned (static or invokespecial), where receiver_ok
    // caches the last class id that passed the receiver check.
    pub(crate) receiver_class_id: u32,
    pub(crate) receiver_ok: std::sync::atomic::AtomicU64,
}

pub const PROOF_UNPROVEN: u32 = 0xffff;
pub const PROOF_EXACT_BODY: u32 = 1 << 16;
pub const PROOF_RECEIVER_EXACT: u32 = 1 << 17;
pub const PROOF_ALLOW_SHORT_ARGS: u32 = 1 << 18;

impl NativeTarget {
    #[inline(always)]
    pub fn expected_args(&self) -> u32 {
        let expected = self.proof & 0xffff;
        if expected == PROOF_UNPROVEN { u32::MAX } else { expected }
    }

    #[inline(always)]
    pub fn exact_body(&self) -> bool {
        self.proof & PROOF_EXACT_BODY != 0
    }

    #[inline(always)]
    pub fn receiver_exact(&self) -> bool {
        self.proof & PROOF_RECEIVER_EXACT != 0
    }

    #[inline(always)]
    pub fn allow_short_args(&self) -> bool {
        self.proof & PROOF_ALLOW_SHORT_ARGS != 0
    }
}

impl std::ops::Deref for NativeTarget {
    type Target = crate::native::NativeIdentity<'static>;

    #[inline(always)]
    fn deref(&self) -> &crate::native::NativeIdentity<'static> {
        self.identity
    }
}

impl std::fmt::Debug for InlineTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            InlineTarget::Dex(_)  => write!(f, "Dex"),
            InlineTarget::Native(target) => write!(f, "Native({})", target.class),
        }
    }
}

#[derive(Clone)]
pub enum CallbackTarget {
    Native(&'static NativeTarget),
    Dex {
        dex: Arc<DexFile>,
        code: Arc<CodeItem>,
        proto: Arc<ProtoId>,
        param_slots: u16,
        class_name: &'static str,
        pre: BakedPre,
        tiny: crate::opcode::TinyPlan,
        layout: CalleeLayout,
    },
}

#[derive(Clone)]
pub struct CallbackEntry {
    pub(crate) class_id: u32,
    pub(crate) method: &'static str,
    pub(crate) signature: Option<&'static str>,
    pub(crate) target: &'static CallbackTarget,
}

// Real overloads for native methods whose handlers read fixed arg
// slots and trust receiver fields (file and socket handles, thread
// and process state, reflection targets). A forged method reference
// can otherwise call an instance native through invoke-static with
// the receiver smuggled in as a fake first parameter, or a static
// native through invoke-virtual with the receiver shifting every
// argument, and the handler cannot tell. The sensitive-method list
// in native dispatch covers env, exit, socket and URL entry points;
// this table covers the remaining resource and reflection surface.
// Entries are exact declaring class plus method, with the real
// static-ness and every real overload signature, so a legit guest
// reference always matches and only a forged one is rejected.
// Methods absent from the table keep the previous behaviour.
pub fn native_method_overloads(clean_class: &str, method_name: &str) -> Option<(bool, &'static [&'static str])> {
    let entry = match (clean_class, method_name) {
        ("java/lang/Object", "getClass") => (false, &["()Ljava/lang/Class;"][..]),
        ("java/lang/Object", METHOD_EQUALS) => (false, &["(Ljava/lang/Object;)Z"][..]),
        ("java/lang/Object", METHOD_HASH_CODE) => (false, &["()I"][..]),
        ("java/lang/Object", METHOD_TO_STRING) => (false, &["()Ljava/lang/String;"][..]),
        ("java/lang/Object", "wait") => (false, &["()V", "(J)V", "(JI)V"][..]),
        ("java/lang/Object", "notify") | ("java/lang/Object", "notifyAll") => (false, &["()V"][..]),

        ("java/lang/String", "length") => (false, &["()I"][..]),
        ("java/lang/String", "charAt") => (false, &["(I)C"][..]),
        ("java/lang/String", METHOD_IS_EMPTY) => (false, &["()Z"][..]),
        ("java/lang/String", METHOD_EQUALS) => (false, &["(Ljava/lang/Object;)Z"][..]),
        ("java/lang/String", METHOD_VALUE_OF) => (true, &["(Z)Ljava/lang/String;", "(C)Ljava/lang/String;", "(I)Ljava/lang/String;", "(J)Ljava/lang/String;", "(F)Ljava/lang/String;", "(D)Ljava/lang/String;", "([C)Ljava/lang/String;", "([CII)Ljava/lang/String;", "(Ljava/lang/Object;)Ljava/lang/String;"][..]),

        ("java/lang/Integer", "parseInt") => (true, &["(Ljava/lang/String;)I", "(Ljava/lang/String;I)I"][..]),
        ("java/lang/Integer", METHOD_VALUE_OF) => (true, &["(I)Ljava/lang/Integer;", "(Ljava/lang/String;)Ljava/lang/Integer;", "(Ljava/lang/String;I)Ljava/lang/Integer;"][..]),
        ("java/lang/Long", "parseLong") => (true, &["(Ljava/lang/String;)J", "(Ljava/lang/String;I)J"][..]),
        ("java/lang/Long", METHOD_VALUE_OF) => (true, &["(J)Ljava/lang/Long;", "(Ljava/lang/String;)Ljava/lang/Long;", "(Ljava/lang/String;I)Ljava/lang/Long;"][..]),

        ("java/lang/Math", "max") | ("java/lang/Math", "min") => (true, &["(II)I", "(JJ)J", "(FF)F", "(DD)D"][..]),
        ("java/lang/Math", "abs") => (true, &["(I)I", "(J)J", "(F)F", "(D)D"][..]),

        ("java/lang/System", "arraycopy") => (true, &["(Ljava/lang/Object;ILjava/lang/Object;II)V"][..]),

        ("java/lang/System", "console") => (true, &["()Ljava/io/Console;"][..]),
        ("java/io/Console", "encoding") => (true, &["()Ljava/lang/String;"][..]),
        ("java/io/Console", "charset") => (false, &["()Ljava/nio/charset/Charset;"][..]),
        ("java/io/Console", "isTerminal") => (false, &["()Z"][..]),
        ("java/io/Console", "writer") => (false, &["()Ljava/io/PrintWriter;"][..]),
        ("java/io/Console", "reader") => (false, &["()Ljava/io/Reader;"][..]),
        ("java/io/Console", "format") | ("java/io/Console", "printf") => (false, &["(Ljava/lang/String;[Ljava/lang/Object;)Ljava/io/Console;"][..]),
        ("java/io/Console", "readLine") => (false, &["()Ljava/lang/String;", "(Ljava/lang/String;[Ljava/lang/Object;)Ljava/lang/String;"][..]),
        ("java/io/Console", "readPassword") => (false, &["()[C", "(Ljava/lang/String;[Ljava/lang/Object;)[C"][..]),
        ("java/io/Console", "flush") => (false, &["()V"][..]),

        ("java/util/Arrays", METHOD_EQUALS) => (true, &["([Z[Z)Z", "([B[B)Z", "([C[C)Z", "([S[S)Z", "([I[I)Z", "([J[J)Z", "([F[F)Z", "([D[D)Z", "([Ljava/lang/Object;[Ljava/lang/Object;)Z"][..]),

        ("java/io/File", "delete") | ("java/io/File", "exists") | ("java/io/File", "mkdir") | ("java/io/File", "mkdirs") | ("java/io/File", "createNewFile") => (false, &["()Z"][..]),
        ("java/io/File", "renameTo") => (false, &["(Ljava/io/File;)Z"][..]),
        ("java/io/File", "length") | ("java/io/File", "lastModified") => (false, &["()J"][..]),
        ("java/io/File", "listFiles") => (false, &["()[Ljava/io/File;", "(Ljava/io/FilenameFilter;)[Ljava/io/File;", "(Ljava/io/FileFilter;)[Ljava/io/File;"][..]),

        ("java/io/FileInputStream", "read") => (false, &["()I", "([B)I", "([BII)I"][..]),
        ("java/io/FileInputStream", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/io/FileInputStream", "available") => (false, &["()I"][..]),
        ("java/io/FileInputStream", "skip") => (false, &["(J)J"][..]),

        ("java/io/FileOutputStream", "write") => (false, &["(I)V", "([B)V", "([BII)V"][..]),
        ("java/io/FileOutputStream", METHOD_CLOSE) | ("java/io/FileOutputStream", "flush") => (false, &["()V"][..]),

        ("java/io/RandomAccessFile", "read") => (false, &["()I", "([B)I", "([BII)I"][..]),
        ("java/io/RandomAccessFile", "write") => (false, &["(I)V", "([B)V", "([BII)V"][..]),
        ("java/io/RandomAccessFile", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/io/RandomAccessFile", "seek") => (false, &["(J)V"][..]),
        ("java/io/RandomAccessFile", "length") | ("java/io/RandomAccessFile", "getFilePointer") => (false, &["()J"][..]),

        ("java/io/ObjectInputStream", "readObject") => (false, &["()Ljava/lang/Object;"][..]),
        ("java/io/ObjectInputStream", METHOD_CLOSE) => (false, &["()V"][..]),

        ("java/util/zip/ZipFile", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/util/zip/ZipFile", "entries") => (false, &["()Ljava/util/Enumeration;"][..]),
        ("java/util/zip/ZipFile", "getEntry") => (false, &["(Ljava/lang/String;)Ljava/util/zip/ZipEntry;"][..]),
        ("java/util/zip/ZipFile", "getInputStream") => (false, &["(Ljava/util/zip/ZipEntry;)Ljava/io/InputStream;"][..]),

        ("java/nio/file/Files", "readAllBytes") => (true, &["(Ljava/nio/file/Path;)[B"][..]),
        ("java/nio/file/Files", "write") => (true, &["(Ljava/nio/file/Path;[B[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;", "(Ljava/nio/file/Path;Ljava/lang/Iterable;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;", "(Ljava/nio/file/Path;Ljava/lang/Iterable;Ljava/nio/charset/Charset;[Ljava/nio/file/OpenOption;)Ljava/nio/file/Path;"][..]),
        ("java/nio/file/Files", "delete") => (true, &["(Ljava/nio/file/Path;)V"][..]),
        ("java/nio/file/Files", "exists") => (true, &["(Ljava/nio/file/Path;[Ljava/nio/file/LinkOption;)Z"][..]),

        ("java/lang/Thread", "start") | ("java/lang/Thread", "interrupt") => (false, &["()V"][..]),
        ("java/lang/Thread", "join") => (false, &["()V", "(J)V", "(JI)V"][..]),
        ("java/lang/Thread", "isAlive") => (false, &["()Z"][..]),

        ("java/lang/Process", "destroy") => (false, &["()V"][..]),
        ("java/lang/Process", "waitFor") | ("java/lang/Process", "exitValue") => (false, &["()I"][..]),
        ("java/lang/Process", "getInputStream") | ("java/lang/Process", "getErrorStream") => (false, &["()Ljava/io/InputStream;"][..]),
        ("java/lang/Process", "getOutputStream") => (false, &["()Ljava/io/OutputStream;"][..]),

        ("java/lang/Runtime", "getRuntime") => (true, &["()Ljava/lang/Runtime;"][..]),
        ("java/lang/Runtime", "exec") => (false, &["(Ljava/lang/String;)Ljava/lang/Process;", "([Ljava/lang/String;)Ljava/lang/Process;", "(Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/Process;", "(Ljava/lang/String;[Ljava/lang/String;Ljava/io/File;)Ljava/lang/Process;", "([Ljava/lang/String;[Ljava/lang/String;)Ljava/lang/Process;", "([Ljava/lang/String;[Ljava/lang/String;Ljava/io/File;)Ljava/lang/Process;"][..]),
        ("java/lang/Runtime", "load") | ("java/lang/Runtime", "loadLibrary") => (false, &["(Ljava/lang/String;)V"][..]),

        ("java/lang/ProcessBuilder", "start") => (false, &["()Ljava/lang/Process;"][..]),

        ("java/lang/ClassLoader", "loadClass") => (false, &["(Ljava/lang/String;)Ljava/lang/Class;", "(Ljava/lang/String;Z)Ljava/lang/Class;"][..]),

        ("java/lang/reflect/Method", "invoke") => (false, &["(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;"][..]),
        ("java/lang/reflect/Field", METHOD_GET) => (false, &["(Ljava/lang/Object;)Ljava/lang/Object;"][..]),
        ("java/lang/reflect/Field", "set") => (false, &["(Ljava/lang/Object;Ljava/lang/Object;)V"][..]),
        ("java/lang/reflect/Constructor", "newInstance") => (false, &["([Ljava/lang/Object;)Ljava/lang/Object;"][..]),

        ("java/net/DatagramSocket", METHOD_CLOSE) => (false, &["()V"][..]),
        ("java/net/DatagramSocket", "send") | ("java/net/DatagramSocket", "receive") => (false, &["(Ljava/net/DatagramPacket;)V"][..]),
        ("java/net/DatagramSocket", "connect") => (false, &["(Ljava/net/InetAddress;I)V", "(Ljava/net/SocketAddress;)V"][..]),

        ("java/net/HttpURLConnection", "disconnect") => (false, &["()V"][..]),

        ("java/security/MessageDigest", "digest") => (false, &["()[B", "([B)[B", "([BII)I"][..]),
        ("java/security/MessageDigest", "update") => (false, &["(B)V", "([B)V", "([BII)V", "(Ljava/nio/ByteBuffer;)V"][..]),

        ("java/util/concurrent/locks/ReentrantLock", "<init>") => (false, &["()V", "(Z)V"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "lock") | ("java/util/concurrent/locks/ReentrantLock", "unlock") | ("java/util/concurrent/locks/ReentrantLock", "lockInterruptibly") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "tryLock") => (false, &["()Z", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "newCondition") => (false, &["()Ljava/util/concurrent/locks/Condition;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getHoldCount") | ("java/util/concurrent/locks/ReentrantLock", "getQueueLength") => (false, &["()I"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getWaitQueueLength") => (false, &["(Ljava/util/concurrent/locks/Condition;)I"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "isHeldByCurrentThread") | ("java/util/concurrent/locks/ReentrantLock", "isLocked") | ("java/util/concurrent/locks/ReentrantLock", "isFair") | ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThreads") => (false, &["()Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "hasQueuedThread") => (false, &["(Ljava/lang/Thread;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "hasWaiters") => (false, &["(Ljava/util/concurrent/locks/Condition;)Z"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getOwner") => (false, &["()Ljava/lang/Thread;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getQueuedThreads") => (false, &["()Ljava/util/Collection;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", "getWaitingThreads") => (false, &["(Ljava/util/concurrent/locks/Condition;)Ljava/util/Collection;"][..]),
        ("java/util/concurrent/locks/ReentrantLock", METHOD_TO_STRING) => (false, &["()Ljava/lang/String;"][..]),

        ("java/util/concurrent/locks/Lock", "lock") | ("java/util/concurrent/locks/Lock", "unlock") | ("java/util/concurrent/locks/Lock", "lockInterruptibly") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/Lock", "tryLock") => (false, &["()Z", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/Lock", "newCondition") => (false, &["()Ljava/util/concurrent/locks/Condition;"][..]),

        ("java/util/concurrent/locks/Condition", "await") => (false, &["()V", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/Condition", "awaitUninterruptibly") | ("java/util/concurrent/locks/Condition", "signal") | ("java/util/concurrent/locks/Condition", "signalAll") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/Condition", "awaitNanos") => (false, &["(J)J"][..]),
        ("java/util/concurrent/locks/Condition", "awaitUntil") => (false, &["(Ljava/util/Date;)Z"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "await") => (false, &["()V", "(JLjava/util/concurrent/TimeUnit;)Z"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUninterruptibly") | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signal") | ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "signalAll") => (false, &["()V"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitNanos") => (false, &["(J)J"][..]),
        ("java/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject", "awaitUntil") => (false, &["(Ljava/util/Date;)Z"][..]),

        _ => return None,
    };

    Some(entry)
}

// Guest-originated dispatch validation for the table above: the
// signature must be a real overload and the invoke static-ness must
// match the real method. A missing signature marks an internal
// native-to-native call, which keeps its existing contract and is
// not checked here, mirroring native dispatch validation.
pub fn validate_native_dispatch(clean_class: &str, method_name: &str, signature: Option<&str>, is_static: bool) -> Result<(), String> {
    let Some(signature) = signature else {
        return Ok(());
    };

    if let Some((want_static, overloads)) = native_method_overloads(clean_class, method_name) {
        if is_static != want_static || !overloads.contains(&signature) {
            return Err(format!("java.lang.NoSuchMethodError: {}.{}{}", clean_class.replace('/', "."), method_name, signature));
        }
    }

    Ok(())
}

// Boolean environment toggles: unset is off, a bare or empty value is
// on for compatibility with presence-style use, and explicit false
// spellings (0, false, no, off) are off. Anything else is on.
pub(crate) fn env_flag(name: &str) -> bool {
    match std::env::var(name) {
        Err(_) => false,
        Ok(value) => !matches!(value.trim().to_ascii_lowercase().as_str(), "0" | "false" | "no" | "off"),
    }
}

impl Vm {
    pub fn new() -> Self {
        let mut props = HashMap::new();
        props.insert("java.vm.name".to_string(), "Dalvik".to_string());
        props.insert("java.vm.version".to_string(), "2.1.0".to_string());
        props.insert("java.vm.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("java.specification.name".to_string(), "Dalvik Virtual Machine Specification".to_string());
        props.insert("java.specification.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("os.name".to_string(), std::env::consts::OS.to_string());
        props.insert("os.arch".to_string(), std::env::consts::ARCH.to_string());
        props.insert("file.separator".to_string(), std::path::MAIN_SEPARATOR.to_string());
        props.insert("line.separator".to_string(), if cfg!(windows) { "\r\n".to_string() } else { "\n".to_string() });
        props.insert("path.separator".to_string(), if cfg!(windows) { ";".to_string() } else { ":".to_string() });

        props.insert("file.encoding".to_string(), "UTF-8".to_string());
        props.insert("java.version".to_string(), "1.8.0".to_string());
        props.insert("java.specification.version".to_string(), "1.8".to_string());
        props.insert("java.vendor".to_string(), "Farhan Ali".to_string());
        props.insert("java.home".to_string(), ".".to_string());
        props.insert("java.io.tmpdir".to_string(), std::env::temp_dir().to_string_lossy().to_string());
        props.insert("user.home".to_string(), std::env::var("USERPROFILE").or_else(|_| std::env::var("HOME")).unwrap_or_else(|_| ".".to_string()));
        props.insert("user.name".to_string(), std::env::var("USERNAME").unwrap_or_else(|_| "user".to_string()));

        if let Ok(cwd) = std::env::current_dir() {
            props.insert("user.dir".to_string(), cwd.to_string_lossy().to_string());
        }

        let mut heap = Heap::new();
        let mut static_fields: InternalMap<String, InternalMap<String, u64>> = InternalMap::default();
        let mut enum_values: HashMap<String, Vec<ObjectId>> = HashMap::new();

        let mut set_static = |class: &str, field: &str, val: u64| {
            static_fields.entry(class.to_string()).or_default().insert(field.to_string(), val);
        };

        let empty_list_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/ArrayList;"),
            fields: {
                let mut f = InstanceFields::default();
                f.coll = Some(Box::new(CollState { kind: CollKind::List, ..CollState::default() }));
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_LIST", empty_list_id as u64);

        let empty_set_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashSet;"),
            fields: {
                let mut f = InstanceFields::default();
                f.coll = Some(Box::new(CollState { kind: CollKind::Set, ..CollState::default() }));
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_SET", empty_set_id as u64);

        let empty_map_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/util/HashMap;"),
            fields: {
                let mut f = InstanceFields::default();
                f.coll = Some(Box::new(CollState { kind: CollKind::Map, ..CollState::default() }));
                f.insert(FIELD_UNMODIFIABLE.to_string(), 1);
                f.insert(FIELD_EMPTY.to_string(), 1);

                f
            },
        });

        set_static("Ljava/util/Collections;", "EMPTY_MAP", empty_map_id as u64);

        let out_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/PrintStream;"),
            fields: crate::hash::InternalMap::default().into(),
        });

        let mut err_fields = crate::hash::InternalMap::default();
        err_fields.insert(FIELD_IS_ERR.to_string(), 1);
        let err_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/PrintStream;"),
            fields: err_fields.into(),
        });

        let mut in_fields = crate::hash::InternalMap::default();
        in_fields.insert("stdin".to_string(), 1);
        let in_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/io/InputStream;"),
            fields: in_fields.into(),
        });

        for cls in &["Ljava/lang/System;"] {
            set_static(cls, FIELD_OUT, out_id as u64);
            set_static(cls, "err", err_id as u64);
            set_static(cls, FIELD_IN, in_id as u64);
        }

        let mut bool_true_fields = crate::hash::InternalMap::default();
        bool_true_fields.insert(FIELD_VALUE.to_string(), 1);
        let bool_true_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Boolean;"),
            fields: bool_true_fields.into(),
        });

        let mut bool_false_fields = crate::hash::InternalMap::default();
        bool_false_fields.insert(FIELD_VALUE.to_string(), 0);
        let bool_false_id = heap.alloc(DalvikObject::Instance {
            class_name: crate::vm::intern_class_name("Ljava/lang/Boolean;"),
            fields: bool_false_fields.into(),
        });

        for cls in &["Ljava/lang/Boolean;"] {
            set_static(cls, "TRUE", bool_true_id as u64);
            set_static(cls, "FALSE", bool_false_id as u64);
        }

        // Well-known JDK enums referenced by real-world dexes but absent from
        // them (on Android these come from the bootclasspath). Ordinal is the
        // declaration order, matching the JDK.
        let jdk_enums: &[(&str, &[&str])] = &[
            ("Ljava/math/RoundingMode;", &["UP", "DOWN", "CEILING", "FLOOR", "HALF_UP", "HALF_DOWN", "HALF_EVEN", "UNNECESSARY"]),
            ("Ljava/nio/ByteOrder;", &["BIG_ENDIAN", "LITTLE_ENDIAN"]),
            ("Ljava/nio/channels/FileChannel$MapMode;", &["READ_ONLY", "READ_WRITE", "PRIVATE"]),
            ("Ljava/nio/file/FileVisitResult;", &["CONTINUE", "TERMINATE", "SKIP_SUBTREE", "SKIP_SIBLINGS"]),
            ("Ljava/nio/file/StandardOpenOption;", &["READ", "WRITE", "APPEND", "TRUNCATE_EXISTING", "CREATE", "CREATE_NEW", "DELETE_ON_CLOSE", "SPARSE", "SYNC", "DSYNC"]),
            ("Ljava/nio/file/StandardCopyOption;", &["REPLACE_EXISTING", "COPY_ATTRIBUTES", "ATOMIC_MOVE"]),
            ("Ljava/nio/file/attribute/PosixFilePermission;", &["OWNER_READ", "OWNER_WRITE", "OWNER_EXECUTE", "GROUP_READ", "GROUP_WRITE", "GROUP_EXECUTE", "OTHERS_READ", "OTHERS_WRITE", "OTHERS_EXECUTE"]),
            ("Ljava/nio/charset/CodingErrorAction;", &["IGNORE", "REPLACE", "REPORT"]),
            ("Ljava/lang/annotation/RetentionPolicy;", &["SOURCE", "CLASS", "RUNTIME"]),
            ("Ljava/lang/annotation/ElementType;", &["TYPE", "FIELD", "METHOD", "PARAMETER", "CONSTRUCTOR", "LOCAL_VARIABLE", "ANNOTATION_TYPE", "PACKAGE", "TYPE_PARAMETER", "TYPE_USE", "MODULE", "RECORD_COMPONENT"]),
            ("Ljava/security/cert/PKIXRevocationChecker$Option;", &["ONLY_END_ENTITY", "PREFER_CRLS", "NO_FALLBACK", "SOFT_FAIL"]),
            ("Ljava/lang/Thread$State;", &["NEW", "RUNNABLE", "BLOCKED", "WAITING", "TIMED_WAITING", "TERMINATED"]),
            ("Ljava/util/concurrent/TimeUnit;", &["NANOSECONDS", "MICROSECONDS", "MILLISECONDS", "SECONDS", "MINUTES", "HOURS", "DAYS"]),
            ("Ljava/util/logging/Level;", &["OFF", "SEVERE", "WARNING", "INFO", "CONFIG", "FINE", "FINER", "FINEST", "ALL"]),
            ("Ljavax/lang/model/SourceVersion;", &["RELEASE_0", "RELEASE_1", "RELEASE_2", "RELEASE_3", "RELEASE_4", "RELEASE_5", "RELEASE_6", "RELEASE_7", "RELEASE_8", "RELEASE_9", "RELEASE_10", "RELEASE_11", "RELEASE_12", "RELEASE_13", "RELEASE_14", "RELEASE_15", "RELEASE_16", "RELEASE_17"]),
        ];

        for (class, names) in jdk_enums {
            let mut ids = Vec::with_capacity(names.len());
            for (ordinal, name) in names.iter().enumerate() {
                let id = heap.alloc_enum(class, name, ordinal as u32);
                set_static(class, name, id as u64);
                ids.push(id);
            }
            enum_values.insert(class.to_string(), ids);
        }

        for (field, val) in [("ZERO", 0i8), ("ONE", 1i8), ("TEN", 10i8)] {
            let arr_id = heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![val]),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("bytes".to_string(), arr_id);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/BigInteger;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/BigInteger;", field, id as u64);
        }

        for (field, val) in [("ZERO", 0i8), ("ONE", 1i8), ("TEN", 10i8)] {
            let arr_id = heap.alloc(DalvikObject::Array {
                element_type: crate::vm::intern_class_name("B"),
                data: ArrayData::Byte(vec![val]),
            });

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("unscaled_bytes".to_string(), arr_id);
            fields.insert("scale".to_string(), 0);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/BigDecimal;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/BigDecimal;", field, id as u64);
        }

        let rounding_modes = enum_values.get("Ljava/math/RoundingMode;").cloned().unwrap_or_default();
        for (field, precision, mode_name) in [("DECIMAL32", 7u32, "HALF_EVEN"), ("DECIMAL64", 16, "HALF_EVEN"), ("DECIMAL128", 34, "HALF_EVEN"), ("UNLIMITED", 0, "HALF_UP")] {
            let mode_id = match mode_name {
                "HALF_UP" => rounding_modes.get(4).copied().unwrap_or(0),
                _ => rounding_modes.get(6).copied().unwrap_or(0),
            };

            let mut fields = crate::hash::InternalMap::default();
            fields.insert("precision".to_string(), precision);
            fields.insert("roundingMode".to_string(), mode_id as u32);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/math/MathContext;"),
                fields: fields.into(),
            });
            set_static("Ljava/math/MathContext;", field, id as u64);
        }

        let sep_id = heap.alloc_string_owned(std::path::MAIN_SEPARATOR.to_string());
        set_static("Ljava/io/File;", "separator", sep_id as u64);
        set_static("Ljava/io/File;", "separatorChar", std::path::MAIN_SEPARATOR as u64);
        let path_sep_char = if cfg!(windows) { ';' } else { ':' };
        set_static("Ljava/io/File;", "pathSeparatorChar", path_sep_char as u64);

        let path_sep_id = heap.alloc_string_owned(path_sep_char.to_string());
        set_static("Ljava/io/File;", "pathSeparator", path_sep_id as u64);

        for (field, charset) in [("UTF_8", "UTF-8"), ("US_ASCII", "US-ASCII")] {
            let name_id = heap.alloc_string(charset);
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(FIELD_NAME.to_string(), name_id);
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/nio/charset/Charset;"),
                fields: fields.into(),
            });
            set_static("Ljava/nio/charset/StandardCharsets;", field, id as u64);
        }

        for (field, language, country) in [
            ("ENGLISH", "en", ""),
            ("FRENCH", "fr", ""),
            ("GERMAN", "de", ""),
            ("ITALIAN", "it", ""),
            ("JAPANESE", "ja", ""),
            ("KOREAN", "ko", ""),
            ("CHINESE", "zh", ""),
            ("SIMPLIFIED_CHINESE", "zh", "CN"),
            ("TRADITIONAL_CHINESE", "zh", "TW"),
            ("FRANCE", "fr", "FR"),
            ("GERMANY", "de", "DE"),
            ("ITALY", "it", "IT"),
            ("JAPAN", "ja", "JP"),
            ("KOREA", "ko", "KR"),
            ("CHINA", "zh", "CN"),
            ("PRC", "zh", "CN"),
            ("TAIWAN", "zh", "TW"),
            ("UK", "en", "GB"),
            ("US", "en", "US"),
            ("CANADA", "en", "CA"),
            ("CANADA_FRENCH", "fr", "CA"),
            ("ROOT", "", ""),
        ] {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert("language".to_string(), heap.alloc_string(language));
            fields.insert("country".to_string(), heap.alloc_string(country));
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name("Ljava/util/Locale;"),
                fields: fields.into(),
            });
            set_static("Ljava/util/Locale;", field, id as u64);
        }

        for (class, field, name) in [
            ("Ljava/util/jar/Attributes$Name;", "MANIFEST_VERSION", "Manifest-Version"),
            ("Ljava/util/jar/Attributes$Name;", "SIGNATURE_VERSION", "Signature-Version"),
        ] {
            let mut fields = crate::hash::InternalMap::default();
            fields.insert(FIELD_NAME.to_string(), heap.alloc_string(name));
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(&class),
                fields: fields.into(),
            });
            set_static(class, field, id as u64);
        }

        for (class, field) in [
            ("Ljava/math/BigInteger;", "ZERO"),
            ("Ljava/security/spec/MGF1ParameterSpec;", "SHA256"),
            ("Ljava/security/spec/MGF1ParameterSpec;", "SHA512"),
            ("Ljava/security/spec/PSSParameterSpec;", "DEFAULT"),
        ] {
            let id = heap.alloc(DalvikObject::Instance {
                class_name: crate::vm::intern_class_name(&class),
                fields: crate::hash::InternalMap::default().into(),
            });
            set_static(class, field, id as u64);
        }

        let types = [
            ("Boolean", "Z"),
            ("Byte", "B"),
            ("Character", "C"),
            ("Short", "S"),
            ("Integer", "I"),
            ("Long", "J"),
            ("Float", "F"),
            ("Double", "D"),
            ("Void", "V"),
        ];
        for (wrapper, prim) in types {
            let type_id = heap.alloc(DalvikObject::Class(prim.to_string()));
            heap.class_objects.insert(prim.to_string(), type_id);
            set_static(&format!("Ljava/lang/{};", wrapper), "TYPE", type_id as u64);
        }

        set_static("Landroid/util/Log;", "VERBOSE", 2);
        set_static("Landroid/util/Log;", "DEBUG", 3);
        set_static("Landroid/util/Log;", "INFO", 4);
        set_static("Landroid/util/Log;", "WARN", 5);
        set_static("Landroid/util/Log;", "ERROR", 6);
        set_static("Landroid/util/Log;", "ASSERT", 7);

        Self {
            cache_tag: {
                static NEXT_VM: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
                (NEXT_VM.fetch_add(1, std::sync::atomic::Ordering::Relaxed) << 32) | 1
            },
            field_epoch: next_field_epoch(),
            dex_files: Vec::new(),
            heap,
            static_fields,
            static_slots: Vec::new(),
            static_slot_ids: InternalMap::default(),
            static_resolved_slots: InternalMap::default(),
            return_val: 0,
            caught_exception: None,
            stdout_buffer: None,
            max_stack_depth: 1000,
            max_heap_bytes: DEFAULT_MAX_HEAP_BYTES,
            verbose: VerboseFlags::default(),
            properties: props,
            initialized_classes: InternalSet::default(),
            class_initializing: InternalMap::default(),
            class_init_failed: InternalSet::default(),
            initialized_cache: Box::new(std::array::from_fn(|_| None)),
            enum_values,
            parallel_streams: InternalSet::default(),
            active_map_computes: Vec::new(),
            call_stack: Vec::with_capacity(1024),
            has_synchronized_methods: false,
            sync_method_cache: vec![SyncMethodEntry::default(); 1024],
            exec_owner: 0,
            exec_states: InternalMap::default(),
            exception_traces: InternalMap::default(),
            method_cache: InternalMap::default(),
            mega_cache: InternalMap::default(),
            callback_cache: InternalMap::default(),
            callback_slots: vec![None; 1024],
            coll_meta_cache: InternalMap::default(),
            type_compat_cache: std::cell::RefCell::new(InternalMap::default()),
            receiver_belongs_cache: std::cell::RefCell::new(InternalMap::default()),
            open_files: InternalMap::default(),
            interned_strings: InternalMap::default(),
            interned_overflow: InternalMap::default(),
            unimplemented_natives: crate::hash::InternalMap::default(),
            class_field_layouts: InternalMap::default(),
            class_slot_names: InternalMap::default(),
            class_layouts: InternalMap::default(),
            class_instance_field_counts: InternalMap::default(),
            key_override_cache: InternalMap::default(),
            key_override_by_id: Vec::new(),
            dex_receiver_cache: std::cell::RefCell::new(InternalMap::default()),
            zip_cache: InternalMap::default(),
            zip_dirs: InternalMap::default(),
            profiling: env_flag("DALVIKVM_PROFILE"),
            report_unimplemented: env_flag("DALVIKVM_REPORT_UNIMPLEMENTED"),
            profiler: VmProfiler::default(),
            monitors: InternalMap::default(),
            monitor_waiters: InternalMap::default(),
            wait_sets: InternalMap::default(),
            reentrant_locks: InternalMap::default(),
            condition_states: InternalMap::default(),
            thread_blockers: InternalMap::default(),
            weak_refs: Vec::new(),
            execution_budget: None,
            budget_steps: 0,
            budget_exceeded: false,
            exit_behavior: ExitBehavior::Process,
            requested_exit_code: None,
            pending_oom: false,
            gc_suppress: 0,
            callback_gc_counter: 1024,
            pinned_roots: Vec::new(),
            gc_mark_buf: Vec::new(),
            gc_stack_buf: Vec::new(),
        }
    }

    pub fn swap_exec_to_current(&mut self) {
        let me = crate::threading::thread_key();
        if self.exec_owner == me {
            return;
        }
        if self.exec_owner != 0 {
            let state = ExecState {
                call_stack: std::mem::take(&mut self.call_stack),
                return_val: self.return_val,
                caught_exception: self.caught_exception.take(),
            };

            self.exec_states.insert(self.exec_owner, state);
        }

        if let Some(state) = self.exec_states.remove(&me) {
            self.call_stack = state.call_stack;
            self.return_val = state.return_val;
            self.caught_exception = state.caught_exception;
        } else {
            self.call_stack = Vec::with_capacity(1024);
            self.return_val = 0;
            self.caught_exception = None;
        }

        self.exec_owner = me;
    }

    pub fn monitor_enter(&mut self, id: ObjectId) {
        if id == 0 {
            return;
        }

        let key = crate::threading::thread_key();
        loop {
            match self.monitors.get(&id).copied() {
                Some((owner, _)) if owner == key => {
                    if let Some((_, count)) = self.monitors.get_mut(&id) {
                        *count += 1;
                    }

                    return;
                }
                None if self.monitor_waiters.get(&id).map_or(true, |queue| queue.front().map_or(true, |front| *front == key)) => {
                    if let Some(queue) = self.monitor_waiters.get_mut(&id) {
                        queue.pop_front();
                        if queue.is_empty() {
                            self.monitor_waiters.remove(&id);
                        }
                    }

                    self.monitors.insert(id, (key, 1));
                    return;
                }
                _ => {
                    // Contended, or free but earlier contenders are
                    // queued: take a ticket so a later thread cannot
                    // barge in ahead of threads already waiting.
                    let queue = self.monitor_waiters.entry(id).or_default();
                    if !queue.contains(&key) {
                        queue.push_back(key);
                    }

                    crate::threading::sleep_releasing(std::time::Duration::from_millis(1));
                }
            }
        }
    }

    // Guest monitor-enter opcode path. The unchecked monitor_enter
    // stays for internal callers whose target is known live and
    // non-null (synchronized methods, wait reacquire); bytecode can
    // present null or a forged id, and Java throws for both.
    pub fn monitor_enter_checked(&mut self, id: ObjectId) -> Result<(), (&'static str, &'static str)> {
        if id == 0 || self.heap.get(id).is_none() {
            return Err(("Ljava/lang/NullPointerException;", "monitor-enter on null"));
        }

        self.monitor_enter(id);
        Ok(())
    }

    pub fn monitor_hold_count(&self, id: ObjectId) -> u32 {
        let key = crate::threading::thread_key();
        match self.monitors.get(&id) {
            Some((owner, count)) if *owner == key => *count,
            _ => 0,
        }
    }

    pub fn holds_monitor(&self, id: ObjectId) -> bool {
        self.monitor_hold_count(id) > 0
    }

    pub fn monitor_exit(&mut self, id: ObjectId) {
        let key = crate::threading::thread_key();
        if let Some((owner, count)) = self.monitors.get_mut(&id) {
            if *owner == key {
                *count -= 1;
                if *count == 0 {
                    self.monitors.remove(&id);
                }
            }
        }
    }

    // Guest monitor-exit opcode path: null throws
    // NullPointerException and exiting a monitor the current thread
    // does not own (never entered, already exited, or owned by
    // another thread) throws IllegalMonitorStateException, matching
    // the JVM. Without this, crafted dex could silently drop or
    // probe another thread's lock state.
    pub fn monitor_exit_checked(&mut self, id: ObjectId) -> Result<(), (&'static str, &'static str)> {
        if id == 0 || self.heap.get(id).is_none() {
            return Err(("Ljava/lang/NullPointerException;", "monitor-exit on null"));
        }

        if self.monitor_hold_count(id) == 0 {
            return Err(("Ljava/lang/IllegalMonitorStateException;", "current thread is not owner"));
        }

        self.monitor_exit(id);
        Ok(())
    }

    pub fn release_monitors(&mut self) -> Vec<(ObjectId, u32)> {
        let key = crate::threading::thread_key();
        let held: Vec<(ObjectId, u32)> = self.monitors.iter().filter(|(_, (owner, _))| *owner == key).map(|(&id, &(_, count))| (id, count)).collect();
        for (id, _) in &held {
            self.monitors.remove(id);
        }
        held
    }


    pub fn current_thread_object(&mut self) -> ObjectId {
        let id = crate::threading::current_thread();
        if id != 0 && self.heap.get(id).is_some() {
            return id;
        }

        let static_id = self.get_static_field("java/lang/Thread", "__currentThread") as u32;
        if id == 0 && static_id != 0 && self.heap.get(static_id).is_some() {
            crate::threading::set_current_thread(static_id);
            return static_id;
        }

        let name_id = self.heap.alloc_string("main");
        let mut fields = InternalMap::default();
        fields.insert(FIELD_NAME.to_string(), name_id);
        fields.insert("started".to_string(), 1);
        fields.insert(FIELD_ALIVE.to_string(), 1);
        fields.insert("interrupted".to_string(), 0);
        fields.insert("priority".to_string(), 5);
        fields.insert("daemon".to_string(), 0);
        let id = self.heap.alloc(DalvikObject::Instance {
            class_name: intern_class_name("Ljava/lang/Thread;"),
            fields: fields.into(),
        });

        self.set_static_field("java/lang/Thread", "__currentThread", id as u64);
        crate::threading::set_current_thread(id);

        id
    }

    pub fn thread_interrupted(&self, thread_id: ObjectId) -> bool {
        match self.heap.get(thread_id) {
            Some(DalvikObject::Instance { fields, .. }) => fields.get("interrupted").copied().unwrap_or(0) != 0,
            _ => false,
        }
    }

    pub fn take_interrupted(&mut self, thread_id: ObjectId) -> bool {
        if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(thread_id) {
            if fields.get("interrupted").copied().unwrap_or(0) != 0 {
                fields.insert("interrupted".to_string(), 0);
                return true;
            }
        }

        false
    }

    pub fn interrupt_thread(&mut self, thread_id: ObjectId) {
        if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(thread_id) {
            fields.insert("interrupted".to_string(), 1);
        }

        if let Some(blocker) = self.thread_blockers.get(&thread_id) {
            blocker.wake_interrupted();
        }
    }

    // Park the current guest thread for at most timeout (None waits
    // until notified or interrupted), releasing the GIL. The blocker
    // is registered under the GIL before parking, so an interrupt
    // delivered by another thread cannot slip between the caller's
    // interrupted-flag check and the park.
    pub fn block_current_thread(&mut self, thread_id: ObjectId, timeout: Option<std::time::Duration>) -> crate::threading::BlockOutcome {
        let blocker = crate::threading::Blocker::new();
        self.thread_blockers.insert(thread_id, Arc::clone(&blocker));
        let outcome = blocker.block_releasing_gil(timeout);
        self.thread_blockers.remove(&thread_id);

        outcome
    }

    pub fn thread_sleep(&mut self, duration: std::time::Duration) -> Result<(), String> {
        let thread_id = self.current_thread_object();
        if self.take_interrupted(thread_id) {
            return Err("java.lang.InterruptedException".to_string());
        }

        if duration.is_zero() {
            crate::threading::yield_releasing();
            return Ok(());
        }

        self.block_current_thread(thread_id, Some(duration));
        if self.take_interrupted(thread_id) {
            return Err("java.lang.InterruptedException".to_string());
        }

        Ok(())
    }

    // Object.wait: release only this object's monitor (the full hold
    // count), park until notify, timeout, or interrupt, then
    // reacquire the monitor with the same hold count before
    // returning or throwing. Other monitors stay held, as Java
    // requires. A zero timeout in the Java API is passed as None.
    pub fn object_wait(&mut self, id: ObjectId, timeout: Option<std::time::Duration>) -> Result<(), String> {
        if id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        let hold_count = self.monitor_hold_count(id);
        if hold_count == 0 {
            return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string());
        }

        let thread_id = self.current_thread_object();
        if self.take_interrupted(thread_id) {
            return Err("java.lang.InterruptedException".to_string());
        }

        let blocker = crate::threading::Blocker::new();
        self.wait_sets.entry(id).or_default().push_back(Arc::clone(&blocker));
        self.thread_blockers.insert(thread_id, Arc::clone(&blocker));
        self.monitors.remove(&id);
        blocker.block_releasing_gil(timeout);
        self.thread_blockers.remove(&thread_id);

        if let Some(queue) = self.wait_sets.get_mut(&id) {
            queue.retain(|queued| !Arc::ptr_eq(queued, &blocker));
            if queue.is_empty() {
                self.wait_sets.remove(&id);
            }
        }

        for _ in 0..hold_count {
            self.monitor_enter(id);
        }

        if self.take_interrupted(thread_id) {
            return Err("java.lang.InterruptedException".to_string());
        }

        Ok(())
    }

    pub fn object_notify(&mut self, id: ObjectId, all: bool) -> Result<(), String> {
        if id == 0 {
            return Err("java.lang.NullPointerException".to_string());
        }

        if !self.holds_monitor(id) {
            return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string());
        }

        if let Some(queue) = self.wait_sets.get_mut(&id) {
            if all {
                for blocker in queue.drain(..) {
                    blocker.wake_notified();
                }
            } else if let Some(blocker) = queue.pop_front() {
                blocker.wake_notified();
            }

            if queue.is_empty() {
                self.wait_sets.remove(&id);
            }
        }

        Ok(())
    }

    // ReentrantLock semantics. Acquisition polls like monitor_enter:
    // the GIL serializes state checks, and a contended thread
    // releases the GIL while sleeping so the owner can unlock. A
    // fair lock serves its waiter queue in arrival order. A nonfair
    // lock lets a newly arriving thread barge ahead of queued
    // waiters, matching the JDK, while queued waiters themselves are
    // served head first. tryLock barges even on a fair lock, also
    // matching the JDK; timed tryLock honors fairness.
    pub fn init_reentrant_lock(&mut self, id: ObjectId, fair: bool) {
        let state = self.reentrant_locks.entry(id).or_default();
        if state.owner_key != 0 || !state.waiters.is_empty() {
            return;
        }

        state.fair = fair;
        state.owner_thread = 0;
        state.hold_count = 0;
    }

    fn try_acquire_lock(&mut self, id: ObjectId, thread: ObjectId, barging: bool, fresh_hold_count: u32) -> Result<bool, String> {
        let key = crate::threading::thread_key();
        let state = self.reentrant_locks.entry(id).or_default();
        if state.owner_key == key {
            let next = state.hold_count.checked_add(fresh_hold_count).filter(|count| *count <= i32::MAX as u32);
            match next {
                Some(count) => state.hold_count = count,
                None => return Err("java.lang.Error: Maximum lock count exceeded".to_string()),
            }

            return Ok(true);
        }

        if state.owner_key != 0 {
            return Ok(false);
        }

        let queued = state.waiters.iter().any(|(waiter_key, _)| *waiter_key == key);
        let head = state.waiters.front().map_or(true, |(waiter_key, _)| *waiter_key == key);
        if !head && !(barging && !queued) {
            return Ok(false);
        }

        state.waiters.retain(|(waiter_key, _)| *waiter_key != key);
        state.owner_key = key;
        state.owner_thread = thread;
        state.hold_count = fresh_hold_count;

        Ok(true)
    }

    fn enqueue_lock_waiter(&mut self, id: ObjectId, key: u64, thread: ObjectId) {
        let state = self.reentrant_locks.entry(id).or_default();
        if !state.waiters.iter().any(|(waiter_key, _)| *waiter_key == key) {
            state.waiters.push_back((key, thread));
        }
    }

    fn dequeue_lock_waiter(&mut self, id: ObjectId, key: u64) {
        if let Some(state) = self.reentrant_locks.get_mut(&id) {
            state.waiters.retain(|(waiter_key, _)| *waiter_key != key);
        }
    }

    fn lock_is_fair_state(&self, id: ObjectId) -> bool {
        self.reentrant_locks.get(&id).map_or(false, |state| state.fair)
    }

    // Shared acquisition loop. An interruptible acquisition checks
    // the interrupted flag before the first attempt, so it throws
    // without acquiring even a free lock, and again after each park,
    // clearing the flag as InterruptedException requires. An
    // uninterruptible acquisition never touches the flag, so an
    // interrupt delivered while waiting stays set after lock()
    // returns, matching the JDK.
    pub fn acquire_reentrant_lock(&mut self, id: ObjectId, interruptible: bool, timeout: Option<std::time::Duration>) -> Result<bool, String> {
        let thread = self.current_thread_object();
        let key = crate::threading::thread_key();
        if interruptible && self.take_interrupted(thread) {
            return Err("java.lang.InterruptedException".to_string());
        }

        let deadline = timeout.map(|duration| std::time::Instant::now() + duration);
        loop {
            let barging = !self.lock_is_fair_state(id);
            if self.try_acquire_lock(id, thread, barging, 1)? {
                return Ok(true);
            }

            if let Some(deadline) = deadline {
                if std::time::Instant::now() >= deadline {
                    self.dequeue_lock_waiter(id, key);
                    return Ok(false);
                }
            }

            self.enqueue_lock_waiter(id, key, thread);
            let slice = match deadline {
                Some(deadline) => deadline.saturating_duration_since(std::time::Instant::now()).min(std::time::Duration::from_millis(1)),
                None => std::time::Duration::from_millis(1),
            };

            crate::threading::sleep_releasing(slice);
            if interruptible && self.take_interrupted(thread) {
                self.dequeue_lock_waiter(id, key);
                return Err("java.lang.InterruptedException".to_string());
            }
        }
    }

    pub fn try_reentrant_lock(&mut self, id: ObjectId) -> Result<bool, String> {
        let thread = self.current_thread_object();
        self.try_acquire_lock(id, thread, true, 1)
    }

    pub fn unlock_reentrant_lock(&mut self, id: ObjectId) -> Result<(), String> {
        let key = crate::threading::thread_key();
        let state = match self.reentrant_locks.get_mut(&id) {
            Some(state) if state.owner_key == key => state,
            _ => return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string()),
        };

        state.hold_count -= 1;
        if state.hold_count == 0 {
            state.owner_key = 0;
            state.owner_thread = 0;
        }

        Ok(())
    }

    pub fn lock_hold_count(&self, id: ObjectId) -> u32 {
        let key = crate::threading::thread_key();
        match self.reentrant_locks.get(&id) {
            Some(state) if state.owner_key == key => state.hold_count,
            _ => 0,
        }
    }

    pub fn lock_is_locked(&self, id: ObjectId) -> bool {
        self.reentrant_locks.get(&id).map_or(false, |state| state.owner_key != 0)
    }

    pub fn lock_is_fair(&self, id: ObjectId) -> bool {
        self.lock_is_fair_state(id)
    }

    pub fn lock_owner_thread(&self, id: ObjectId) -> ObjectId {
        self.reentrant_locks.get(&id).map_or(0, |state| state.owner_thread)
    }

    pub fn lock_queue_length(&self, id: ObjectId) -> usize {
        self.reentrant_locks.get(&id).map_or(0, |state| state.waiters.len())
    }

    pub fn lock_queued_threads(&self, id: ObjectId) -> Vec<ObjectId> {
        match self.reentrant_locks.get(&id) {
            Some(state) => state.waiters.iter().map(|(_, thread)| *thread).collect(),
            None => Vec::new(),
        }
    }

    pub fn lock_has_queued_thread(&self, id: ObjectId, thread: ObjectId) -> bool {
        self.reentrant_locks.get(&id).map_or(false, |state| state.waiters.iter().any(|(_, waiter)| *waiter == thread))
    }

    // Embedder budget abort cleanup, mirroring release_monitors: the
    // aborted thread will never unlock, so its locks and queue
    // tickets are dropped instead of wedging every later acquirer.
    // Ordinary guest thread death does not do this; a lock leaked by
    // a dead guest thread stays locked, as in Java.
    pub fn release_reentrant_locks(&mut self) {
        let key = crate::threading::thread_key();
        for state in self.reentrant_locks.values_mut() {
            if state.owner_key == key {
                state.owner_key = 0;
                state.owner_thread = 0;
                state.hold_count = 0;
            }

            state.waiters.retain(|(waiter_key, _)| *waiter_key != key);
        }

        for state in self.condition_states.values_mut() {
            state.waiters.retain(|waiter| waiter.key != key);
        }
    }

    pub fn new_lock_condition(&mut self, lock_id: ObjectId) -> ObjectId {
        let mut fields = InternalMap::default();
        fields.insert(FIELD_LOCK.to_string(), lock_id);
        let condition_id = self.heap.alloc(DalvikObject::Instance {
            class_name: intern_class_name("Ljava/util/concurrent/locks/AbstractQueuedSynchronizer$ConditionObject;"),
            fields: fields.into(),
        });

        self.condition_states.insert(condition_id, ConditionState { lock_id, waiters: VecDeque::new() });
        condition_id
    }

    fn condition_lock_id(&self, condition_id: ObjectId) -> Option<ObjectId> {
        self.condition_states.get(&condition_id).map(|state| state.lock_id)
    }

    pub fn condition_wait_queue_length(&self, lock_id: ObjectId, condition_id: ObjectId) -> Result<usize, String> {
        match self.condition_states.get(&condition_id) {
            Some(state) if state.lock_id == lock_id => Ok(state.waiters.len()),
            _ => Err("java.lang.IllegalArgumentException: not owner".to_string()),
        }
    }

    pub fn condition_waiting_threads(&self, lock_id: ObjectId, condition_id: ObjectId) -> Result<Vec<ObjectId>, String> {
        match self.condition_states.get(&condition_id) {
            Some(state) if state.lock_id == lock_id => Ok(state.waiters.iter().map(|waiter| waiter.thread).collect()),
            _ => Err("java.lang.IllegalArgumentException: not owner".to_string()),
        }
    }

    // Condition.await family: release the full hold count, park
    // until signal, timeout, or interrupt, then reacquire with the
    // same hold count before returning or throwing. A signal
    // transfers the waiter into the lock queue at signal time, so
    // fair ordering against later arrivals is preserved. An
    // interrupt that arrives before the signal wins and throws
    // after reacquisition with the flag cleared; an interrupt after
    // the signal leaves the flag set and the await returns normally.
    pub(crate) fn condition_await(&mut self, condition_id: ObjectId, timeout: Option<std::time::Duration>, interruptible: bool) -> Result<ConditionOutcome, String> {
        let lock_id = match self.condition_lock_id(condition_id) {
            Some(lock_id) => lock_id,
            None => return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string()),
        };

        let thread = self.current_thread_object();
        let key = crate::threading::thread_key();
        if interruptible && self.take_interrupted(thread) {
            return Err("java.lang.InterruptedException".to_string());
        }

        let saved_hold_count = self.lock_hold_count(lock_id);
        if saved_hold_count == 0 {
            return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string());
        }

        if let Some(state) = self.reentrant_locks.get_mut(&lock_id) {
            state.owner_key = 0;
            state.owner_thread = 0;
            state.hold_count = 0;
        }

        // awaitUninterruptibly parks again after an interrupt wakeup
        // with a fresh blocker, keeping its place in the condition
        // queue and leaving the interrupted flag set. Every other
        // await leaves the queue on the first wakeup.
        let signalled = loop {
            let blocker = crate::threading::Blocker::new();
            if let Some(state) = self.condition_states.get_mut(&condition_id) {
                match state.waiters.iter_mut().find(|waiter| waiter.key == key) {
                    Some(waiter) => waiter.blocker = Arc::clone(&blocker),
                    None => state.waiters.push_back(ConditionWaiter { key, thread, blocker: Arc::clone(&blocker) }),
                }
            }

            self.thread_blockers.insert(thread, Arc::clone(&blocker));
            blocker.block_releasing_gil(timeout);
            self.thread_blockers.remove(&thread);

            let signalled = match self.condition_states.get(&condition_id) {
                Some(state) => !state.waiters.iter().any(|waiter| waiter.key == key),
                None => true,
            };

            if signalled || interruptible {
                break signalled;
            }
        };

        if !signalled {
            if let Some(state) = self.condition_states.get_mut(&condition_id) {
                state.waiters.retain(|waiter| waiter.key != key);
            }
        }

        loop {
            let barging = !self.lock_is_fair_state(lock_id);
            if self.try_acquire_lock(lock_id, thread, barging, saved_hold_count)? {
                break;
            }

            self.enqueue_lock_waiter(lock_id, key, thread);
            crate::threading::sleep_releasing(std::time::Duration::from_millis(1));
        }

        if signalled {
            return Ok(ConditionOutcome::Signalled);
        }

        if interruptible && self.take_interrupted(thread) {
            return Ok(ConditionOutcome::Interrupted);
        }

        Ok(ConditionOutcome::Timeout)
    }

    pub fn condition_signal(&mut self, condition_id: ObjectId, all: bool) -> Result<(), String> {
        let lock_id = match self.condition_lock_id(condition_id) {
            Some(lock_id) => lock_id,
            None => return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string()),
        };

        if self.lock_hold_count(lock_id) == 0 {
            return Err("java.lang.IllegalMonitorStateException: current thread is not owner".to_string());
        }

        let mut woken: Vec<ConditionWaiter> = Vec::new();
        if let Some(state) = self.condition_states.get_mut(&condition_id) {
            if all {
                woken.extend(state.waiters.drain(..));
            } else if let Some(waiter) = state.waiters.pop_front() {
                woken.push(waiter);
            }
        }

        for waiter in woken {
            self.enqueue_lock_waiter(lock_id, waiter.key, waiter.thread);
            waiter.blocker.wake_notified();
        }

        Ok(())
    }

    pub fn effective_max_heap_bytes(&self) -> usize {
        if self.max_heap_bytes == 0 {
            DEFAULT_MAX_HEAP_BYTES
        } else {
            self.max_heap_bytes
        }
    }

    fn sync_heap_limit(&mut self) {
        self.heap.max_bytes = self.effective_max_heap_bytes();
    }

    fn raise_pending_oom(&mut self) {
        if self.pending_oom {
            return;
        }

        self.pending_oom = true;
        let saved_max = self.heap.max_bytes;
        self.heap.max_bytes = usize::MAX / 2;
        let msg_id = self.heap.alloc_string("Java heap space");
        let mut fields = InternalMap::default();
        fields.insert(FIELD_DETAIL_MESSAGE.to_string(), msg_id);
        let ex_id = self.heap.alloc(DalvikObject::Instance {
            class_name: intern_class_name("Ljava/lang/OutOfMemoryError;"),
            fields: fields.into(),
        });
        self.heap.max_bytes = saved_max;
        self.caught_exception = Some(ex_id);
        self.record_exception_trace(ex_id);
    }

    pub fn check_heap_limit(&mut self) -> Result<(), String> {
        self.sync_heap_limit();
        if self.gc_suppress == 0 {
            self.collect_garbage();
        }

        let limit = self.effective_max_heap_bytes();
        if self.heap.post_gc_bytes > limit {
            self.raise_pending_oom();
            return Err(format!("java.lang.OutOfMemoryError: Java heap space ({} bytes live, limit {} bytes)", self.heap.post_gc_bytes, limit));
        }

        self.pending_oom = false;
        self.heap.oom_pending = false;
        Ok(())
    }

    // Opt-in execution budget for embedders running untrusted dex.
    // None (the default) is unlimited and preserves existing
    // behavior exactly. With a limit, every interpreter checkpoint
    // (each 1024 backward branches or invokes) charges
    // BUDGET_CHECKPOINT_STEPS steps; exceeding the limit aborts the
    // running guest execution by panicking with
    // ExecutionBudgetExceeded, which also stops a tight infinite
    // loop that never allocates or calls out. The budget is shared
    // across guest threads of this Vm: whichever thread crosses it
    // is the one aborted. Blocking natives (socket/file I/O, monitor
    // waits) are not interrupted; the abort lands at the next
    // checkpoint after they return. Setting a budget resets the
    // step counter.
    pub fn profiler(&self) -> &VmProfiler {
        &self.profiler
    }

    pub fn is_class_initialized(&self, class_name: &str) -> bool {
        self.initialized_classes.contains(class_name)
    }

    pub fn exception_trace(&self, ex_id: ObjectId) -> Option<&[StackFrameInfo]> {
        self.exception_traces.get(&ex_id).map(Vec::as_slice)
    }

    pub fn set_execution_budget(&mut self, budget: Option<u64>) {
        self.execution_budget = budget;
        self.budget_steps = 0;
        self.budget_exceeded = false;
    }

    pub fn budget_steps_used(&self) -> u64 {
        self.budget_steps
    }

    pub fn budget_exceeded(&self) -> bool {
        self.budget_exceeded
    }

    pub fn weak_ref_count(&self) -> usize {
        self.weak_refs.len()
    }

    // Call on the executing thread after catching an
    // ExecutionBudgetExceeded panic, before reusing or dropping the
    // Vm. The unwind skipped the interpreter's frame pop and GIL
    // release; this clears the stale frames and execution state and
    // releases the GIL so other threads and Vms are not wedged.
    pub fn reset_after_budget_abort(&mut self) {
        self.call_stack.clear();
        self.caught_exception = None;
        self.gc_suppress = 0;
        self.budget_steps = 0;
        self.budget_exceeded = false;
        exec_reset();
        crate::threading::release_all();
    }

    fn budget_checkpoint(&mut self) {
        let Some(limit) = self.execution_budget else {
            return;
        };

        self.budget_steps = self.budget_steps.saturating_add(BUDGET_CHECKPOINT_STEPS);
        if self.budget_steps <= limit {
            return;
        }

        // Clear state the unwind would otherwise leave dangling:
        // call-stack frames point into register arenas of frames
        // that are about to unwind, and monitors held by this
        // thread would never be released.
        self.budget_exceeded = true;
        if self.profiling {
            eprintln!("budget abort stack (top last):");
            for frame in self.call_stack.iter().rev().take(25) {
                let info = unsafe { &*frame.info };
                eprintln!("  {}.{} pc={}", info.class_name(), info.method_name(), frame.pc);
            }
        }
        self.call_stack.clear();
        self.release_monitors();
        self.release_reentrant_locks();
        self.gc_suppress = 0;
        std::panic::panic_any(ExecutionBudgetExceeded { limit, steps: self.budget_steps });
    }

    // Native code that holds a guest object id in a Rust local across
    // a guest callback must pin it: the id is in no guest frame, and
    // the recent-allocation ring only covers a bounded window, so a
    // callback that allocates heavily can otherwise collect the very
    // iterator or entry the native loop is still using.
    pub(crate) fn pin_root(&mut self, id: ObjectId) {
        if id != 0 {
            self.pinned_roots.push(id);
        }
    }

    pub(crate) fn unpin_root(&mut self, id: ObjectId) {
        // Pins nest like a stack in native loops, so the common case
        // pops the top in O(1). Root order carries no meaning, so the
        // out-of-order fallback swap-removes instead of shifting.
        if self.pinned_roots.last() == Some(&id) {
            self.pinned_roots.pop();
        } else if let Some(pos) = self.pinned_roots.iter().rposition(|&pinned| pinned == id) {
            self.pinned_roots.swap_remove(pos);
        }
    }

    pub(crate) fn pin_checkpoint(&self) -> usize {
        self.pinned_roots.len()
    }

    pub(crate) fn unpin_to(&mut self, checkpoint: usize) {
        self.pinned_roots.truncate(checkpoint);
    }

    #[inline(always)]
    pub fn maybe_collect(&mut self) {
        self.budget_checkpoint();
        if self.gc_suppress == 0 {
            crate::threading::preempt_checkpoint();
        }
        self.sync_heap_limit();
        if self.gc_suppress > 0 {
            return;
        }

        let count_threshold = self.heap.post_gc_live.max(100_000);
        let byte_threshold = self.heap.post_gc_bytes.clamp(256 * 1024, 64 * 1024 * 1024).min(self.effective_max_heap_bytes() / 2).max(64 * 1024);
        let bytes_since_gc = self.heap.allocated_bytes.saturating_sub(self.heap.post_gc_bytes);
        if self.heap.allocs_since_gc < count_threshold && bytes_since_gc < byte_threshold && !self.heap.oom_pending {
            return;
        }

        self.collect_garbage();
        if self.heap.post_gc_bytes > self.effective_max_heap_bytes() {
            self.raise_pending_oom();
        } else {
            self.pending_oom = false;
            self.heap.oom_pending = false;
        }
    }


    pub fn collect_garbage(&mut self) {
        diag_inc(DIAG_GC_COLLECTIONS, 1);
        let n = self.heap.objects.len();
        let mut marked = std::mem::take(&mut self.gc_mark_buf);
        marked.clear();
        marked.resize(n, false);

        let mut weak_map_ids: Vec<ObjectId> = Vec::new();
        let mut stack: Vec<ObjectId> = std::mem::take(&mut self.gc_stack_buf);
        stack.clear();
        if stack.capacity() < self.heap.post_gc_live {
            stack.reserve(self.heap.post_gc_live - stack.capacity());
        }
        let soft_pressure = self.heap.allocated_bytes > self.effective_max_heap_bytes() * 3 / 4;
        macro_rules! push {
            ($id:expr, $stack:expr, $marked:expr) => {{
                let id = $id;
                if id != 0 && (id as usize) < n {
                    // SAFETY: id is bounds-checked against n, which is both marked.len() and heap.objects.len() for this collection.
                    unsafe {
                        if !*$marked.get_unchecked(id as usize) && self.heap.objects.get_unchecked(id as usize).is_some() {
                            *$marked.get_unchecked_mut(id as usize) = true;
                            $stack.push(id);
                        }
                    }
                }
            }};
        }

        for &id in &self.pinned_roots {
            push!(id, &mut stack, &mut marked);
        }
        for fields in self.static_fields.values() {
            for &v in fields.values() {
                push!(v as u32, &mut stack, &mut marked);
            }
        }
        for &v in &self.static_slots {
            push!(v as u32, &mut stack, &mut marked);
        }
        // Interned strings, class objects and the valueOf cache are
        // weak caches, not roots: an entry the program still holds is
        // reachable through that reference and marks normally, and an
        // entry nobody holds can collect and be recreated on demand
        // without breaking identity. Rooting them pinned every string
        // ever interned for the life of the VM; dead entries are
        // pruned in the sweep below. Baked const-string and
        // const-class ids in loaded dex tables are roots, like
        // literals of loaded classes in a real VM: the interpreter
        // reads those ids directly, so collecting one would hand a
        // later const-string a reused id for a different object.
        for dex in &self.dex_files {
            for cell in dex.interned_string_ids.iter().chain(dex.class_object_ids.iter()) {
                push!(cell.load(std::sync::atomic::Ordering::Relaxed), &mut stack, &mut marked);
            }
        }
        for &id in self.heap.integer_cache.iter() {
            if id != 0 {
                push!(id, &mut stack, &mut marked);
            }
        }
        if self.heap.empty_iterator_id != 0 {
            push!(self.heap.empty_iterator_id, &mut stack, &mut marked);
        }

        for ids in self.enum_values.values() {
            for &id in ids {
                push!(id, &mut stack, &mut marked);
            }
        }

        for &id in self.monitors.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for &id in self.monitor_waiters.keys() {
            push!(id, &mut stack, &mut marked);
        }
        for &id in self.wait_sets.keys() {
            push!(id, &mut stack, &mut marked);
        }
        // A locked or contended lock and a condition with waiters are
        // roots, with their owner and waiter threads. An unlocked,
        // uncontended lock is not rooted by its state entry, so
        // unreachable locks still collect and their entries drop in
        // the sweep retain below.
        for (&id, state) in &self.reentrant_locks {
            if state.owner_key != 0 || !state.waiters.is_empty() {
                push!(id, &mut stack, &mut marked);
            }

            push!(state.owner_thread, &mut stack, &mut marked);
            for &(_, thread) in &state.waiters {
                push!(thread, &mut stack, &mut marked);
            }
        }
        for (&id, state) in &self.condition_states {
            if !state.waiters.is_empty() {
                push!(id, &mut stack, &mut marked);
                push!(state.lock_id, &mut stack, &mut marked);
            }

            for waiter in &state.waiters {
                push!(waiter.thread, &mut stack, &mut marked);
            }
        }
        for &id in self.thread_blockers.keys() {
            push!(id, &mut stack, &mut marked);
        }
        push!(crate::threading::current_thread(), &mut stack, &mut marked);
        // Only guest threads are roots this way. Matching any
        // instance with alive/started fields pinned unrelated
        // objects that happen to carry those field names. The scan
        // reads the dense receiver-word array and only touches the
        // object itself for exact Thread class ids.
        let thread_class_id = intern_class_id("Ljava/lang/Thread;");
        for (id, word) in self.heap.receiver_words.iter().enumerate().skip(1) {
            if *word as u32 != thread_class_id {
                continue;
            }

            if let Some(Some(DalvikObject::Instance { class_name, fields })) = self.heap.objects.get(id) {
                if *class_name == "Ljava/lang/Thread;" && fields.get(FIELD_ALIVE).copied().unwrap_or(0) != 0 && fields.get("started").copied().unwrap_or(0) != 0 {
                    push!(id as ObjectId, &mut stack, &mut marked);
                }
            }
        }
        if let Some(id) = self.caught_exception {
            push!(id, &mut stack, &mut marked);
        }
        push!(self.return_val as u32, &mut stack, &mut marked);
        for frame in &self.call_stack {
            push!(frame.sync_monitor, &mut stack, &mut marked);
        }
        for state in self.exec_states.values() {
            if let Some(id) = state.caught_exception {
                push!(id, &mut stack, &mut marked);
            }
            push!(state.return_val as u32, &mut stack, &mut marked);
            for frame in &state.call_stack {
                push!(frame.sync_monitor, &mut stack, &mut marked);
            }
        }

        let recent_budget = (self.effective_max_heap_bytes() / 8).min(8 * 1024 * 1024).max(64 * 1024);
        let mut recent_bytes = 0usize;
        for back in 1..=self.heap.recent.len() {
            let id = self.heap.recent[(self.heap.recent_idx + self.heap.recent.len() - back) % self.heap.recent.len()];
            if id == 0 || marked.get(id as usize).copied().unwrap_or(false) {
                continue;
            }

            let bytes = self.heap.get(id).map_or(0, approx_object_bytes);
            if recent_bytes + bytes > recent_budget && recent_bytes > 0 {
                continue;
            }

            recent_bytes += bytes;
            push!(id, &mut stack, &mut marked);
        }
        for frame in self.call_stack.iter().chain(self.exec_states.values().flat_map(|state| state.call_stack.iter())) {
            if frame.reg_len == 0 {
                continue;
            }

            // SAFETY: Frame reg_ptr/reg_len describe a live frame register allocation (arena chunk, boxed and never moved or freed, or a suspended thread's stack). GC runs under the GIL, so no thread mutates those registers concurrently.
            let regs = unsafe { std::slice::from_raw_parts(frame.reg_ptr as *const u32, frame.reg_len as usize) };
            for &id in regs {
                push!(id, &mut stack, &mut marked);
            }
        }

        loop {
        while let Some(id) = stack.pop() {
            if let Some(obj) = &self.heap.objects[id as usize] {
                match obj {
                    DalvikObject::Instance { fields, .. } => {
                        // SAFETY: id came off the mark stack, so it was bounds-checked against the heap arrays when pushed.
                        let flags = (unsafe { *self.heap.receiver_words.get_unchecked(id as usize) } >> 32) as u8;
                        let weak_referent = if flags & (WEAK_REF_FLAG | 32) != 0 || (soft_pressure && flags & SOFT_REF_FLAG != 0) {
                            fields.get("java/lang/ref/referent").copied().unwrap_or(0)
                        } else {
                            0
                        };

                        if weak_referent == 0 {
                            match &fields.extra {
                                ExtraFields::Empty => {}
                                ExtraFields::One(_, child) => push!(*child, &mut stack, &mut marked),
                                ExtraFields::Many(map) => {
                                    for &child in map.values() {
                                        push!(child, &mut stack, &mut marked);
                                    }
                                }
                            }
                        } else {
                            for (name, &child) in fields.iter() {
                                if name == "java/lang/ref/referent" {
                                    continue;
                                }

                                push!(child, &mut stack, &mut marked);
                            }
                        }

                        let referent_slot = if weak_referent != 0 {
                            fields.layout.as_ref().and_then(|layout| layout.name_slots.get("java/lang/ref/referent").copied()).map(|slot| slot as usize)
                        } else {
                            None
                        };
                        // Declared slots mark by reference mask when a
                        // layout is attached: primitive slots hold
                        // values, not ids. No layout means the native
                        // homes are unclassified, so stay conservative.
                        // Store paths verify opcode against field type
                        // at bake time, so a reference cannot hide in
                        // a primitive slot through guest code.
                        match fields.layout {
                            Some(layout) => {
                                for (word_idx, &word) in layout.ref_mask.iter().enumerate() {
                                    let mut bits = word;
                                    while bits != 0 {
                                        let slot = word_idx * 64 + bits.trailing_zeros() as usize;
                                        bits &= bits - 1;
                                        if Some(slot) == referent_slot {
                                            continue;
                                        }
                                        if let Some(child) = fields.declared.get_slot(slot) {
                                            push!(child, &mut stack, &mut marked);
                                        }
                                    }
                                }
                            }
                            None => {
                                for (slot, &child) in fields.declared.iter().enumerate() {
                                    if Some(slot) == referent_slot {
                                        continue;
                                    }
                                    push!(child, &mut stack, &mut marked);
                                }
                            }
                        }

                        if let Some(coll) = &fields.coll {
                            push!(coll.comparator, &mut stack, &mut marked);
                            for &child in &coll.elems {
                                push!(child, &mut stack, &mut marked);
                            }
                            if coll.weak_keys {
                                if coll.kind == CollKind::Map {
                                    weak_map_ids.push(id);
                                }
                            } else {
                                for &child in &coll.keys {
                                    push!(child, &mut stack, &mut marked);
                                }
                            }

                            for &child in &coll.vals {
                                push!(child, &mut stack, &mut marked);
                            }
                        }
                    }

                    DalvikObject::Array { data: ArrayData::Object(ids), .. } => {
                        for &child in ids {
                            push!(child, &mut stack, &mut marked);
                        }
                    }

                    DalvikObject::Native(NativeResource::Stream(ids)) => {
                        for &child in ids {
                            push!(child, &mut stack, &mut marked);
                        }
                    }

                    _ => {}
                }
            }
        }

        let mut rescues: Vec<ObjectId> = Vec::new();
        let weak_refs = std::mem::take(&mut self.weak_refs);
        for ref_id in weak_refs {
            if !marked.get(ref_id as usize).copied().unwrap_or(false) {
                continue;
            }

            let (referent, queue, enqueued) = match self.heap.get(ref_id) {
                Some(DalvikObject::Instance { fields, .. }) => (
                    fields.get("java/lang/ref/referent").copied().unwrap_or(0),
                    fields.get("java/lang/ref/queue").copied().unwrap_or(0),
                    fields.get("java/lang/ref/enqueued").copied().unwrap_or(0),
                ),
                _ => (0, 0, 0),
            };

            if referent == 0 {
                // Cleared already, by guest code or an earlier
                // collection. Nothing left to watch; drop the
                // registration instead of retaining it forever.
                continue;
            }
            if marked.get(referent as usize).copied().unwrap_or(false) {
                self.weak_refs.push(ref_id);
                continue;
            }
            let is_phantom = self.heap.has_object_flag(ref_id, 32);
            let is_soft = self.heap.has_object_flag(ref_id, 16);
            if is_soft && !soft_pressure {
                rescues.push(referent);
                self.weak_refs.push(ref_id);
                continue;
            }
            if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(ref_id) {
                if !is_phantom {
                    fields.insert("java/lang/ref/referent".to_string(), 0);
                }
                if queue != 0 && enqueued == 0 {
                    fields.insert("java/lang/ref/enqueued".to_string(), 1);
                }
            }

            if queue != 0 && enqueued == 0 && marked.get(queue as usize).copied().unwrap_or(false) {
                if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(queue) {
                    let count = fields.get("java/lang/ref/queue_count").copied().unwrap_or(0);
                    fields.insert(format!("java/lang/ref/queue_{}", count), ref_id);
                    fields.insert("java/lang/ref/queue_count".to_string(), count + 1);
                }
            }
            if is_phantom {
                rescues.push(referent);
            }
        }
        if rescues.is_empty() {
            break;
        }
        for referent in rescues {
            if referent != 0 && (referent as usize) < n && !marked[referent as usize] && self.heap.objects[referent as usize].is_some() {
                marked[referent as usize] = true;
                stack.push(referent);
            }
        }
        }

        for id in weak_map_ids {
            if let Some(DalvikObject::Instance { fields, .. }) = &mut self.heap.objects[id as usize] {
                if let Some(coll) = &mut fields.coll {
                    let old_keys_len = coll.keys.len();
                    let old_hash_len = coll.entry_hashes.len();
                    let hashes_known = coll.hashes_dirty || old_hash_len == old_keys_len;
                    let mut write = 0usize;
                    let mut hash_write = 0usize;
                    for read in 0..coll.keys.len() {
                        let key = coll.keys[read];
                        if key == 0 || marked.get(key as usize).copied().unwrap_or(false) {
                            coll.keys[write] = key;
                            coll.vals[write] = coll.vals[read];
                            if read < old_hash_len {
                                coll.entry_hashes[write] = coll.entry_hashes[read];
                                hash_write += 1;
                            }
                            write += 1;
                        }
                    }

                    if write != old_keys_len {
                        coll.bump_version();
                        coll.keys.truncate(write);
                        coll.vals.truncate(write);
                        if hashes_known {
                            coll.entry_hashes.truncate(hash_write);
                            coll.hashes_dirty = hash_write < write;
                        } else {
                            coll.entry_hashes.clear();
                            coll.hashes_dirty = false;
                        }
                        coll.rebuild_buckets();
                    }
                }
            }
        }

        let mut live = 0usize;
        let mut dead = 0usize;
        let mut live_bytes = 0usize;
        for id in 1..n {
            if self.heap.objects[id].is_some() {
                if marked[id] {
                    live += 1;
                    live_bytes += approx_object_bytes(self.heap.objects[id].as_ref().unwrap());
                } else {
                    dead += 1;
                    self.heap.objects[id] = None;
                    self.heap.string_meta[id] = 0;
                    self.heap.free_list.push(id as u32);
                }
            }
        }

        self.heap.live_count = live;
        self.heap.post_gc_live = live;
        self.heap.allocs_since_gc = 0;
        self.heap.allocated_bytes = live_bytes;
        self.heap.post_gc_bytes = live_bytes;
        if dead > 0 {
            self.interned_strings.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.interned_overflow.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.heap.class_objects.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            self.heap.valueof_cache.retain(|_, id| marked.get(*id as usize).copied().unwrap_or(false));
            for id in &mut self.heap.class_object_by_id {
                if *id != 0 && !marked.get(*id as usize).copied().unwrap_or(false) {
                    *id = 0;
                }
            }
            self.exception_traces.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.open_files.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.monitors.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.monitor_waiters.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.wait_sets.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
            self.reentrant_locks.retain(|id, state| marked.get(*id as usize).copied().unwrap_or(false) || state.owner_key != 0 || !state.waiters.is_empty());
            self.condition_states.retain(|id, state| marked.get(*id as usize).copied().unwrap_or(false) || !state.waiters.is_empty());
            self.thread_blockers.retain(|id, _| marked.get(*id as usize).copied().unwrap_or(false));
        }
        self.gc_mark_buf = marked;
        self.gc_stack_buf = stack;
    }

    fn take_coll(&mut self, id: ObjectId, kind: CollKind) -> Box<CollState> {
        match self.heap.get_mut(id) {
            Some(DalvikObject::Instance { fields, .. }) => {
                let mut coll = fields.coll.take().unwrap_or_default();
                if coll.kind != kind {
                    coll.ensured = false;
                }
                coll.kind = kind;
                coll
            }

            _ => Box::new(CollState { kind, ..CollState::default() }),
        }
    }

    fn put_coll(&mut self, id: ObjectId, coll: Box<CollState>) {
        if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(id) {
            fields.coll = Some(coll);
            if !fields.extra.is_empty() {
                fields.remove_extra(FIELD_SIZE);
            }
        }
    }

    fn coll_class_meta(&mut self, class_name: &'static str) -> u8 {
        let key = (class_name.as_ptr() as usize, class_name.len());
        if let Some(meta) = self.coll_meta_cache.get(&key) {
            return *meta;
        }

        let mut meta = 0u8;
        if class_name.contains("IdentityHashMap") {
            meta |= 1;
        }
        if class_name.contains("TreeMap") || class_name.contains("ConcurrentSkipListMap") {
            meta |= 4;
        }
        if class_name.contains("EnumMap") {
            meta |= 8;
        }
        if class_name.contains("TreeSet") || class_name.contains("ConcurrentSkipListSet") {
            meta |= 16;
        }
        if class_name.contains("EnumSet") {
            meta |= 32;
        }
        let mut current = class_name.to_string();
        loop {
            if current == "Ljava/util/WeakHashMap;" {
                meta |= 2;
                break;
            }
            let next = self.dex_files.iter().find_map(|dex| {
                dex.find_class(current.as_str()).and_then(|def| {
                    if def.superclass_idx == 0 || def.superclass_idx == 0xffffffff {
                        None
                    } else {
                        dex.get_type_name(def.superclass_idx).map(|name| name.to_string())
                    }
                })
            });
            match next {
                Some(name) if name != current => current = name,
                _ => break,
            }
        }

        self.coll_meta_cache.insert(key, meta);
        meta
    }

    pub fn ensure_map(&mut self, id: ObjectId) {
        if let Some(coll) = self.heap.coll(id) {
            if coll.ensured && coll.kind == CollKind::Map && !coll.hashes_dirty && coll.entry_hashes.len() == coll.keys.len() {
                if coll.sorted {
                    let comparator = match self.heap.get(id) {
                        Some(DalvikObject::Instance { fields, .. }) => fields.get(FIELD_COMPARATOR).copied().unwrap_or(0),
                        _ => 0,
                    };

                    if comparator != 0 {
                        if let Some(coll) = self.heap.coll_mut(id) {
                            coll.comparator = comparator;
                        }
                    }
                }

                return;
            }
        }

        let (class_name, comparator) = match self.heap.get(id) {
            Some(DalvikObject::Instance { class_name, fields }) => (*class_name, fields.get(FIELD_COMPARATOR).copied().unwrap_or(0)),
            _ => return,
        };

        let (existed, old_kind, was_ensured) = self.heap.coll(id).map_or((false, CollKind::Map, false), |c| (true, c.kind, c.ensured));
        let mut coll = self.take_coll(id, CollKind::Map);

        if was_ensured && old_kind == CollKind::Map {
            // Class-derived metadata is already set from the first
            // ensure; only the comparator field can have moved.
            if coll.sorted && comparator != 0 {
                coll.comparator = comparator;
            }
        } else {
            let meta = self.coll_class_meta(class_name);
            coll.is_identity = meta & 1 != 0;
            coll.weak_keys = meta & 2 != 0;
            if meta & 4 != 0 {
                coll.sorted = true;
                if comparator != 0 {
                    coll.comparator = comparator;
                }
            }
            if meta & 8 != 0 {
                coll.sorted = true;
                coll.enum_keys = true;
            }
        }

        // A dirty hash prefix is trusted and only its tail is
        // computed; synced hashes need nothing; anything else (a
        // kind change, or a desync no maintained path marked) is
        // recomputed from scratch.
        let entries_len = coll.keys.len();
        let prefix = if existed && old_kind == CollKind::Map && coll.hashes_dirty && coll.entry_hashes.len() < entries_len {
            coll.entry_hashes.len()
        } else if existed && old_kind == CollKind::Map && !coll.hashes_dirty && coll.entry_hashes.len() == entries_len {
            entries_len
        } else {
            0
        };

        let mut reordered = false;
        if prefix < entries_len {
            self.gc_suppress += 1;
            coll.entry_hashes.truncate(prefix);
            for idx in prefix..entries_len {
                let key = coll.keys[idx];
                let hash = coll.map_hash_key(self, key);
                coll.entry_hashes.push(hash);
            }

            if coll.sorted {
                let mut order: Vec<usize> = (0..coll.keys.len()).collect();
                order.sort_by(|&a, &b| coll.map_compare_keys(self, coll.keys[a], coll.keys[b]).cmp(&0));
                reordered = order.iter().enumerate().any(|(idx, &src)| idx != src);
                if reordered {
                    let keys = std::mem::take(&mut coll.keys);
                    let vals = std::mem::take(&mut coll.vals);
                    let hashes = std::mem::take(&mut coll.entry_hashes);
                    coll.keys = order.iter().map(|&i| keys[i]).collect();
                    coll.vals = order.iter().map(|&i| vals[i]).collect();
                    coll.entry_hashes = order.iter().map(|&i| hashes[i]).collect();
                }
                coll.buckets.clear();
            } else {
                coll.rebuild_buckets();
            }

            self.gc_suppress -= 1;
        }

        coll.entry_hashes.truncate(entries_len);
        coll.hashes_dirty = false;
        coll.ensured = true;
        // Ensuring alone is not a content change: backed views keep
        // their sync stamp unless the kind changed under them or
        // sorting actually moved entries.
        if (existed && old_kind != CollKind::Map) || reordered {
            coll.bump_version();
        }
        self.put_coll(id, coll);
    }

    pub fn ensure_set(&mut self, id: ObjectId) {
        if let Some(coll) = self.heap.coll(id) {
            if coll.ensured && coll.kind == CollKind::Set && !coll.hashes_dirty && coll.entry_hashes.len() == coll.elems.len() {
                if coll.sorted {
                    let comparator = match self.heap.get(id) {
                        Some(DalvikObject::Instance { fields, .. }) => fields.get(FIELD_COMPARATOR).copied().unwrap_or(0),
                        _ => 0,
                    };

                    if comparator != 0 {
                        if let Some(coll) = self.heap.coll_mut(id) {
                            coll.comparator = comparator;
                        }
                    }
                }

                return;
            }
        }

        let (class_name, comparator, identity_set, sorted_set) = match self.heap.get(id) {
            Some(DalvikObject::Instance { class_name, fields }) => (
                *class_name,
                fields.get(FIELD_COMPARATOR).copied().unwrap_or(0),
                fields.get(FIELD_IDENTITY_SET).copied().unwrap_or(0) != 0,
                fields.get(FIELD_SORTED_SET).copied().unwrap_or(0) != 0,
            ),
            _ => return,
        };

        let (existed, old_kind, was_ensured) = self.heap.coll(id).map_or((false, CollKind::Set, false), |c| (true, c.kind, c.ensured));
        let mut coll = self.take_coll(id, CollKind::Set);

        if was_ensured && old_kind == CollKind::Set {
            if coll.sorted && comparator != 0 {
                coll.comparator = comparator;
            }
        } else {
            if identity_set {
                coll.is_identity = true;
            }

            let meta = self.coll_class_meta(class_name);
            if sorted_set || meta & 16 != 0 {
                coll.sorted = true;
                if comparator != 0 {
                    coll.comparator = comparator;
                }
            }
            if meta & 32 != 0 {
                coll.sorted = true;
                coll.enum_keys = true;
            }
        }

        let entries_len = coll.elems.len();
        let prefix = if existed && old_kind == CollKind::Set && coll.hashes_dirty && coll.entry_hashes.len() < entries_len {
            coll.entry_hashes.len()
        } else if existed && old_kind == CollKind::Set && !coll.hashes_dirty && coll.entry_hashes.len() == entries_len {
            entries_len
        } else {
            0
        };

        let mut reordered = false;
        if prefix < entries_len {
            self.gc_suppress += 1;
            coll.entry_hashes.truncate(prefix);
            for idx in prefix..entries_len {
                let elem = coll.elems[idx];
                let hash = coll.set_hash_elem(self, elem);
                coll.entry_hashes.push(hash);
            }

            if coll.sorted {
                let mut order: Vec<usize> = (0..coll.elems.len()).collect();
                order.sort_by(|&a, &b| coll.set_compare_elems(self, coll.elems[a], coll.elems[b]).cmp(&0));
                reordered = order.iter().enumerate().any(|(idx, &src)| idx != src);
                if reordered {
                    let elems = std::mem::take(&mut coll.elems);
                    let hashes = std::mem::take(&mut coll.entry_hashes);
                    coll.elems = order.iter().map(|&i| elems[i]).collect();
                    coll.entry_hashes = order.iter().map(|&i| hashes[i]).collect();
                }
                coll.buckets.clear();
            } else {
                coll.rebuild_buckets();
            }

            self.gc_suppress -= 1;
        }

        coll.entry_hashes.truncate(entries_len);
        coll.hashes_dirty = false;
        coll.ensured = true;
        if (existed && old_kind != CollKind::Set) || reordered {
            coll.bump_version();
        }
        self.put_coll(id, coll);
    }

    pub fn key_overrides(&mut self, class_name: &str) -> (bool, bool) {
        if let Some(&v) = self.key_override_cache.get(class_name) {
            return v;
        }

        let clean = crate::native::common::clean_class_name(class_name).to_string();
        let hash = self.find_method(&clean, METHOD_HASH_CODE, Some("()I")).is_some();
        let eq = self.find_method(&clean, METHOD_EQUALS, Some("(Ljava/lang/Object;)Z")).is_some();
        let v = (hash, eq);
        self.key_override_cache.insert(class_name.to_string(), v);

        v
    }

    pub fn key_overrides_for(&mut self, key: ObjectId) -> (bool, bool, u8) {
        let class_id = self.heap.class_id(key);
        if class_id != 0 {
            if let Some(&Some(v)) = self.key_override_by_id.get(class_id as usize) {
                return v;
            }
        }

        let class_name = match self.heap.get(key) {
            Some(DalvikObject::Instance { class_name, .. }) => *class_name,
            _ => return (false, false, 0),
        };

        let (hash, eq) = self.key_overrides(&class_name);
        let clean = crate::native::common::clean_class_name(&class_name);
        let kind = if matches!(clean, "java/util/AbstractMap$SimpleEntry" | "java/util/AbstractMap$SimpleImmutableEntry") {
            1
        } else if matches!(clean, "java/lang/Boolean" | "java/lang/Byte" | "java/lang/Character" | "java/lang/Short" | "java/lang/Integer" | "java/lang/Long" | "java/lang/Float" | "java/lang/Double" | "java/util/jar/Attributes$Name") {
            2
        } else {
            0
        };

        let v = (hash, eq, kind);
        if class_id != 0 {
            if class_id as usize >= self.key_override_by_id.len() {
                self.key_override_by_id.resize(class_id as usize + 1, None);
            }
            self.key_override_by_id[class_id as usize] = Some(v);
        }

        v
    }

    pub fn key_compare(&mut self, comparator: u32, a: u32, b: u32) -> i32 {
        diag_inc(DIAG_KEY_COMPARE, 1);
        if a == b {
            return 0;
        }
        if a == 0 {
            return -1;
        }
        if b == 0 {
            return 1;
        }
        if comparator != 0 {
            return crate::interp::invoke_instance_method(self, comparator, "compare", &[a, b]).map(|v| v as u32 as i32).unwrap_or(0);
        }

        let pair = match (self.heap.get(a), self.heap.get(b)) {
            (Some(DalvikObject::String(x)), Some(DalvikObject::String(y))) => Some(x.cmp(y)),
            _ => None,
        };

        if let Some(ord) = pair {
            return match ord {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
        }

        let class_id = self.heap.class_id(a);
        let nums = if class_id != 0 && class_id == self.heap.class_id(b) {
            let kind = wrapper_kind(class_id);

            match (kind, self.heap.get(a), self.heap.get(b)) {
                (Some(kind), Some(DalvikObject::Instance { fields: fa, .. }), Some(DalvikObject::Instance { fields: fb, .. })) => match kind {
                    0..=4 => {
                        let x = fa.value_field();
                        let y = fb.value_field();
                        let (sx, sy) = match kind {
                            1 => (x as u8 as i8 as i64, y as u8 as i8 as i64),
                            3 => (x as u16 as i16 as i64, y as u16 as i16 as i64),
                            2 => (x as i64, y as i64),
                            _ => (x as i32 as i64, y as i32 as i64),
                        };

                        Some(sx.cmp(&sy))
                    }

                    5 => Some((fa.wrapper_wide() as i64).cmp(&(fb.wrapper_wide() as i64))),
                    6 => Some(crate::native::common::java_float_cmp(f32::from_bits(fa.value_field()), f32::from_bits(fb.value_field()))),
                    _ => Some(crate::native::common::java_double_cmp(f64::from_bits(fa.wrapper_wide()), f64::from_bits(fb.wrapper_wide()))),
                },

                _ => None,
            }
        } else {
            None
        };

        if let Some(ord) = nums {
            return match ord {
                std::cmp::Ordering::Less => -1,
                std::cmp::Ordering::Equal => 0,
                std::cmp::Ordering::Greater => 1,
            };
        }

crate::interp::invoke_instance_method(self, a, METHOD_COMPARE_TO, &[b]).map(|v| v as u32 as i32).unwrap_or(0)
    }

    pub fn key_hash(&mut self, key: ObjectId) -> u32 {
        diag_inc(DIAG_KEY_HASH, 1);
        if key == 0 {
            return 0;
        }
        if let Some((_, hash, _)) = self.heap.string_meta(key) {
            return hash as u32;
        }
        let fields = match self.heap.get(key) {
            Some(DalvikObject::Instance { fields, .. }) => fields,
            _ => return crate::native::common::object_hash_heap(&self.heap, key),
        };

        if let Some(kind) = wrapper_kind(self.heap.class_id(key)) {
            return match kind {
                0 => if fields.value_field() != 0 { 1231 } else { 1237 },
                1 => (fields.value_field() as u8 as i8 as i32) as u32,
                3 => (fields.value_field() as u16 as i16 as i32) as u32,
                5 => {
                    let wide = fields.wrapper_wide();
                    (wide ^ (wide >> 32)) as u32
                }
                6 => crate::native::common::java_float_bits(f32::from_bits(fields.value_field())),
                7 => {
                    let bits = crate::native::common::java_double_bits(f64::from_bits(fields.wrapper_wide()));
                    (bits ^ (bits >> 32)) as u32
                }
                _ => fields.value_field(),
            };
        }

        let (hash_overridden, _, kind) = self.key_overrides_for(key);
        match kind {
            1 => {
                let (entry_key, entry_value, _) = match self.heap.get(key) {
                    Some(DalvikObject::Instance { fields, .. }) => fields.entry_parts(),
                    _ => (0, 0, 0),
                };

                crate::native::common::object_hash_heap(&self.heap, entry_key) ^ crate::native::common::object_hash_heap(&self.heap, entry_value)
            }

            2 => crate::native::common::object_hash_heap(&self.heap, key),
            _ if hash_overridden => match crate::interp::invoke_instance_method(self, key, METHOD_HASH_CODE, &[]) {
                Ok(v) => v as u32,
                Err(_) => (key as u64).wrapping_mul(0x9E3779B9) as u32,
            },
            _ => (key as u64).wrapping_mul(0x9E3779B9) as u32,
        }
    }

    pub fn key_equals(&mut self, a: ObjectId, b: ObjectId) -> bool {
        diag_inc(DIAG_KEY_EQUALS, 1);
        if a == b {
            return true;
        }
        if a == 0 || b == 0 {
            return false;
        }
        let class_id = self.heap.class_id(a);
        if class_id != 0 && class_id == self.heap.class_id(b)
            && let Some(kind) = wrapper_kind(class_id)
            && let (Some(DalvikObject::Instance { fields: fa, .. }), Some(DalvikObject::Instance { fields: fb, .. })) = (self.heap.get(a), self.heap.get(b))
        {
            return match kind {
                5 => fa.wrapper_wide() == fb.wrapper_wide(),
                6 => crate::native::common::java_float_bits(f32::from_bits(fa.value_field())) == crate::native::common::java_float_bits(f32::from_bits(fb.value_field())),
                7 => crate::native::common::java_double_bits(f64::from_bits(fa.wrapper_wide())) == crate::native::common::java_double_bits(f64::from_bits(fb.wrapper_wide())),
                _ => fa.value_field() == fb.value_field(),
            };
        }
        if let (Some(DalvikObject::String(x)), Some(DalvikObject::String(y))) = (self.heap.get(a), self.heap.get(b)) {
            return x == y;
        }
        if self.heap.get_string(a).is_some() || self.heap.get_string(b).is_some() {
            return crate::native::common::objects_equal_heap(&self.heap, a, b);
        }
        if matches!(self.heap.get(a), Some(DalvikObject::Instance { .. })) {
            let (_, eq_overridden, kind) = self.key_overrides_for(a);

            if kind == 1 {
                let entry_parts = |id: ObjectId| match self.heap.get(id) {
                    Some(DalvikObject::Instance { class_name, fields })
                        if matches!(crate::native::common::clean_class_name(class_name), "java/util/AbstractMap$SimpleEntry" | "java/util/AbstractMap$SimpleImmutableEntry") =>
                    {
                        let (k, v, _) = fields.entry_parts();
                        Some((k, v))
                    }
                    _ => None,
                };

                return match (entry_parts(a), entry_parts(b)) {
                    (Some((ak, av)), Some((bk, bv))) => self.key_equals(ak, bk) && self.key_equals(av, bv),
                    _ => false,
                };
            }
            if kind == 2 {
                return crate::native::common::objects_equal_heap(&self.heap, a, b);
            }
            if eq_overridden {
                return match crate::interp::invoke_instance_method(self, a, METHOD_EQUALS, &[b]) {
                    Ok(v) => v != 0,
                    Err(_) => false,
                };
            }
        }

        false
    }

    pub fn map_put(&mut self, this_id: ObjectId, key_id: ObjectId, val_id: ObjectId) -> Option<ObjectId> {
        if let Some((found, hash)) = self.coll_string_lookup_hashed(this_id, key_id, CollKind::Map) {
            if let Some(coll) = self.heap.coll_mut(this_id) {
                return match found {
                    Some(idx) => {
                        let old = coll.vals[idx];
                        if old != val_id {
                            coll.bump_version();
                            coll.vals[idx] = val_id;
                        }
                        Some(old)
                    }

                    None => {
                        coll.bump_version();
                        let idx = coll.keys.len();
                        coll.keys.push(key_id);
                        coll.vals.push(val_id);
                        coll.bucket_push(hash, idx);
                        coll.entry_hashes.push(hash);

                        None
                    }
                };
            }
        }

        if let Some(found) = self.coll_sorted_string_search(this_id, key_id, CollKind::Map) {
            let hash = self.heap.string_meta(key_id).map(|meta| meta.1 as u32).unwrap_or(0);
            if let Some(coll) = self.heap.coll_mut(this_id) {
                return match found {
                    Ok(idx) => {
                        let old = coll.vals[idx];
                        if old != val_id {
                            coll.bump_version();
                            coll.vals[idx] = val_id;
                        }
                        Some(old)
                    }

                    Err(pos) => {
                        coll.bump_version();
                        coll.keys.insert(pos, key_id);
                        coll.vals.insert(pos, val_id);
                        coll.entry_hashes.insert(pos, hash);

                        None
                    }
                };
            }
        }

        self.ensure_map(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Map);
        let (old, _) = coll.map_put_state(self, key_id, val_id);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        old
    }

    pub fn map_put_if_absent(&mut self, this_id: ObjectId, key_id: ObjectId, val_id: ObjectId) -> Option<ObjectId> {
        if let Some(hash) = self.heap.string_meta(key_id).map(|meta| meta.1 as u32) {
            if let Some(coll) = self.heap.coll(this_id) {
                match self.coll_string_lookup_in(coll, key_id, hash, CollKind::Map) {
                    Some(Some(idx)) => return coll.vals.get(idx).copied(),
                    Some(None) => {
                        if let Some(coll) = self.heap.coll_mut(this_id) {
                            coll.bump_version();
                            let idx = coll.keys.len();
                            coll.keys.push(key_id);
                            coll.vals.push(val_id);
                            coll.bucket_push(hash, idx);
                            coll.entry_hashes.push(hash);

                            return None;
                        }
                    }

                    None => {}
                }
            }
        }

        self.ensure_map(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Map);
        let (existing, _) = coll.map_put_if_absent_state(self, key_id, val_id);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        existing
    }

    #[inline(always)]
    fn coll_string_lookup(&mut self, this_id: ObjectId, key_id: ObjectId, kind: CollKind) -> Option<Option<usize>> {
        self.coll_string_lookup_hashed(this_id, key_id, kind).map(|(found, _)| found)
    }

    #[inline(always)]
    fn coll_string_lookup_hashed(&mut self, this_id: ObjectId, key_id: ObjectId, kind: CollKind) -> Option<(Option<usize>, u32)> {
        let hash = self.heap.string_meta(key_id)?.1 as u32;
        let coll = self.heap.coll(this_id)?;
        self.coll_string_lookup_in(coll, key_id, hash, kind).map(|found| (found, hash))
    }

    fn coll_string_lookup_in(&self, coll: &CollState, key_id: ObjectId, hash: u32, kind: CollKind) -> Option<Option<usize>> {
        if coll.kind != kind || coll.sorted || coll.is_identity || !coll.ensured || coll.hashes_dirty {
            return None;
        }

        let entries = match kind {
            CollKind::Map => &coll.keys,
            CollKind::Set => &coll.elems,
            CollKind::List => return None,
        };

        if coll.entry_hashes.len() != entries.len() {
            return None;
        }

        let mut deferred_idx = 0usize;
        let (first, rest): (Option<usize>, &[usize]) = if coll.buckets.is_empty() {
            (None, &[][..])
        } else {
            match coll.buckets.get(&hash) {
                Some(Bucket::Empty) | None => return Some(None),
                Some(Bucket::One(idx)) => (Some(*idx), &[][..]),
                Some(Bucket::Many(idxs)) => (Some(idxs[0]), &idxs[1..]),
            }
        };

        let mut key_str: Option<Option<&str>> = None;
        loop {
            let idx = if coll.buckets.is_empty() {
                let mut found = None;
                while deferred_idx < coll.entry_hashes.len() {
                    let candidate_idx = deferred_idx;
                    deferred_idx += 1;
                    if coll.entry_hashes[candidate_idx] == hash {
                        found = Some(candidate_idx);
                        break;
                    }
                }

                match found {
                    Some(idx) => idx,
                    None => break,
                }
            } else if deferred_idx == 0 {
                deferred_idx = 1;
                first.unwrap()
            } else if deferred_idx - 1 < rest.len() {
                let idx = rest[deferred_idx - 1];
                deferred_idx += 1;
                idx
            } else {
                break;
            };

            let candidate = entries[idx];
            if candidate == key_id {
                return Some(Some(idx));
            }

            let key_str = match key_str {
                Some(loaded) => loaded?,
                None => {
                    let loaded = match self.heap.get(key_id) {
                        Some(DalvikObject::String(s)) => Some(s.as_str()),
                        _ => self.heap.get_string(key_id),
                    };

                    key_str = Some(loaded);
                    loaded?
                }
            };

            match self.heap.get(candidate) {
                Some(DalvikObject::String(s)) if s.as_str() == key_str => return Some(Some(idx)),
                Some(DalvikObject::String(_)) => {}
                _ => match self.heap.get_string(candidate) {
                    Some(s) if s == key_str => return Some(Some(idx)),
                    Some(_) => {}
                    None => return None,
                },
            }
        }

        Some(None)
    }

    fn coll_sorted_string_search(&self, this_id: ObjectId, key_id: ObjectId, kind: CollKind) -> Option<Result<usize, usize>> {
        static TREE_IDS: std::sync::OnceLock<(u32, u32)> = std::sync::OnceLock::new();
        let (tree_map, tree_set) = *TREE_IDS.get_or_init(|| (intern_class_id("Ljava/util/TreeMap;"), intern_class_id("Ljava/util/TreeSet;")));
        let class_id = self.heap.class_id(this_id);
        if class_id != tree_map && class_id != tree_set {
            return None;
        }

        let coll = self.heap.coll(this_id)?;
        if coll.kind != kind || !coll.sorted || coll.comparator != 0 || coll.enum_keys || !coll.ensured || coll.hashes_dirty {
            return None;
        }
        if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get(this_id) {
            if fields.get(FIELD_COMPARATOR).copied().unwrap_or(0) != 0 {
                return None;
            }
        }

        let entries = match kind {
            CollKind::Map => &coll.keys,
            CollKind::Set => &coll.elems,
            CollKind::List => return None,
        };

        if coll.entry_hashes.len() != entries.len() {
            return None;
        }

        let key = match self.heap.get(key_id) {
            Some(DalvikObject::String(s)) => s.as_str(),
            _ => return None,
        };

        let mut lo = 0usize;
        let mut hi = entries.len();
        while lo < hi {
            let mid = lo + (hi - lo) / 2;
            let candidate = match self.heap.get(entries[mid]) {
                Some(DalvikObject::String(s)) => s.as_str(),
                _ => return None,
            };

            match candidate.cmp(key) {
                std::cmp::Ordering::Less => lo = mid + 1,
                std::cmp::Ordering::Equal => return Some(Ok(mid)),
                std::cmp::Ordering::Greater => hi = mid,
            }
        }

        Some(Err(lo))
    }

    pub fn map_get(&mut self, this_id: ObjectId, key_id: ObjectId) -> Option<ObjectId> {
        if let Some(hash) = self.heap.string_meta(key_id).map(|meta| meta.1 as u32) {
            if let Some(coll) = self.heap.coll(this_id) {
                if let Some(found) = self.coll_string_lookup_in(coll, key_id, hash, CollKind::Map) {
                    return found.and_then(|idx| coll.vals.get(idx).copied());
                }
            }
        }

        if let Some(found) = self.coll_sorted_string_search(this_id, key_id, CollKind::Map) {
            return match found {
                Ok(idx) => self.heap.coll(this_id).and_then(|coll| coll.vals.get(idx).copied()),
                Err(_) => None,
            };
        }

        self.ensure_map(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Map);
        let result = coll.map_find_index(self, key_id).map(|idx| coll.vals[idx]);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        result
    }

    pub fn map_remove(&mut self, this_id: ObjectId, key_id: ObjectId) -> Option<ObjectId> {
        if let Some(found) = self.coll_string_lookup(this_id, key_id, CollKind::Map) {
            return match found {
                Some(idx) => self.heap.coll_mut(this_id).map(|coll| coll.map_remove_at(idx)),
                None => None,
            };
        }

        if let Some(found) = self.coll_sorted_string_search(this_id, key_id, CollKind::Map) {
            return match found {
                Ok(idx) => self.heap.coll_mut(this_id).map(|coll| {
                    coll.bump_version();
                    coll.keys.remove(idx);
                    coll.entry_hashes.remove(idx);
                    coll.vals.remove(idx)
                }),
                Err(_) => None,
            };
        }

        self.ensure_map(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Map);
        let (old, _) = coll.map_remove_state(self, key_id);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        old
    }

    pub fn map_contains_key(&mut self, this_id: ObjectId, key_id: ObjectId) -> bool {
        if let Some(found) = self.coll_string_lookup(this_id, key_id, CollKind::Map) {
            return found.is_some();
        }
        if let Some(found) = self.coll_sorted_string_search(this_id, key_id, CollKind::Map) {
            return found.is_ok();
        }

        self.ensure_map(this_id);
        self.gc_suppress += 1;
        let coll = self.take_coll(this_id, CollKind::Map);
        let result = coll.map_get_index(self, key_id).is_some();
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        result
    }

    pub fn map_size(&mut self, this_id: ObjectId) -> usize {
        self.ensure_map(this_id);
        self.heap.coll(this_id).map_or(0, |c| c.keys.len())
    }

    pub fn map_clear(&mut self, this_id: ObjectId) {
        self.ensure_map(this_id);
        if let Some(coll) = self.heap.coll_mut(this_id) {
            coll.map_clear_state();
        }
    }

    pub fn set_add(&mut self, this_id: ObjectId, elem_id: ObjectId) -> bool {
        if let Some((found, hash)) = self.coll_string_lookup_hashed(this_id, elem_id, CollKind::Set) {
            if found.is_some() {
                return false;
            }
            if let Some(coll) = self.heap.coll_mut(this_id) {
                coll.bump_version();
                let idx = coll.elems.len();
                coll.elems.push(elem_id);
                coll.bucket_push(hash, idx);
                coll.entry_hashes.push(hash);

                return true;
            }
        }

        if let Some(found) = self.coll_sorted_string_search(this_id, elem_id, CollKind::Set) {
            if found.is_ok() {
                return false;
            }

            let hash = self.heap.string_meta(elem_id).map(|meta| meta.1 as u32).unwrap_or(0);
            if let Some(coll) = self.heap.coll_mut(this_id) {
                coll.bump_version();
                let pos = found.unwrap_err();
                coll.elems.insert(pos, elem_id);
                coll.entry_hashes.insert(pos, hash);

                return true;
            }
        }

        self.ensure_set(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Set);
        let (added, _) = coll.set_add_state(self, elem_id);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        added
    }

    pub fn set_extend_exact(&mut self, this_id: ObjectId, elems: &[ObjectId]) {
        self.ensure_set(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Set);
        coll.set_extend_exact_state(self, elems);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);
    }

    // Replace a set view's elements with entries already known to be
    // unique, deferring entry hashes and buckets until a lookup needs
    // them. Iteration and size read elems directly; ensure_set
    // recomputes the dirty hash prefix before any hash-based path.
    pub fn set_replace_exact_deferred(&mut self, this_id: ObjectId, elems: Vec<ObjectId>) {
        if let Some(coll) = self.heap.ensure_coll(this_id, CollKind::Set) {
            coll.bump_version();
            coll.elems = elems;
            coll.buckets.clear();
            coll.entry_hashes.clear();
            coll.hashes_dirty = !coll.elems.is_empty();
            coll.ensured = true;
        }
    }

    pub fn set_contains(&mut self, this_id: ObjectId, elem_id: ObjectId) -> bool {
        if let Some(found) = self.coll_string_lookup(this_id, elem_id, CollKind::Set) {
            return found.is_some();
        }
        if let Some(found) = self.coll_sorted_string_search(this_id, elem_id, CollKind::Set) {
            return found.is_ok();
        }

        self.ensure_set(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Set);
        let result = coll.set_find_index(self, elem_id).is_some();
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        result
    }

    pub fn set_remove(&mut self, this_id: ObjectId, elem_id: ObjectId) -> bool {
        if let Some(found) = self.coll_string_lookup(this_id, elem_id, CollKind::Set) {
            return match found {
                Some(idx) => match self.heap.coll_mut(this_id) {
                    Some(coll) => {
                        coll.set_remove_at(idx);
                        true
                    }
                    None => false,
                },

                None => false,
            };
        }

        if let Some(found) = self.coll_sorted_string_search(this_id, elem_id, CollKind::Set) {
            return match found {
                Ok(idx) => match self.heap.coll_mut(this_id) {
                    Some(coll) => {
                        coll.bump_version();
                        coll.elems.remove(idx);
                        coll.entry_hashes.remove(idx);
                        true
                    }

                    None => false,
                },

                Err(_) => false,
            };
        }

        self.ensure_set(this_id);
        self.gc_suppress += 1;
        let mut coll = self.take_coll(this_id, CollKind::Set);
        let (removed, _) = coll.set_remove_state(self, elem_id);
        self.gc_suppress -= 1;
        self.put_coll(this_id, coll);

        removed
    }

    // Remove the element at a known index, verifying identity.
    // Iterator.remove knows the exact slot it last returned; a
    // hash lookup can miss when the element hash changed since
    // insertion (a map entry whose value map mutated), which
    // would leave the element in place and loop the iterator.
    pub fn set_remove_index(&mut self, this_id: ObjectId, idx: usize, elem_id: ObjectId) -> bool {
        self.ensure_set(this_id);
        let Some(coll) = self.heap.coll_mut(this_id) else {
            return false;
        };
        if coll.elems.get(idx).copied() != Some(elem_id) {
            return false;
        }
        if coll.sorted {
            coll.bump_version();
            let old_len = coll.elems.len();
            let synced = coll.hashes_synced(old_len);
            coll.elems.remove(idx);
            if synced {
                coll.entry_hashes.remove(idx);
            } else {
                coll.invalidate_hashes_from(idx, old_len);
            }
        } else {
            coll.set_remove_at(idx);
        }
        true
    }

    pub fn set_first(&mut self, this_id: ObjectId) -> Option<ObjectId> {
        self.ensure_set(this_id);
        self.heap.coll(this_id).and_then(|c| c.elems.first().copied())
    }

    pub fn set_last(&mut self, this_id: ObjectId) -> Option<ObjectId> {
        self.ensure_set(this_id);
        self.heap.coll(this_id).and_then(|c| c.elems.last().copied())
    }

    pub fn set_poll_first(&mut self, this_id: ObjectId) -> Option<ObjectId> {
        self.set_poll(this_id, true)
    }

    pub fn set_poll_last(&mut self, this_id: ObjectId) -> Option<ObjectId> {
        self.set_poll(this_id, false)
    }

    fn set_poll(&mut self, this_id: ObjectId, first: bool) -> Option<ObjectId> {
        self.ensure_set(this_id);
        let coll = self.heap.coll_mut(this_id)?;
        if coll.elems.is_empty() {
            return None;
        }

        coll.bump_version();
        let idx = if first { 0 } else { coll.elems.len() - 1 };
        let elem = coll.elems.remove(idx);
        if idx < coll.entry_hashes.len() {
            coll.entry_hashes.remove(idx);
        }
        if !coll.sorted {
            coll.rebuild_buckets();
        }
        Some(elem)
    }

    pub fn set_size(&mut self, this_id: ObjectId) -> usize {
        self.ensure_set(this_id);
        self.heap.coll(this_id).map_or(0, |c| c.elems.len())
    }

    pub fn set_clear(&mut self, this_id: ObjectId) {
        self.ensure_set(this_id);
        if let Some(coll) = self.heap.coll_mut(this_id) {
            coll.set_clear_state();
        }
    }

    pub fn get_zip_bytes(&mut self, path: &str) -> Option<SharedBytes> {
        if let Some(bytes) = self.zip_cache.get(path) {
            return Some(bytes.clone());
        }
        if let Ok(bytes) = std::fs::read(path) {
            let shared = SharedBytes(Arc::new(bytes));
            if shared.0.len() <= MAX_ZIP_CACHE_BYTES {
                let mut total: usize = self.zip_cache.values().map(|cached| cached.0.len()).sum();
                while self.zip_cache.len() >= MAX_ZIP_CACHE_ENTRIES || total + shared.0.len() > MAX_ZIP_CACHE_BYTES {
                    let Some(evict_path) = self.zip_cache.keys().next().cloned() else {
                        break;
                    };

                    if let Some(evicted) = self.zip_cache.remove(&evict_path) {
                        total -= evicted.0.len();
                    }
                    self.zip_dirs.remove(&evict_path);
                }

                self.zip_cache.insert(path.to_string(), shared.clone());
            }
            return Some(shared);
        }

        None
    }

    pub fn get_zip_dir(&mut self, path: &str) -> Option<Arc<ZipDir>> {
        if let Some(dir) = self.zip_dirs.get(path) {
            return dir.clone();
        }

        let parsed = self.get_zip_bytes(path).and_then(|bytes| parse_zip_dir(bytes.as_ref()).map(Arc::new));
        if self.zip_dirs.len() >= MAX_ZIP_CACHE_ENTRIES * 2 {
            self.zip_dirs.clear();
        }
        self.zip_dirs.insert(path.to_string(), parsed.clone());
        parsed
    }

    pub fn zip_entry_meta(&mut self, path: &str, name: &str) -> Option<(bool, u64, i64)> {
        let dir = self.get_zip_dir(path)?;
        let meta = dir.entries.get(name)?;
        Some((name.ends_with('/'), meta.size, meta.mod_time_ms))
    }

    pub fn zip_names(&mut self, path: &str) -> Option<Vec<String>> {
        let dir = self.get_zip_dir(path)?;
        Some(dir.order.clone())
    }

    pub fn zip_len(&mut self, path: &str) -> Option<usize> {
        let dir = self.get_zip_dir(path)?;
        Some(dir.order.len())
    }

    pub fn read_zip_entry(&mut self, path: &str, name: &str) -> Option<Vec<u8>> {
        let dir = self.get_zip_dir(path)?;
        let meta = dir.entries.get(name)?;
        let (method, comp_size, size, local_offset) = (meta.method, meta.comp_size, meta.size, meta.local_offset);
        let bytes = self.get_zip_bytes(path)?;
        let b = bytes.as_ref();
        let lo = local_offset as usize;
        if lo + 30 > b.len() || b[lo..lo + 4] != [0x50, 0x4b, 0x03, 0x04] {
            return None;
        }

        let name_len = u16::from_le_bytes([b[lo + 26], b[lo + 27]]) as usize;
        let extra_len = u16::from_le_bytes([b[lo + 28], b[lo + 29]]) as usize;
        let start = lo + 30 + name_len + extra_len;
        let end = start.checked_add(comp_size as usize)?;
        if end > b.len() {
            return None;
        }

        let comp = &b[start..end];
        match method {
            0 => Some(comp.to_vec()),
            8 => {
                let mut out = Vec::with_capacity((size as usize).min(MAX_ZIP_CACHE_BYTES));
                let dec = flate2::read::DeflateDecoder::new(comp);
                use std::io::Read;
                dec.take(size.saturating_add(1)).read_to_end(&mut out).ok()?;

                if out.len() as u64 == size { Some(out) } else { None }
            }

            _ => None,
        }
    }

    pub fn open_zip_archive(&mut self, path: &str) -> Option<zip::ZipArchive<std::io::Cursor<SharedBytes>>> {
        let bytes = self.get_zip_bytes(path)?;
        zip::ZipArchive::new(std::io::Cursor::new(bytes)).ok()
    }

    #[inline]
    pub fn get_or_create_interned_string(&mut self, s: &str) -> ObjectId {
        let hash = intern_hash(s);
        if let Some(&id) = self.interned_strings.get(&hash) {
            if self.heap.get_string(id) == Some(s) {
                return id;
            }
            if let Some(&id) = self.interned_overflow.get(s) {
                return id;
            }

            let id = self.heap.alloc_string(s);
            if id != 0 {
                self.interned_overflow.insert(s.to_string(), id);
            }
            return id;
        }

        let id = self.heap.alloc_string(s);
        if id != 0 {
            self.interned_strings.insert(hash, id);
        }
        id
    }

    #[inline]
    pub fn intern_string_id(&mut self, this_id: ObjectId) -> ObjectId {
        let hash = match self.heap.get_string(this_id) {
            Some(s) => intern_hash(s),
            None => return this_id,
        };

        if let Some(&id) = self.interned_strings.get(&hash) {
            let same = match (self.heap.get_string(id), self.heap.get_string(this_id)) {
                (Some(a), Some(b)) => a == b,
                _ => false,
            };

            if same {
                return id;
            }
            if let Some(s) = self.heap.get_string(this_id) {
                if let Some(&id) = self.interned_overflow.get(s) {
                    return id;
                }
            }
        }

        let text = self.heap.get_string(this_id).unwrap_or("").to_string();
        self.get_or_create_interned_string(&text)
    }

    pub fn get_or_create_class_object(&mut self, desc: &str) -> ObjectId {
        self.heap.get_or_create_class_object(desc)
    }

    #[inline(always)]
    pub(crate) fn push_frame_info(&mut self, info: &FrameInfo, reg_ptr: usize, reg_len: usize) {
        if self.call_stack.len() == self.call_stack.capacity() {
            self.call_stack.reserve(64);
        }
        let len = self.call_stack.len();

        // SAFETY: Capacity was just ensured above, so slot len is inside the allocation; set_len publishes the fully written frame. The caller owns info for the whole activation and pops this frame before info goes out of scope.
        unsafe {
            self.call_stack.as_mut_ptr().add(len).write(CallStackFrame {
                info: info as *const FrameInfo,
                reg_ptr,
                pc: 0,
                reg_len: reg_len as u32,
                sync_monitor: 0,
            });

            self.call_stack.set_len(len + 1);
        }

        if self.has_synchronized_methods {
            let target = self.synchronized_method_target(info, reg_ptr, reg_len);
            if target != 0 {
                if let Some(frame) = self.call_stack.last_mut() {
                    frame.sync_monitor = target;
                }

                self.monitor_enter(target);
            }
        }
    }

    // A synchronized dex method locks its receiver, or the declaring
    // class object for a static method, for the whole activation.
    // Frame push/pop is the one entry/exit pair every non-tiny dex
    // activation goes through, so the monitor is taken here and
    // released in pop_frame, including on exception exits. Tiny
    // plans bypass frames, so add_dex excludes synchronized methods
    // from the tiny path. The frame is already pushed (and therefore
    // a GC root) before monitor_enter can release the GIL.
    fn synchronized_method_target(&mut self, info: &FrameInfo, reg_ptr: usize, reg_len: usize) -> ObjectId {
        let class_name = info.class_name();
        let method_name = info.method_name();
        let idx = (((class_name.as_ptr() as usize) >> 4) ^ ((method_name.as_ptr() as usize) >> 4) ^ (info.debug_info_off as usize).wrapping_mul(0x9e3779b1)) & 1023;
        let cached = self.sync_method_cache[idx];
        let entry = if !cached.class_name.is_empty() && cached.class_name == class_name && cached.method_name == method_name && cached.debug_info_off == info.debug_info_off {
            cached
        } else {
            let resolved = self.resolve_synchronized_method(class_name, method_name, info.debug_info_off);
            self.sync_method_cache[idx] = resolved;
            resolved
        };

        match entry.kind {
            1 if (entry.this_reg as usize) < reg_len => {
                // SAFETY: reg_ptr/reg_len describe the frame register allocation the caller just filled with arguments; this_reg is registers_size - ins_size from the method code, inside that allocation.
                unsafe { *(reg_ptr as *const u32).add(entry.this_reg as usize) }
            }
            2 => entry.class_object,
            _ => 0,
        }
    }

    fn resolve_synchronized_method(&mut self, class_name: &str, method_name: &str, debug_info_off: u32) -> SyncMethodEntry {
        let entry = SyncMethodEntry {
            class_name: intern_class_name(class_name),
            method_name: intern_string(method_name),
            debug_info_off,
            kind: 0,
            this_reg: 0,
            class_object: 0,
        };

        if method_name == "<init>" || method_name == "<clinit>" {
            return entry;
        }

        let mut current = if class_name.starts_with('L') && class_name.ends_with(';') {
            class_name.to_string()
        } else {
            format!("L{};", class_name.replace('.', "/"))
        };

        // Candidates from the nearest class declaring this name, used
        // when debug info cannot tell overloads apart. If overloads
        // disagree, the synchronized reading wins: locking a method
        // that did not ask for it is visible contention, while not
        // locking a synchronized method silently breaks exclusion.
        let mut nearest: Vec<(u32, u16, u16, String)> = Vec::new();
        for _ in 0..64 {
            let found = self.dex_files.iter().find_map(|dex| {
                let def = dex.find_class(&current)?;
                let superclass = if def.superclass_idx == u32::MAX {
                    None
                } else {
                    dex.get_type_name(def.superclass_idx).map(|name| name.to_string())
                };

                let mut candidates = Vec::new();
                for method in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if let Some((_, name, _)) = dex.get_method(method.method_idx) {
                        if name == method_name {
                            if let Some(code) = &method.code {
                                candidates.push((method.access_flags, code.registers_size, code.ins_size, code.debug_info_off));
                            }
                        }
                    }
                }

                Some((superclass, candidates))
            });

            let Some((superclass, candidates)) = found else {
                break;
            };

            if debug_info_off != 0 {
                if let Some(&(flags, registers_size, ins_size, _)) = candidates.iter().find(|candidate| candidate.3 == debug_info_off) {
                    return self.sync_entry(entry, flags, registers_size, ins_size, &current);
                }
            } else if !candidates.is_empty() {
                nearest = candidates.into_iter().map(|(flags, registers_size, ins_size, _)| (flags, registers_size, ins_size, current.clone())).collect();
                break;
            }

            if nearest.is_empty() && !candidates.is_empty() {
                nearest = candidates.into_iter().map(|(flags, registers_size, ins_size, _)| (flags, registers_size, ins_size, current.clone())).collect();
            }

            match superclass {
                Some(superclass) if superclass != current => current = superclass,
                _ => break,
            }
        }

        if let Some((flags, registers_size, ins_size, declaring)) = nearest.iter().find(|candidate| candidate.0 & 0x0020 != 0 && candidate.0 & 0x0008 == 0).cloned() {
            return self.sync_entry(entry, flags, registers_size, ins_size, &declaring);
        }

        if let Some((flags, registers_size, ins_size, declaring)) = nearest.iter().find(|candidate| candidate.0 & 0x0020 != 0).cloned() {
            return self.sync_entry(entry, flags, registers_size, ins_size, &declaring);
        }

        entry
    }

    fn sync_entry(&mut self, mut entry: SyncMethodEntry, flags: u32, registers_size: u16, ins_size: u16, declaring: &str) -> SyncMethodEntry {
        if flags & 0x0020 == 0 {
            return entry;
        }

        if flags & 0x0008 != 0 {
            entry.kind = 2;
            entry.class_object = self.get_or_create_class_object(declaring);
        } else if ins_size > 0 && registers_size >= ins_size {
            entry.kind = 1;
            entry.this_reg = registers_size - ins_size;
        }

        entry
    }

    pub fn push_frame(&mut self, class_name: &str, method_name: &str, debug_info_off: u32, reg_ptr: usize, reg_len: usize) {
        let info: &'static FrameInfo = Box::leak(Box::new(FrameInfo::new(intern_string(class_name), intern_string(method_name), debug_info_off)));
        self.push_frame_info(info, reg_ptr, reg_len);
    }

    #[inline(always)]
    pub fn update_top_pc(&mut self, pc: usize) {
        if let Some(frame) = self.call_stack.last_mut() {
            frame.pc = pc as u32;
        }
    }

    #[inline(always)]
    pub fn pop_frame(&mut self) {
        let target = self.call_stack.last().map_or(0, |frame| frame.sync_monitor);
        if target != 0 {
            self.monitor_exit(target);
        }

        let len = self.call_stack.len();
        if len != 0 {
            // SAFETY: CallStackFrame is Copy with no Drop, so truncating the length drops nothing.
            unsafe { self.call_stack.set_len(len - 1) };
        }
    }

    pub fn record_exception_trace(&mut self, ex_id: ObjectId) {
        if !self.exception_traces.contains_key(&ex_id) {
            let mut frames: Vec<StackFrameInfo> = self.call_stack.iter().map(|f| StackFrameInfo {
                class_name: f.class_name().to_string(),
                method_name: f.method_name().to_string(),
                pc: f.pc as usize,
                debug_info_off: f.debug_info_off(),
            }).collect();
            while let Some(top) = frames.last() {
                if top.method_name == "<init>" {
                    frames.pop();
                } else {
                    break;
                }
            }

            if frames.is_empty() {
                frames = self.call_stack.iter().map(|f| StackFrameInfo {
                    class_name: f.class_name().to_string(),
                    method_name: f.method_name().to_string(),
                    pc: f.pc as usize,
                    debug_info_off: f.debug_info_off(),
                }).collect();
            }

            self.exception_traces.insert(ex_id, frames);
        }
    }

    pub fn resolve_location(&self, class_name: &str, debug_info_off: u32, pc: usize) -> (String, Option<u32>) {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        for dex in &self.dex_files {
            if let Some(src) = dex.get_source_file(class_name) {
                let line = if debug_info_off != 0 {
                    dex.get_line_number(debug_info_off, pc)
                } else {
                    None
                };

                return (src.to_string(), line);
            }
        }

        let simple_name = clean_cls.rsplit('.').next().unwrap_or(&clean_cls);
        let default_source = format!("{}.java", simple_name.split('$').next().unwrap_or(simple_name));
        (default_source, None)
    }

    pub fn resolve_frame_location(&self, frame: &StackFrameInfo) -> (String, Option<u32>) {
        self.resolve_location(&frame.class_name, frame.debug_info_off, frame.pc)
    }

    pub fn format_frame_info(&self, class_name: &str, method_name: &str, debug_info_off: u32, pc: usize) -> String {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        let (source_file, line_num) = self.resolve_location(class_name, debug_info_off, pc);
        let loc = match line_num {
            Some(line) => format!("{}:{}", source_file, line),
            None if !source_file.is_empty() => source_file,
            None => "Unknown Source".to_string(),
        };

        format!("\tat {}.{}({}) [pc {}]\n", clean_cls, method_name, loc, pc)
    }

    pub fn format_frame(&self, frame: &StackFrameInfo) -> String {
        self.format_frame_info(&frame.class_name, &frame.method_name, frame.debug_info_off, frame.pc)
    }

    pub fn format_call_frame(&self, frame: &CallStackFrame) -> String {
        self.format_frame_info(frame.class_name(), frame.method_name(), frame.debug_info_off(), frame.pc as usize)
    }

    pub fn format_stack_trace(&self) -> String {
        let mut s = String::new();
        for frame in self.call_stack.iter().rev() {
            s.push_str(&self.format_call_frame(frame));
        }
        s
    }

    pub fn format_exception(&self, ex_id: ObjectId) -> String {
        let mut out = String::new();
        let mut curr_id = ex_id;
        let mut depth = 0;
        let mut visited = std::collections::HashSet::new();
        while curr_id != 0 && depth < 20 && visited.insert(curr_id) {
            if let Some(DalvikObject::Instance { class_name, fields }) = self.heap.get(curr_id) {
                let clean_cls = clean_class_name(class_name).replace('/', ".");
                let msg = fields.get(FIELD_DETAIL_MESSAGE)
                    .or_else(|| fields.get("message"))
                    .and_then(|&mid| self.heap.get_string(mid))
                    .unwrap_or("");

                let prefix = if depth == 0 { "" } else { "Caused by: " };
                if msg.is_empty() {
                    out.push_str(&format!("{}{}\n", prefix, clean_cls));
                } else {
                    out.push_str(&format!("{}{}: {}\n", prefix, clean_cls, msg));
                }

                if let Some(frames) = self.exception_traces.get(&curr_id) {
                    for frame in frames.iter().rev() {
                        out.push_str(&self.format_frame(frame));
                    }
                } else if depth == 0 {
                    out.push_str(&self.format_stack_trace());
                }

                let next_id = fields.get("cause")
                    .or_else(|| fields.get("exception"))
                    .or_else(|| fields.get(FIELD_TARGET))
                    .copied()
                    .unwrap_or(0);
                curr_id = if next_id == curr_id { 0 } else { next_id };
                depth += 1;
            } else {
                break;
            }
        }

        if out.is_empty() {
            out = self.format_stack_trace();
        }
        out
    }

    pub fn report_unimplemented_native(
        &mut self,
        class_name: &str,
        method_name: &str,
        sig: Option<&str>,
        shorty: &str,
    ) {
        let clean_cls = clean_class_name(class_name).replace('/', ".");
        let sig_str = sig.unwrap_or(shorty);
        let key = format!("{}.{}{}", clean_cls, method_name, sig_str);
        let entry = self.unimplemented_natives.entry(key).or_insert_with(|| {
            UnimplementedNativeInfo {
                class_name: clean_cls.clone(),
                method_name: method_name.to_string(),
                signature: sig_str.to_string(),
                count: 0,
            }
        });

        entry.count += 1;

        if entry.count == 1 && self.report_unimplemented {
            eprintln!("[unimplemented-native] {}.{}{}", clean_cls, method_name, sig_str);
            let trace = self.format_stack_trace();
            if !trace.is_empty() {
                eprint!("{}", trace);
            }
        }
    }

    pub fn print_unimplemented_natives_summary(&self) {
        if self.report_unimplemented && !self.unimplemented_natives.is_empty() {
            eprintln!("--- dalvikvm unimplemented native methods summary ---");
            let mut list: Vec<_> = self.unimplemented_natives.values().collect();
            list.sort_by_key(|e| std::cmp::Reverse(e.count));
            for e in list {
                eprintln!("{:6}x {}.{}{}", e.count, e.class_name, e.method_name, e.signature);
            }
            eprintln!("--- end unimplemented native methods summary ---");
        }
    }

    pub fn print_profile(&self) {
        if !self.profiling {
            return;
        }

        eprintln!("============================================================");
        eprintln!("DALVIKVM RUNTIME PROFILE");
        eprintln!("============================================================");
        eprintln!("  Total Instructions:   {}", self.profiler.instruction_count);
        eprintln!("  Method Invocations:   {}", self.profiler.method_invocations);

        let pct = if self.profiler.method_invocations > 0 {
            (self.profiler.inline_cache_hits as f64 / self.profiler.method_invocations as f64) * 100.0
        } else { 0.0 };
        eprintln!("    Inline Cache Hits:   {} ({:.1}%)", self.profiler.inline_cache_hits, pct);
        eprintln!("    Inline Cache Misses: {}", self.profiler.inline_cache_misses);
        eprintln!("    Dex Calls:           {}", self.profiler.dex_invocations);
        eprintln!("    Tiny Inline Hits:    {}", self.profiler.tiny_inline_hits);
        eprintln!("    Tiny Invokes:        {} in {} executions", self.profiler.tiny_invokes, self.profiler.tiny_invoke_executions);

        let tiny_reject_labels = ["tries", "registers>64", "len33-48 supported", "len49-64 supported", "len65+ supported", "unused5", "len<=32 div/rem", "len<=32 new", "unused8", "len<=32 monitor/throw", "len<=32 switch/fill", "len<=32 other opcode", "len<=32 mixed opcodes", "len33-64 unsupported", "branch/end shape", "iput slot unresolved", "other", "len65+ unsupported", "unused18", "unused19"];
        for (label, count) in tiny_reject_labels.iter().zip(self.profiler.tiny_reject.iter()) {
            if *count > 0 {
                eprintln!("    Tiny Reject {:24}: {}", label, count);
            }
        }
        eprintln!("    Native Calls:        {}", self.profiler.native_invocations);
        eprintln!("      Native Target:     {}", self.profiler.native_target_invocations);
        eprintln!("      Native Fallthrough:{}", self.profiler.native_fallthroughs);
        eprintln!("      Native Setup ns:     {} over {} timed calls", self.profiler.native_setup_ns, self.profiler.native_timed_calls);
        eprintln!("      Native Body ns:      {}", self.profiler.native_body_ns);
        eprintln!("    Callback Calls:      {}", self.profiler.callback_invocations);
        eprintln!("      Callback Native:   {}", self.profiler.callback_native_calls);
        eprintln!("      Callback Dex:      {}", self.profiler.callback_dex_calls);
        eprintln!("    resolve_method Calls:{}", self.profiler.resolve_method_calls);
        let diag_labels = ["objects_equal", "object_hash", "key_hash", "key_equals", "key_compare", "ensure_rehash_elems", "view_rebuild_elems", "set_contains", "map_get", "coll_find_fallback", "dex_map_entries", "gc_collections", "hash_cache_hit", "hash_cache_miss", "coll_hash_calls", "object_hash_top", "hash_miss_list", "hash_miss_set", "hash_miss_map", "hash_miss_elems"];
        let diag_values: [u64; 20] = DIAG_COUNTERS.with(|c| std::array::from_fn(|i| c[i].get()));
        for (label, value) in diag_labels.iter().zip(diag_values.iter()) {
            eprintln!("    diag {:24}: {}", label, value);
        }
        eprintln!("    Class Init Checks:   {}", self.profiler.class_init_checks);
        eprintln!("  Top Opcodes:");

        let mut sorted_ops: Vec<(usize, u64)> = self.profiler.opcode_counts.iter().copied().enumerate().filter(|(_, c)| *c > 0).collect();
        sorted_ops.sort_by(|a, b| b.1.cmp(&a.1));
        for (op_byte, count) in sorted_ops.iter().take(15) {
            let op_name = crate::opcode::Opcode::from_u8(*op_byte as u8).map(|o| format!("{:?}", o)).unwrap_or_else(|| format!("0x{:02x}", op_byte));
            let pct = (*count as f64 / self.profiler.instruction_count.max(1) as f64) * 100.0;
            eprintln!("    {:20}: {:10} ({:4.1}%)", op_name, count, pct);
        }
        if !self.profiler.native_counts.is_empty() {
            eprintln!("  Top Native Methods:");
            let mut sorted_natives: Vec<(&(String, String), &u64)> = self.profiler.native_counts.iter().collect();
            sorted_natives.sort_by(|a, b| b.1.cmp(a.1));
            for ((cls, meth), count) in sorted_natives.iter().take(25) {
                let pct = (**count as f64 / self.profiler.native_invocations.max(1) as f64) * 100.0;
                eprintln!("    {:45}.{:20}: {:8} ({:4.1}%)", cls, meth, count, pct);
            }
        }

        eprintln!("============================================================");
    }

    pub fn add_dex(&mut self, dex: Arc<DexFile>) {
        if self.verbose.class {
            eprintln!("[Loaded DEX: {} classes]", dex.class_defs.len());
        }
        self.dex_files.push(dex);
        self.cache_tag += 1;
        self.field_epoch = next_field_epoch();
        self.class_field_layouts.clear();
        self.class_slot_names.clear();
        self.class_instance_field_counts.clear();
        self.class_layouts.clear();
        self.method_cache.clear();
        self.mega_cache.clear();
        self.static_resolved_slots.clear();
        self.callback_cache.clear();
        self.coll_meta_cache.clear();

        for slot in self.callback_slots.iter_mut() { *slot = None; }
        self.key_override_cache.clear();
        self.key_override_by_id.clear();

        if let Ok(mut cache) = self.dex_receiver_cache.try_borrow_mut() {
            cache.clear();
        }

        if let Ok(mut cache) = self.type_compat_cache.try_borrow_mut() {
            cache.clear();
        }
        if let Ok(mut cache) = self.receiver_belongs_cache.try_borrow_mut() {
            cache.clear();
        }
        for d in &self.dex_files {
            for cell in &d.static_field_slots {
                cell.store(u32::MAX, std::sync::atomic::Ordering::Relaxed);
            }

            for cell in &d.interned_string_ids {
                cell.store(0, std::sync::atomic::Ordering::Relaxed);
            }

            for cell in &d.class_object_ids {
                cell.store(0, std::sync::atomic::Ordering::Relaxed);
            }
        }

        for entry in self.sync_method_cache.iter_mut() {
            *entry = SyncMethodEntry::default();
        }

        // Synchronized dex methods lock in push_frame_info, which the
        // frameless tiny path bypasses. Exclude them from tiny plans
        // for this cache generation so every activation takes the
        // frame path. Recomputed on every add_dex because the cache
        // tag moves; a dex shared across Vm instances is already
        // outside the supported embedding contract.
        self.has_synchronized_methods = false;
        for d in &self.dex_files {
            for def in &d.class_defs {
                for method in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                    if method.access_flags & 0x0020 == 0 {
                        continue;
                    }

                    if let Some((_, name, _)) = d.get_method(method.method_idx) {
                        if name == "<init>" || name == "<clinit>" {
                            continue;
                        }
                    }

                    if let Some(code) = &method.code {
                        self.has_synchronized_methods = true;
                        let pre = code.predecoded.get_or_init(|| crate::opcode::predecode_code(&code.insns, code.registers_size));
                        pre.tiny_plan.store(crate::opcode::TinyPlan {
                            generation: self.cache_tag,
                            supported: false,
                            bucket: 0,
                            start: 0,
                            shape: 0,
                            slots: [u32::MAX; 32],
                        });
                    }
                }
            }
        }
    }

    pub fn describe_register_val(&self, r: u32) -> String {
        if r == 0 {
            return "0x00000000 (null / 0)".to_string();
        }
        if let Some(obj) = self.heap.get(r) {
            match obj {
                DalvikObject::String(s) => {
                    let preview = if s.len() > 40 {
                        format!("{}...", &s[..37])
                    } else {
                        s.clone()
                    };

                    format!("0x{:08x} [String: \"{}\"]", r, preview.replace('\n', "\\n"))
                }

                DalvikObject::Instance { class_name, .. } => {
                    let clean = clean_class_name(class_name).replace('/', ".");
                    format!("0x{:08x} [Instance: {}]", r, clean)
                }
                DalvikObject::Array { element_type, data } => {
                    let clean = clean_class_name(element_type).replace('/', ".");
                    format!("0x{:08x} [Array<{}> len={}]", r, clean, data.len())
                }
                DalvikObject::Class(c) => {
                    let clean = clean_class_name(c).replace('/', ".");
                    format!("0x{:08x} [Class: {}]", r, clean)
                }
                DalvikObject::Native(res) => {
                    format!("0x{:08x} [Native: {:?}]", r, std::mem::discriminant(res))
                }
            }
        } else {
            format!("0x{:08x} ({})", r, r as i32)
        }
    }

    pub fn fault_report(&self, dex: &DexFile, frame: &CallFrame, pc: usize) -> String {
        let sig = dex
            .get_proto_signature(&frame.proto)
            .unwrap_or_default();
        let at = format!(
            "{}.{}{}",
            clean_class_name(frame.class_name).replace('/', "."),
            frame.method_name,
            sig
        );
        let insn_line = match decode_insn(&frame.code.insns, pc) {
            Ok(insn) => describe_insn(dex, &insn),
            Err(_) => "<could not decode instruction>".to_string(),
        };

        let mut out = String::new();
        out.push_str("--- dalvikvm fault report ---");
        out.push('\n');
        out.push_str(&format!("fault at {} (pc {})\n", at, pc));
        out.push_str(&format!("    {}\n", insn_line));
        out.push_str("  registers:\n");

        if frame.registers.is_empty() {
            out.push_str("    (none)\n");
        } else {
            for (i, &r) in frame.registers.iter().enumerate() {
                out.push_str(&format!("    v{:2} = {}\n", i, self.describe_register_val(r)));
            }
        }

        out.push_str("  dalvik stack:\n");
        for f in self.call_stack.iter().rev() {
            out.push_str(&self.format_call_frame(f));
        }
        out
    }

    pub fn find_method(
        &self,
        class_name: &str,
        method_name: &str,
        signature: Option<&str>,
    ) -> Option<(Arc<DexFile>, crate::dex::EncodedMethod, ProtoId)> {
        use std::borrow::Cow;
        let curr_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            Cow::Borrowed(class_name)
        } else {
            Cow::Owned(format!("L{};", class_name.replace('.', "/")))
        };

        // Java method resolution: a concrete method anywhere in the
        // class hierarchy wins over an interface default method, so
        // walk the superclass chain first and only then search
        // interfaces. A breadth-first mix of both finds an interface
        // default declared on a subclass before a concrete superclass
        // method, which can dispatch in a cycle when the default
        // delegates to the superclass method.
        let mut visited: Vec<Cow<str>> = Vec::new();
        let mut fallback = None;
        let mut interfaces: Vec<Cow<str>> = Vec::new();
        let mut start_is_interface = false;
        let mut curr = Some(curr_desc);

        while let Some(desc) = curr.take() {
            if visited.iter().any(|seen| seen.as_ref() == desc.as_ref()) {
                break;
            }

            let is_start = visited.is_empty();
            visited.push(desc.clone());
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    if is_start {
                        start_is_interface = def.access_flags & 0x0200 != 0;
                    }

                    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                            if name == method_name {
                                if let Some(target_sig) = signature {
                                    if let Some(cand_sig) = dex.get_proto_signature(proto) {
                                        if cand_sig != target_sig {
                                            continue;
                                        }
                                    }
                                }

                                if m.code.is_some() {
                                    return Some((Arc::clone(dex), m.clone(), proto.clone()));
                                } else if fallback.is_none() {
                                    fallback = Some((Arc::clone(dex), m.clone(), proto.clone()));
                                }
                            }
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            interfaces.push(Cow::Borrowed(iface_name));
                        }
                    }

                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                        if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                            if super_name != "Ljava/lang/Object;" {
                                curr = Some(Cow::Borrowed(super_name));
                            }
                        }
                    }
                    break;
                }
            }
        }

        if fallback.is_some() && !start_is_interface {
            return fallback;
        }

        // Interface defaults resolve to the maximally specific
        // superinterface declaration: a default in a subinterface
        // overrides the same default in its superinterface, even when
        // the superinterface is reached first through a superclass.
        // Collect every candidate first, then drop overridden ones.
        let mut candidates: Vec<(String, Arc<DexFile>, crate::dex::EncodedMethod, ProtoId)> = Vec::new();
        let mut queue = interfaces;
        let mut queue_idx = 0;
        while queue_idx < queue.len() {
            let desc = queue[queue_idx].clone();
            queue_idx += 1;
            if visited.iter().any(|seen| seen.as_ref() == desc.as_ref()) {
                continue;
            }

            visited.push(desc.clone());
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    for m in def.direct_methods.iter().chain(def.virtual_methods.iter()) {
                        if let Some((_, name, proto)) = dex.get_method(m.method_idx) {
                            if name == method_name {
                                if let Some(target_sig) = signature {
                                    if let Some(cand_sig) = dex.get_proto_signature(proto) {
                                        if cand_sig != target_sig {
                                            continue;
                                        }
                                    }
                                }

                                candidates.push((desc.as_ref().to_string(), Arc::clone(dex), m.clone(), proto.clone()));
                            }
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            queue.push(Cow::Borrowed(iface_name));
                        }
                    }
                    break;
                }
            }
        }

        if !candidates.is_empty() {
            let is_subinterface = |sub: &str, sup: &str| -> bool {
                if sub == sup {
                    return false;
                }

                let mut seen: Vec<String> = Vec::new();
                let mut stack: Vec<String> = vec![sub.to_string()];
                while let Some(desc) = stack.pop() {
                    if seen.contains(&desc) {
                        continue;
                    }

                    seen.push(desc.clone());
                    for dex in &self.dex_files {
                        if let Some(def) = dex.find_class(&desc) {
                            for &iface_idx in &def.interfaces {
                                if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                                    if iface_name == sup {
                                        return true;
                                    }

                                    stack.push(iface_name.to_string());
                                }
                            }
                            break;
                        }
                    }
                }

                false
            };

            let maximal: Vec<usize> = candidates.iter().enumerate().filter(|(_, cand)| {
                !candidates.iter().any(|other| is_subinterface(&other.0, &cand.0))
            }).map(|(i, _)| i).collect();

            for &i in &maximal {
                let (_, dex, m, proto) = &candidates[i];
                if m.code.is_some() {
                    return Some((Arc::clone(dex), m.clone(), proto.clone()));
                }
            }

            if fallback.is_none() {
                if let Some(&i) = maximal.first() {
                    let (_, dex, m, proto) = &candidates[i];
                    fallback = Some((Arc::clone(dex), m.clone(), proto.clone()));
                }
            }
        }

        fallback
    }

    pub fn resolve_method_target(
        &mut self,
        class_name: &str,
        target_class: &str,
        method_name: &str,
        signature: Option<&str>,
        is_static: Option<bool>,
    ) -> ResolvedMethodTarget {
        if self.profiling {
            self.profiler.resolve_method_calls += 1;
        }
        let key_hash = {
            let mut h = (class_name.as_ptr() as u64).rotate_left(17) ^ (class_name.len() as u64);
            h = (h ^ (target_class.as_ptr() as u64)).rotate_left(13) ^ (target_class.len() as u64);
            h = (h ^ (method_name.as_ptr() as u64)).rotate_left(7) ^ (method_name.len() as u64);

            if let Some(sig) = signature {
                h = (h ^ (sig.as_ptr() as u64)).rotate_left(11) ^ (sig.len() as u64);
            }

            h = (h ^ is_static.map_or(2u64, |s| s as u64)).rotate_left(5);
            h.wrapping_mul(0x9e3779b97f4a7c15)
        };

        if let Some(entries) = self.method_cache.get(&key_hash) {
            for entry in entries {
                if entry.0 == class_name && (std::ptr::eq(class_name, target_class) && entry.0.as_ptr() == entry.1.as_ptr() || entry.1 == target_class) && entry.2 == method_name && entry.3 == signature && entry.4 == is_static {
                    return entry.5.clone();
                }
            }
        }

        macro_rules! cache_insert {
            ($res:expr) => {
                self.method_cache.entry(key_hash).or_default().push((intern_class_name(class_name), intern_class_name(target_class), intern_string(method_name), signature.map(intern_string), is_static, $res))
            };
        }

        let override_class = if crate::native::is_native_override_class(class_name) {
            Some(class_name)
        } else if target_class != class_name && crate::native::is_native_override_class(target_class) {
            Some(target_class)
        } else {
            None
        };

        if let Some(oc) = override_class {
            let res = ResolvedMethodTarget::Native(intern_class_name(oc));
            cache_insert!(res.clone());
            return res;
        }

        let dex_res = self
            .find_method(class_name, method_name, signature)
            .or_else(|| {
                if target_class != class_name {
                    self.find_method(target_class, method_name, signature)
                } else {
                    None
                }
            });

        let dex_found = dex_res.is_some();
        if let Some((dex, m, proto)) = dex_res {
            if let Some(code) = m.code {
                let res = ResolvedMethodTarget::Dex {
                    dex,
                    code,
                    proto: Arc::new(proto),
                };

                cache_insert!(res.clone());
                return res;
            }
        }

        // No dex code backs this reference, so it can only reach a
        // native body through the one native route. For registered
        // methods a signature that is not a real overload is a forged
        // reference (typically invoke-static smuggling the receiver
        // in as a fake first parameter, or extra args a fixed-slot
        // body would silently ignore); resolve it to NotFound so
        // the caller raises NoSuchMethodError instead of dispatching.
        // The declaring class may arrive as either the receiver class
        // or the reference target class, so check both. A missing
        // signature is an internal call and keeps its contract.
        if let Some(sig) = signature {
            for candidate in [class_name, target_class] {
                if let Some((_, overloads)) = native_method_overloads(clean_class_name(candidate), method_name) {
                    if !overloads.contains(&sig) {
                        let res = ResolvedMethodTarget::NotFound;
                        cache_insert!(res.clone());
                        return res;
                    }
                }
            }
        }

        if !dex_found && is_static != Some(true) && method_name == METHOD_EQUALS && signature == Some("(Ljava/lang/Object;)Z") {
            let mut eligible = class_name.starts_with('[');
            let mut curr = class_name;
            for _ in 0..64 {
                if eligible {
                    break;
                }

                let mut super_name = None;
                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(curr) {
                        if def.superclass_idx == 0 || def.superclass_idx == 0xffffffff {
                            eligible = true;
                        } else if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                            if sname == "Ljava/lang/Object;" {
                                eligible = true;
                            } else {
                                super_name = Some(sname);
                            }
                        }

                        break;
                    }
                }

                match super_name {
                    Some(sname) => curr = sname,
                    None => break,
                }
            }

            if eligible {
                let res = ResolvedMethodTarget::Native(intern_class_name("Ljava/lang/Object;"));
                cache_insert!(res.clone());
                return res;
            }
        }

        if crate::native::is_native_class(class_name) {
            let res = ResolvedMethodTarget::Native(intern_class_name(class_name));
            cache_insert!(res.clone());
            return res;
        }

        if crate::native::common::clean_class_name(target_class) != "java/lang/Object"
            && crate::native::is_native_class(target_class)
        {
            let res = ResolvedMethodTarget::Native(intern_class_name(target_class));
            cache_insert!(res.clone());
            return res;
        }

        // A dex receiver can inherit a native interface default method
        // (Iterable.forEach and friends) while the call site names the
        // receiver class, not the interface. Without this scan the
        // superclass walk below resolves such calls to Object, which
        // has no such method. Only defaults with a native arm are
        // listed, each with its exact signature.
        if is_static != Some(true) {
            const NATIVE_INTERFACE_DEFAULTS: &[(&str, &str, &str)] = &[
                ("java/lang/Iterable", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/Collection", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/Collection", "removeIf", "(Ljava/util/function/Predicate;)Z"),
                ("java/util/Collection", "stream", "()Ljava/util/stream/Stream;"),
                ("java/util/Collection", "parallelStream", "()Ljava/util/stream/Stream;"),
                ("java/util/List", METHOD_FOR_EACH, "(Ljava/util/function/Consumer;)V"),
                ("java/util/List", "sort", "(Ljava/util/Comparator;)V"),
                ("java/util/Map", METHOD_FOR_EACH, "(Ljava/util/function/BiConsumer;)V"),
                ("java/util/Map", "getOrDefault", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                ("java/util/Map", "putIfAbsent", "(Ljava/lang/Object;Ljava/lang/Object;)Ljava/lang/Object;"),
                ("java/util/Map", "computeIfAbsent", "(Ljava/lang/Object;Ljava/util/function/Function;)Ljava/lang/Object;"),
                ("java/util/Map", "computeIfPresent", "(Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                ("java/util/Map", "merge", "(Ljava/lang/Object;Ljava/lang/Object;Ljava/util/function/BiFunction;)Ljava/lang/Object;"),
                ("java/util/Map", "replaceAll", "(Ljava/util/function/BiFunction;)V"),
                ("java/util/Iterator", "forEachRemaining", "(Ljava/util/function/Consumer;)V"),
                ("java/util/Comparator", "thenComparing", "(Ljava/util/Comparator;)Ljava/util/Comparator;"),
                ("java/lang/CharSequence", METHOD_IS_EMPTY, "()Z"),
                ("java/lang/CharSequence", "chars", "()Ljava/util/stream/IntStream;"),
                ("java/lang/CharSequence", "codePoints", "()Ljava/util/stream/IntStream;"),
            ];

            let mut iface_queue: Vec<String> = Vec::new();
            let mut class_queue: Vec<String> = vec![class_name.to_string()];
            let mut seen_classes: Vec<String> = Vec::new();

            while let Some(desc) = class_queue.pop() {
                if seen_classes.contains(&desc) {
                    continue;
                }

                seen_classes.push(desc.clone());
                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(&desc) {
                        for &iface_idx in &def.interfaces {
                            if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                                iface_queue.push(iface_name.to_string());
                            }
                        }

                        if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                            if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                                class_queue.push(super_name.to_string());
                            }
                        }
                        break;
                    }
                }
            }

            let mut seen_ifaces: Vec<String> = Vec::new();
            let mut iface_idx = 0;
            while iface_idx < iface_queue.len() {
                let desc = iface_queue[iface_idx].clone();
                iface_idx += 1;
                if seen_ifaces.contains(&desc) {
                    continue;
                }

                seen_ifaces.push(desc.clone());
                let clean = crate::native::common::clean_class_name(&desc).to_string();
                if NATIVE_INTERFACE_DEFAULTS.iter().any(|(iface, name, sig)| *iface == clean && *name == method_name && signature.map_or(true, |s| s == *sig)) {
                    let res = ResolvedMethodTarget::Native(intern_class_name(&desc));
                    cache_insert!(res.clone());
                    return res;
                }

                for dex in &self.dex_files {
                    if let Some(def) = dex.find_class(&desc) {
                        for &parent_idx in &def.interfaces {
                            if let Some(parent_name) = dex.get_type_name(parent_idx as u32) {
                                iface_queue.push(parent_name.to_string());
                            }
                        }
                        break;
                    }
                }

                for parent in crate::native::common::native_parents(&clean) {
                    iface_queue.push(format!("L{};", parent));
                }
            }
        }

        use std::borrow::Cow;
        let mut curr_check = Cow::Borrowed(class_name);
        let mut visited: Vec<Cow<str>> = Vec::new();
        while !visited.iter().any(|seen| seen.as_ref() == curr_check.as_ref()) {
            visited.push(curr_check.clone());
            if crate::native::is_native_class(curr_check.as_ref()) {
                let res = ResolvedMethodTarget::Native(intern_class_name(curr_check.as_ref()));
                cache_insert!(res.clone());
                return res;
            }

            let mut next_super = None;
            if curr_check.starts_with('[') {
                next_super = Some(Cow::Borrowed("Ljava/lang/Object;"));
            } else {
                for dex_check in &self.dex_files {
                    if let Some(def_check) = dex_check.find_class(curr_check.as_ref()) {
                        if def_check.superclass_idx != 0 && def_check.superclass_idx != 0xffffffff {
                            if let Some(sname) = dex_check.get_type_name(def_check.superclass_idx) {
                                next_super = Some(Cow::Borrowed(sname));
                            }
                        }
                        break;
                    }
                }
            }

            if next_super.is_none() {
                let clean = crate::native::common::clean_class_name(curr_check.as_ref());
                if let Some(parent) = crate::native::common::native_parents(clean).first() {
                    next_super = Some(Cow::Owned(format!("L{};", parent)));
                }
            }

            match next_super {
                Some(s) => curr_check = s,
                None => break,
            }
        }

        if crate::native::is_native_class(target_class) {
            let res = ResolvedMethodTarget::Native(intern_class_name(target_class));
            cache_insert!(res.clone());
            return res;
        }

        let res = ResolvedMethodTarget::NotFound;
        cache_insert!(res.clone());
        res
    }

    #[inline]
    pub(crate) fn acquire_registers_zero_locals(&mut self, size: usize, zero_count: usize) -> crate::threading::RegSlice {
        crate::threading::acquire_registers_zero_locals(size, zero_count)
    }

    #[inline]
    pub(crate) fn release_registers(&mut self, regs: crate::threading::RegSlice) {
        crate::threading::release_registers(regs);
    }

    fn layout_for(&mut self, class_name: &str) -> Option<&'static FieldLayout> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            std::borrow::Cow::Borrowed(class_name)
        } else {
            std::borrow::Cow::Owned(format!("L{};", clean_class_name(class_name).replace('.', "/")))
        };

        if let Some(layout) = self.class_layouts.get(desc.as_ref()) {
            return Some(layout);
        }

        self.compute_class_field_layout(desc.as_ref());
        self.class_layouts.get(desc.as_ref()).copied()
    }

    pub fn alloc_instance(&mut self, class_name: &str, fields: InstanceFields) -> ObjectId {
        self.sync_heap_limit();
        let layout = self.layout_for(class_name);
        let mut fields = fields;
        let mut class_id = 0;
        if let Some(layout) = layout {
            class_id = layout.class_id;
            if !layout.name_slots.is_empty() {
                fields.attach_layout(layout, layout.num_slots);
            } else {
                fields.init_declared(layout.num_slots);
            }
        }

        self.heap.alloc_with_class_id(DalvikObject::Instance { class_name: crate::vm::intern_class_name(class_name), fields }, class_id)
    }

    pub fn alloc_layout(&mut self, class_name: &str) -> (Option<&'static FieldLayout>, usize) {
        let layout = self.layout_for(class_name);
        (layout, layout.map(|l| l.num_slots).unwrap_or(0))
    }

    pub fn attach_layout(&mut self, id: ObjectId) {
        let class_name = match self.heap.get(id) {
            Some(DalvikObject::Instance { class_name, fields }) if fields.layout.is_none() => *class_name,
            _ => return,
        };

        let layout = self.layout_for(&class_name);
        if let Some(layout) = layout.filter(|l| !l.name_slots.is_empty()) {
            if let Some(DalvikObject::Instance { fields, .. }) = self.heap.get_mut(id) {
                fields.attach_layout(layout, layout.num_slots);
            }
        }
    }

    pub fn get_or_compute_field_slot(&mut self, class_name: &str, field_name: &str) -> Option<u32> {
        let desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            class_name.to_string()
        } else {
            let clean = clean_class_name(class_name);
            format!("L{};", clean.replace('.', "/"))
        };

        self.compute_class_field_layout(&desc);

        let mut current = desc.clone();
        let mut visited = std::collections::HashSet::new();

        loop {
            if !visited.insert(current.clone()) {
                return None;
            }

            let key = format!("{}#{}", current, field_name);

            if let Some(slot) = self.class_field_layouts.get(&desc).and_then(|m| m.get(&key).copied()) {
                return Some(slot);
            }

            let mut superclass_name = None;

            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(&current) {
                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                        if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                            superclass_name = Some(sname.to_string());
                        }
                    }

                    break;
                }
            }

            match superclass_name {
                Some(sname) if sname != "Ljava/lang/Object;" => current = sname,
                _ => return None,
            }
        }
    }

    pub(crate) fn field_slot_is_ref(&mut self, class_name: &str, slot: u32) -> bool {
        match self.layout_for(class_name) {
            Some(layout) => layout.ref_mask.get((slot / 64) as usize).map_or(false, |word| word & (1u64 << (slot % 64)) != 0),
            None => false,
        }
    }



    fn compute_class_field_layout(&mut self, class_name: &str) {
        if self.class_field_layouts.contains_key(class_name) {
            return;
        }

        // Collect the superclass chain iteratively: a hierarchy cycle
        // (A extends B extends A) or a deep chain must not recurse on the
        // host stack. Layouts are then built superclass-first; in a cycle
        // the first class built simply has no inherited base yet.
        let mut chain: Vec<(String, Option<String>, Vec<(String, bool, bool)>)> = Vec::new();
        let mut visited = std::collections::HashSet::new();
        let mut current = class_name.to_string();
        loop {
            if current == "Ljava/lang/Object;" || self.class_field_layouts.contains_key(&current) || !visited.insert(current.clone()) {
                break;
            }

            let mut superclass_name = None;
            let mut declared_fields = Vec::new();
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(&current) {
                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                        if let Some(sname) = dex.get_type_name(def.superclass_idx) {
                            superclass_name = Some(sname.to_string());
                        }
                    }
                    for f in &def.instance_fields {
                        if let Some((_, ftype, name)) = dex.get_field(f.field_idx) {
                            declared_fields.push((name.to_string(), matches!(ftype, "J" | "D"), ftype.starts_with('L') || ftype.starts_with('[')));
                        }
                    }

                    break;
                }
            }

            let next = match &superclass_name {
                Some(sname) if sname != "Ljava/lang/Object;" => Some(sname.clone()),
                _ => None,
            };
            chain.push((current, superclass_name, declared_fields));

            match next {
                Some(sname) => current = sname,
                None => break,
            }
        }

        for (name, superclass_name, declared_fields) in chain.into_iter().rev() {
            if self.class_field_layouts.contains_key(&name) {
                continue;
            }

            let mut slot_map = InternalMap::default();
            let mut slot_names: Vec<&'static str> = Vec::new();
            let mut ref_mask: Vec<u64> = Vec::new();
            let mut current_slot = 0u32;

            if let Some(sname) = &superclass_name {
                if sname != "Ljava/lang/Object;" {
                    if let Some(super_map) = self.class_field_layouts.get(sname) {
                        slot_map = super_map.clone();
                    }
                    if let Some(super_names) = self.class_slot_names.get(sname) {
                        slot_names = super_names.clone();
                    }
                    if let Some(super_layout) = self.class_layouts.get(sname) {
                        ref_mask = super_layout.ref_mask.clone();
                    }
                    if let Some(&super_count) = self.class_instance_field_counts.get(sname) {
                        current_slot = super_count as u32;
                    }
                }
            }

            for (fname, is_wide, is_ref) in declared_fields {
                let key = format!("{}#{}", name, fname);
                if !slot_map.contains_key(&key) {
                    slot_map.insert(key, current_slot);
                    let width = if is_wide { 2 } else { 1 };
                    if slot_names.len() <= (current_slot + width - 1) as usize {
                        slot_names.resize((current_slot + width) as usize, "");
                    }
                    slot_names[current_slot as usize] = intern_string(fname.as_str());
                    if is_ref {
                        let word = (current_slot / 64) as usize;
                        if ref_mask.len() <= word {
                            ref_mask.resize(word + 1, 0);
                        }
                        ref_mask[word] |= 1u64 << (current_slot % 64);
                    }
                    if is_wide {
                        slot_names[(current_slot + 1) as usize] = intern_string(&format!("{}_high", fname));
                    }
                    current_slot += width;
                }
            }

            let total_slots = current_slot as usize;
            let mut name_slots = InternalMap::default();
            for (slot, slot_name) in slot_names.iter().enumerate() {
                if !slot_name.is_empty() {
                    name_slots.insert(Box::from(slot_name.as_ref()), slot as u32);
                }
            }
            let layout = FieldLayout::new(name_slots, intern_class_id(&name), total_slots, ref_mask);
            self.class_layouts.insert(name.clone(), Box::leak(Box::new(layout)));
            self.class_field_layouts.insert(name.clone(), slot_map);
            self.class_slot_names.insert(name.clone(), slot_names);
            self.class_instance_field_counts.insert(name, total_slots);
        }
    }

    pub fn find_static_field_declaring_class(&self, class_name: &str, field_name: &str) -> Option<String> {
        use std::borrow::Cow;
        let curr_desc = if class_name.starts_with('L') && class_name.ends_with(';') {
            Cow::Borrowed(class_name)
        } else {
            let clean = clean_class_name(class_name);
            Cow::Owned(format!("L{};", clean.replace('.', "/")))
        };

        let mut queue = std::collections::VecDeque::new();
        queue.push_back(curr_desc);
        let mut visited = std::collections::HashSet::new();

        while let Some(desc) = queue.pop_front() {
            if !visited.insert(desc.clone()) {
                continue;
            }

            let mut class_found = false;
            for dex in &self.dex_files {
                if let Some(def) = dex.find_class(desc.as_ref()) {
                    class_found = true;
                    for f in &def.static_fields {
                        if let Some((_, _, name)) = dex.get_field(f.field_idx) {
                            if name == field_name {
                                return Some(desc.into_owned());
                            }
                        }
                    }

                    for &iface_idx in &def.interfaces {
                        if let Some(iface_name) = dex.get_type_name(iface_idx as u32) {
                            queue.push_back(Cow::Borrowed(iface_name));
                        }
                    }

                    if def.superclass_idx != 0 && def.superclass_idx != 0xffffffff {
                        if let Some(super_name) = dex.get_type_name(def.superclass_idx) {
                            queue.push_back(Cow::Borrowed(super_name));
                        }
                    }
                    break;
                }
            }

            if !class_found {
                if self.static_fields.get(desc.as_ref()).map_or(false, |m| m.contains_key(field_name)) {
                    return Some(desc.into_owned());
                }

                // Native class: inherited static fields live under
                // the declaring ancestor, walk registry parents.
                let clean = desc.trim_start_matches('L').trim_end_matches(';');
                for parent in crate::native::common::native_parents(clean) {
                    queue.push_back(Cow::Owned(format!("L{};", parent)));
                }
            }
        }

        None
    }

    pub fn static_slot_id(&mut self, decl_cls: &str, field_name: &str) -> u32 {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key) {
            return slot;
        }

        let slot = self.static_slots.len() as u32;
        let init = self.static_fields.get(decl_cls).and_then(|map| map.get(field_name)).copied().unwrap_or(0);
        self.static_slots.push(init);
        self.static_slot_ids.insert(key, slot);

        slot
    }

    pub fn get_static_field_resolved(&self, decl_cls: &str, field_name: &str) -> u64 {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key) {
            return self.static_slots.get(slot as usize).copied().unwrap_or(0);
        }

        self.static_fields.get(decl_cls).and_then(|map| map.get(field_name)).copied().unwrap_or(0)
    }

    pub fn set_static_field_resolved(&mut self, decl_cls: &str, field_name: &str, val: u64) {
        let key = format!("{}#{}", decl_cls, field_name);
        if let Some(&slot) = self.static_slot_ids.get(&key) {
            if let Some(entry) = self.static_slots.get_mut(slot as usize) {
                *entry = val;
            }
        }
        if let Some(map) = self.static_fields.get_mut(decl_cls) {
            if let Some(entry) = map.get_mut(field_name) {
                *entry = val;
                return;
            }
        }

        self.static_fields.entry(decl_cls.to_string()).or_default().insert(field_name.to_string(), val);
    }

    fn static_resolved_key(class_name: &str, field_name: &str) -> u64 {
        ((intern_class_id(class_name) as u64) << 32) | intern_class_id(field_name) as u64
    }

    fn resolve_static_slot(&mut self, class_name: &str, field_name: &str) -> u32 {
        let key = Self::static_resolved_key(class_name, field_name);
        if let Some(&slot) = self.static_resolved_slots.get(&key) {
            return slot;
        }

        let canonical = if class_name.starts_with('L') && class_name.ends_with(';') {
            class_name.to_string()
        } else {
            let clean = clean_class_name(class_name);
            format!("L{};", clean.replace('.', "/"))
        };

        let decl_cls = self.find_static_field_declaring_class(&canonical, field_name).unwrap_or(canonical);
        let slot = self.static_slot_id(&decl_cls, field_name);
        self.static_resolved_slots.insert(key, slot);

        slot
    }

    pub fn get_static_field(&mut self, class_name: &str, field_name: &str) -> u64 {
        let slot = self.resolve_static_slot(class_name, field_name);
        self.static_slots.get(slot as usize).copied().unwrap_or(0)
    }

    pub fn set_static_field(&mut self, class_name: &str, field_name: &str, val: u64) {
        let slot = self.resolve_static_slot(class_name, field_name);
        if let Some(entry) = self.static_slots.get_mut(slot as usize) {
            *entry = val;
        }
    }
}

pub fn split_paths(s: &str) -> Vec<&str> {
    let mut result = Vec::new();
    let mut start = 0;
    let bytes = s.as_bytes();
    let len = bytes.len();
    let mut i = 0;

    while i < len {
        let b = bytes[i];
        if b == b';' {
            let part = s[start..i].trim();
            if !part.is_empty() {
                result.push(part);
            }
            start = i + 1;
        } else if b == b':' {
            let segment_len = i - start;
            let is_drive_letter = segment_len == 1 && bytes[start].is_ascii_alphabetic();
            if !is_drive_letter {
                let part = s[start..i].trim();
                if !part.is_empty() {
                    result.push(part);
                }
                start = i + 1;
            }
        }

        i += 1;
    }

    if start < len {
        let part = s[start..len].trim();
        if !part.is_empty() {
            result.push(part);
        }
    }

    result
}

