use std::hash::{BuildHasherDefault, Hasher};

#[derive(Default)]
pub struct FxHasher {
    hash: usize,
}

impl Hasher for FxHasher {
    #[inline(always)]
    fn finish(&self) -> u64 {
        self.hash as u64
    }

    #[inline(always)]
    fn write(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.hash = self.hash.rotate_left(5) ^ (byte as usize);
            self.hash = self.hash.wrapping_mul(0x517cc1b727220a95);
        }
    }

    #[inline(always)]
    fn write_usize(&mut self, i: usize) {
        self.hash = self.hash.rotate_left(5) ^ i;
        self.hash = self.hash.wrapping_mul(0x517cc1b727220a95);
    }

    #[inline(always)]
    fn write_u64(&mut self, i: u64) {
        self.hash = self.hash.rotate_left(5) ^ (i as usize);
        self.hash = self.hash.wrapping_mul(0x517cc1b727220a95);
    }

    #[inline(always)]
    fn write_u32(&mut self, i: u32) {
        self.hash = self.hash.rotate_left(5) ^ (i as usize);
        self.hash = self.hash.wrapping_mul(0x517cc1b727220a95);
    }
}

pub type FxBuildHasher = BuildHasherDefault<FxHasher>;

pub type FastHashMap<K, V> = std::collections::HashMap<K, V, FxBuildHasher>;
pub type FastHashSet<T> = std::collections::HashSet<T, FxBuildHasher>;
