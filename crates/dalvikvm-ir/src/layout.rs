//! Shared field-layout record: the slot map one class layout
//! resolves to, read by the runtime heap and by predecode alloc
//! cache entries. It lives below both so neither crate depends
//! on the other for this one record. Fields are public only
//! across the workspace crates; this module is doc-hidden and
//! embedders must not construct or mutate a layout.

use crate::hash::InternalMap;

const FIELD_VALUE: &str = "value";
const FIELD_VALUE_HIGH: &str = "value_high";
const FIELD_NAME: &str = "name";

#[inline(always)]
pub fn coll_index(name: &str) -> Option<(u8, usize)> {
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


#[derive(Debug, Clone, Default)]
pub struct FieldLayout {
    pub name_slots: InternalMap<Box<str>, u32>,
    pub sorted_slots: Vec<(Box<str>, u32, i32)>,
    pub has_coll_names: bool,
    pub class_id: u32,
    pub num_slots: usize,
    pub value_slot: Option<u32>,
    pub value_high_slot: Option<u32>,
    pub name_slot: Option<u32>,
    // One bit per declared slot: set when the field type is a
    // reference. GC marks only these slots; a primitive field value
    // is not an object id, and marking it as one roots whatever
    // object happens to carry that id. With millions of live ids
    // that false graph retained most of the heap and OOMed programs
    // whose real Java heap fits in a fraction of the limit.
    pub ref_mask: Vec<u64>,
}

// The one definition of Java String.hashCode: the 31-fold over UTF-16
// code units, so supplementary characters contribute both surrogates.
// The ASCII chunked path is the same fold with the powers of 31
// precomputed; every other hash site in the tree calls this.
#[inline]
pub fn java_string_hash(s: &str) -> i32 {
    if s.is_ascii() {
        let bytes = s.as_bytes();
        let mut acc = 0i32;
        let (chunks, remainder) = bytes.as_chunks::<4>();

        for chunk in chunks {
            acc = acc.wrapping_mul(923521).wrapping_add((chunk[0] as i32).wrapping_mul(29791)).wrapping_add((chunk[1] as i32).wrapping_mul(961)).wrapping_add((chunk[2] as i32).wrapping_mul(31)).wrapping_add(chunk[3] as i32);
        }

        remainder.iter().fold(acc, |acc, &b| acc.wrapping_mul(31).wrapping_add(b as i32))
    } else {
        s.encode_utf16().fold(0i32, |acc, unit| acc.wrapping_mul(31).wrapping_add(unit as i32))
    }
}

impl FieldLayout {
    pub fn new(name_slots: InternalMap<Box<str>, u32>, class_id: u32, num_slots: usize, ref_mask: Vec<u64>) -> Self {
        let mut sorted_slots: Vec<(Box<str>, u32, i32)> = name_slots.iter().map(|(name, slot)| (name.clone(), *slot, java_string_hash(name))).collect();
        sorted_slots.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        let has_coll_names = name_slots.keys().any(|name| coll_index(name).is_some());
        let value_slot = name_slots.get(FIELD_VALUE).copied();
        let value_high_slot = name_slots.get(FIELD_VALUE_HIGH).copied();
        let name_slot = name_slots.get(FIELD_NAME).copied();

        Self { name_slots, sorted_slots, has_coll_names, class_id, num_slots, value_slot, value_high_slot, name_slot, ref_mask }
    }
}
