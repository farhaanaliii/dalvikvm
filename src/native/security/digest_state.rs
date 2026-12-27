// Streaming MessageDigest state, serialized into the existing
// NativeResource::Hasher byte buffer so the buffer stays bounded
// (magic + total length + hash words + one partial block, at most
// 205 bytes) no matter how much input update() is fed. Buffering all
// input until digest() let guest code grow host memory without limit
// through a single digest object, bypassing heap accounting.
//
// Layout: b"MDST1" | total_len u64 LE | state words u64 LE each |
// partial block bytes (< block size). An empty buffer is a fresh
// digest. Anything else without the magic is rejected, never hashed
// as if it were input.
//
// Compression itself is not hand-rolled for SHA: sha1/sha2 are already
// dependencies and their `compress` feature exposes the raw block
// functions (with hardware acceleration where the crate has it), so
// only the state machine and padding live here. MD5 stays hand-rolled
// because the md-5 crate exports no compress function. The serialized
// format is unchanged by that split, and Mac/Signature streaming
// reuse this same bounded state.

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Md5,
    Sha1,
    Sha224,
    Sha256,
    Sha384,
    Sha512,
}

impl Kind {
    fn from_algo(algo: &str) -> Option<Self> {
        match algo.to_ascii_uppercase().as_str() {
            "MD5" => Some(Self::Md5),
            "SHA-1" | "SHA1" | "SHA" => Some(Self::Sha1),
            "SHA-224" | "SHA224" => Some(Self::Sha224),
            "SHA-256" | "SHA256" => Some(Self::Sha256),
            "SHA-384" | "SHA384" => Some(Self::Sha384),
            "SHA-512" | "SHA512" => Some(Self::Sha512),
            _ => None,
        }
    }

    fn block_size(self) -> usize {
        match self {
            Self::Sha384 | Self::Sha512 => 128,
            _ => 64,
        }
    }

    fn word_count(self) -> usize {
        match self {
            Self::Md5 => 4,
            Self::Sha1 => 5,
            _ => 8,
        }
    }

    fn output_len(self) -> usize {
        match self {
            Self::Md5 => 16,
            Self::Sha1 => 20,
            Self::Sha224 => 28,
            Self::Sha256 => 32,
            Self::Sha384 => 48,
            Self::Sha512 => 64,
        }
    }

    // Fixed eight words, unused tail zero: compress runs per block on
    // the sign hot path and must not allocate a fresh Vec each block.
    fn initial_words(self) -> [u64; 8] {
        match self {
            Self::Md5 => [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0, 0, 0, 0],
            Self::Sha1 => [0x67452301, 0xefcdab89, 0x98badcfe, 0x10325476, 0xc3d2e1f0, 0, 0, 0],
            Self::Sha224 => [0xc1059ed8, 0x367cd507, 0x3070dd17, 0xf70e5939, 0xffc00b31, 0x68581511, 0x64f98fa7, 0xbefa4fa4],
            Self::Sha256 => [0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19],
            Self::Sha384 => [0xcbbb9d5dc1059ed8, 0x629a292a367cd507, 0x9159015a3070dd17, 0x152fecd8f70e5939, 0x67332667ffc00b31, 0x8eb44a8768581511, 0xdb0c2e0d64f98fa7, 0x47b5481dbefa4fa4],
            Self::Sha512 => [0x6a09e667f3bcc908, 0xbb67ae8584caa73b, 0x3c6ef372fe94f82b, 0xa54ff53a5f1d36f1, 0x510e527fade682d1, 0x9b05688c2b3e6c1f, 0x1f83d9abfb41bd6b, 0x5be0cd19137e2179],
        }
    }
}

// The Kind table above is the one digest-algorithm name set; the
// package bodies ask here instead of keeping their own copies.
pub fn is_supported_digest(algo: &str) -> bool {
    Kind::from_algo(algo).is_some()
}

pub fn digest_output_len(algo: &str) -> usize {
    Kind::from_algo(algo).map(|kind| kind.output_len()).unwrap_or(0)
}

const MAGIC: &[u8; 5] = b"MDST1";

#[derive(Clone)]
pub struct DigestState {
    kind: Kind,
    total: u64,
    words: [u64; 8],
    partial: Vec<u8>,
}

impl DigestState {
    pub fn load(algo: &str, buffer: &[u8]) -> Result<Self, String> {
        let kind = Kind::from_algo(algo).ok_or_else(|| super::no_such_algorithm(algo))?;
        if buffer.is_empty() {
            return Ok(Self { kind, total: 0, words: kind.initial_words(), partial: Vec::new() });
        }

        let header = MAGIC.len() + 8 + kind.word_count() * 8;
        if buffer.len() < header || &buffer[..MAGIC.len()] != MAGIC || buffer.len() - header >= kind.block_size() {
            return Err("java.lang.IllegalStateException: corrupt MessageDigest state".to_string());
        }

        let total = u64::from_le_bytes(buffer[MAGIC.len()..MAGIC.len() + 8].try_into().unwrap());
        let mut words = [0u64; 8];
        for (i, word) in words.iter_mut().take(kind.word_count()).enumerate() {
            let off = MAGIC.len() + 8 + i * 8;
            *word = u64::from_le_bytes(buffer[off..off + 8].try_into().unwrap());
        }

        Ok(Self { kind, total, words, partial: buffer[header..].to_vec() })
    }

    pub fn store(&self, buffer: &mut Vec<u8>) {
        buffer.clear();
        buffer.extend_from_slice(MAGIC);
        buffer.extend_from_slice(&self.total.to_le_bytes());
        for word in &self.words[..self.kind.word_count()] {
            buffer.extend_from_slice(&word.to_le_bytes());
        }
        buffer.extend_from_slice(&self.partial);
    }

