use super::*;
pub(super) fn class_name_table() -> &'static std::sync::RwLock<InternalMap<&'static str, u32>> {
    static TABLE: std::sync::OnceLock<std::sync::RwLock<InternalMap<&'static str, u32>>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| std::sync::RwLock::new(InternalMap::default()))
}
thread_local! {
    static CLASS_INTERN_CACHE: std::cell::RefCell<Box<[Option<(&'static str, u32)>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
    static STRING_INTERN_CACHE: std::cell::RefCell<Box<[Option<&'static str>; 256]>> = std::cell::RefCell::new(Box::new([const { None }; 256]));
}
#[inline(always)]
pub(super) fn intern_cache_idx(name: &str) -> usize {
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

pub(super) fn string_table() -> &'static std::sync::RwLock<InternalMap<&'static str, ()>> {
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

pub(super) fn field_name_table() -> &'static std::sync::RwLock<(InternalMap<&'static str, u32>, Vec<&'static str>)> {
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
