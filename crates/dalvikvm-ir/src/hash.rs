use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
pub struct InternalHasher {
    hash: usize,
}

impl InternalHasher {
    #[inline(always)]
    fn add(&mut self, value: usize) {
        self.hash = (self.hash.rotate_left(5) ^ value).wrapping_mul(0x517cc1b727220a95);
    }
}

impl Hasher for InternalHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.hash as u64
    }

    #[inline(always)]
    fn write(&mut self, mut bytes: &[u8]) {
        while bytes.len() >= 8 {
            self.add(u64::from_le_bytes(bytes[..8].try_into().unwrap()) as usize);
            bytes = &bytes[8..];
        }

        if bytes.len() >= 4 {
            self.add(u32::from_le_bytes(bytes[..4].try_into().unwrap()) as usize);
            bytes = &bytes[4..];
        }

        if bytes.len() >= 2 {
            self.add(u16::from_le_bytes(bytes[..2].try_into().unwrap()) as usize);
            bytes = &bytes[2..];
        }

        if let Some(&byte) = bytes.first() {
            self.add(byte as usize);
        }
    }

    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.add(i);
    }

    #[inline(always)]
    fn write_u64(&mut self, i: u64) {
        self.add(i as usize);
    }

    #[inline(always)]
    fn write_u32(&mut self, i: u32) {
        self.add(i as usize);
    }
}

pub type InternalBuildHasher = BuildHasherDefault<InternalHasher>;

pub type InternalMap<K, V> = std::collections::HashMap<K, V, InternalBuildHasher>;
pub type InternalSet<T> = std::collections::HashSet<T, InternalBuildHasher>;