    pub fn update(&mut self, mut data: &[u8]) {
        self.total = self.total.wrapping_add(data.len() as u64);
        let block_size = self.kind.block_size();

        if !self.partial.is_empty() {
            let take = (block_size - self.partial.len()).min(data.len());
            self.partial.extend_from_slice(&data[..take]);
            data = &data[take..];
            if self.partial.len() == block_size {
                let block = std::mem::take(&mut self.partial);
                self.compress_blocks(&block);
            }
        }

        // One compress call for every full block in the chunk: the
        // per-block call, state conversion, and backend dispatch were
        // repeated for each 64/128-byte block of a sign-sized update.
        let full = data.len() - data.len() % block_size;
        if full > 0 {
            self.compress_blocks(&data[..full]);
            data = &data[full..];
        }
        self.partial.extend_from_slice(data);
    }

    pub fn finalize(mut self) -> Vec<u8> {
        let bit_len = self.total.wrapping_mul(8);
        let block_size = self.kind.block_size();
        let len_field = if block_size == 128 { 16 } else { 8 };

        self.partial.push(0x80);
        while self.partial.len() % block_size != block_size - len_field {
            self.partial.push(0);
        }

        match self.kind {
            Kind::Md5 => self.partial.extend_from_slice(&bit_len.to_le_bytes()),
            Kind::Sha384 | Kind::Sha512 => self.partial.extend_from_slice(&(bit_len as u128).to_be_bytes()),
            _ => self.partial.extend_from_slice(&bit_len.to_be_bytes()),
        }

        let blocks = std::mem::take(&mut self.partial);
        self.compress_blocks(&blocks);

        let mut out = Vec::with_capacity(self.kind.output_len());
        for word in &self.words[..self.kind.word_count()] {
            match self.kind {
                Kind::Md5 => out.extend_from_slice(&(*word as u32).to_le_bytes()),
                Kind::Sha384 | Kind::Sha512 => out.extend_from_slice(&word.to_be_bytes()),
                _ => out.extend_from_slice(&(*word as u32).to_be_bytes()),
            }
        }
        out.truncate(self.kind.output_len());
        out
    }

    pub fn fresh(algo: &str) -> Result<Self, String> {
        Self::load(algo, &[])
    }

    pub fn block_size(&self) -> usize {
        self.kind.block_size()
    }

    // `data` length is a whole number of blocks (update and finalize
    // both guarantee it); MD5 has no batched backend and loops.
    fn compress_blocks(&mut self, data: &[u8]) {
        use sha2::digest::generic_array::{GenericArray, typenum::{U64, U128}};

        match self.kind {
            Kind::Md5 => {
                for block in data.as_chunks::<64>().0 {
                    compress_md5(&mut self.words, block);
                }
            }
            Kind::Sha1 => {
                let mut state: [u32; 5] = std::array::from_fn(|i| self.words[i] as u32);
                // SAFETY: GenericArray<u8, U64> is repr(transparent)
                // over [u8; 64] (sha2 casts the other way on the same
                // basis), alignment 1, and data is a multiple of 64.
                let blocks = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const GenericArray<u8, U64>, data.len() / 64) };
                sha1::compress(&mut state, blocks);
                for (word, next) in self.words.iter_mut().zip(state) {
                    *word = next as u64;
                }
            }
            Kind::Sha224 | Kind::Sha256 => {
                let mut state: [u32; 8] = std::array::from_fn(|i| self.words[i] as u32);
                // SAFETY: same layout basis as the SHA-1 arm above.
                let blocks = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const GenericArray<u8, U64>, data.len() / 64) };
                sha2::compress256(&mut state, blocks);
                for (word, next) in self.words.iter_mut().zip(state) {
                    *word = next as u64;
                }
            }
            Kind::Sha384 | Kind::Sha512 => {
                // SAFETY: GenericArray<u8, U128> is repr(transparent)
                // over [u8; 128], alignment 1, data multiple of 128.
                let blocks = unsafe { std::slice::from_raw_parts(data.as_ptr() as *const GenericArray<u8, U128>, data.len() / 128) };
                sha2::compress512(&mut self.words, blocks);
            }
        }
    }
}

fn compress_md5(words: &mut [u64], block: &[u8]) {
    let mut m = [0u32; 16];
    for i in 0..16 {
        m[i] = u32::from_le_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
    }

    let (mut a, mut b, mut c, mut d) = (words[0] as u32, words[1] as u32, words[2] as u32, words[3] as u32);
    for i in 0..64 {
        let (f, g) = match i / 16 {
            0 => ((b & c) | (!b & d), i),
            1 => ((d & b) | (!d & c), (5 * i + 1) % 16),
            2 => (b ^ c ^ d, (3 * i + 5) % 16),
            _ => (c ^ (b | !d), (7 * i) % 16),
        };

        let sum = a.wrapping_add(f).wrapping_add(MD5_K[i]).wrapping_add(m[g]);
        a = d;
        d = c;
        c = b;
        b = b.wrapping_add(sum.rotate_left(MD5_S[i]));
    }

    words[0] = (words[0] as u32).wrapping_add(a) as u64;
    words[1] = (words[1] as u32).wrapping_add(b) as u64;
    words[2] = (words[2] as u32).wrapping_add(c) as u64;
    words[3] = (words[3] as u32).wrapping_add(d) as u64;
}

static MD5_S: [u32; 64] = [
    7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
    5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
    4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
    6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
];

static MD5_K: [u32; 64] = [
    0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee,
    0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
    0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be,
    0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
    0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa,
    0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
    0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed,
    0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
    0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c,
    0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
    0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05,
    0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
    0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039,
    0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
    0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1,
    0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
];
