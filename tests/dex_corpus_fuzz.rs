// Dex corpus/fuzz seam: malformed, truncated, and mutated dex inputs go
// through the public parser and VM entry points and must return errors,
// never panic. Deterministic: fixed PRNG seed, sorted fixture corpus, no
// network, no new dependencies. Mutated code is never executed, so a
// mutated guest cannot loop, exit the process, or touch the host; the VM
// seam exercised here is Vm::add_dex plus class lookup.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::Arc;

use dalvikvm::dex::{adler32, DexFile};
use dalvikvm::vm::Vm;

fn seed_corpus() -> Vec<(String, Vec<u8>)> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let mut paths: Vec<PathBuf> = std::fs::read_dir(&dir).expect("fixtures dir").filter_map(|entry| entry.ok().map(|entry| entry.path())).filter(|path| path.extension().is_some_and(|ext| ext == "dex")).collect();

    paths.sort();
    assert!(paths.len() >= 40, "expected the fixture dex corpus, found {}", paths.len());

    paths.into_iter().map(|path| {
        let name = path.file_name().expect("fixture name").to_string_lossy().into_owned();
        let bytes = std::fs::read(&path).expect("fixture bytes");

        (name, bytes)
    }).collect()
}

fn fix_checksum(bytes: &mut [u8]) {
    if bytes.len() >= 12 {
        let checksum = adler32(&bytes[12..]);

        bytes[8..12].copy_from_slice(&checksum.to_le_bytes());
    }
}

fn put_u32(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

// Parse, sweep the public accessors with in-range and extreme indices, and
// hand the result to a fresh Vm. Ok and Err are both acceptable outcomes
// for mutated input; a panic is not.
fn exercise(bytes: &[u8]) -> Result<(), String> {
    let dex = DexFile::parse(bytes)?;

    for idx in [0, 1, dex.strings.len() as u32, u32::MAX] {
        let _ = dex.get_string(idx);
        let _ = dex.get_type_name(idx);
        let _ = dex.get_field(idx);
        let _ = dex.get_method(idx);
    }

    for class_def in &dex.class_defs {
        if let Some(name) = dex.get_type_name(class_def.class_idx) {
            let _ = dex.find_class(name);
        }
    }

    let _ = dex.find_class("LNoSuchClass;");
    let mut vm = Vm::new();

    vm.add_dex(Arc::new(dex));

    Ok(())
}

fn run_case(case: &str, bytes: &[u8], panics: &mut Vec<String>) -> bool {
    match catch_unwind(AssertUnwindSafe(|| exercise(bytes))) {
        Ok(result) => result.is_ok(),
        Err(_) => {
            panics.push(case.to_string());

            false
        }
    }
}

struct XorShift64(u64);

impl XorShift64 {
    fn next(&mut self) -> u64 {
        let mut state = self.0;

        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        self.0 = state;

        state
    }

    fn below(&mut self, bound: usize) -> usize {
        (self.next() % bound as u64) as usize
    }
}

#[test]
fn corpus_seeds_parse() {
    for (name, bytes) in seed_corpus() {
        assert!(DexFile::parse(&bytes).is_ok(), "seed {name} must parse");
    }
}

#[test]
fn malformed_basics_are_errors() {
    let seeds = seed_corpus();
    let seed = &seeds[0].1;

    assert!(DexFile::parse(&[]).is_err());
    assert!(DexFile::parse(&[0u8; 111]).is_err());
    assert!(DexFile::parse(b"not a dex file at all, just text padding to pass the size gate......").is_err());

    let mut bad_magic = seed.clone();

    bad_magic[0] = b'X';
    fix_checksum(&mut bad_magic);
    assert!(DexFile::parse(&bad_magic).is_err(), "bad magic");

    for version in [b"034", b"036", b"040", b"999"] {
        let mut bytes = seed.clone();

        bytes[4..7].copy_from_slice(version);
        fix_checksum(&mut bytes);
        assert!(DexFile::parse(&bytes).is_err(), "unsupported version {version:?}");
    }

    let mut bad_checksum = seed.clone();

    bad_checksum[200] ^= 0xff;
    assert!(DexFile::parse(&bad_checksum).is_err(), "checksum mismatch");

    for header_size in [0, 1, 111] {
        let mut bytes = seed.clone();

        put_u32(&mut bytes, 36, header_size);
        fix_checksum(&mut bytes);
        assert!(DexFile::parse(&bytes).is_err(), "header_size {header_size}");
    }

    let mut bad_endian = seed.clone();

    put_u32(&mut bad_endian, 40, 0x7856_3412);
    fix_checksum(&mut bad_endian);
    assert!(DexFile::parse(&bad_endian).is_err(), "endian tag");

    let mut oversize = seed.clone();

    put_u32(&mut oversize, 32, seed.len() as u32 + 1);
    fix_checksum(&mut oversize);
    assert!(DexFile::parse(&oversize).is_err(), "file_size past end");
}

#[test]
fn truncations_never_panic() {
    let mut panics = Vec::new();

    for (name, seed) in seed_corpus() {
        let lengths = [0, 1, 7, 8, 11, 12, 31, 32, 55, 56, 111, 112, 113, 128, 256, seed.len() / 2, seed.len() - 1];

        for len in lengths {
            if len > seed.len() {
                continue;
            }

            let truncated = &seed[..len];

            if len < 112 {
                assert!(DexFile::parse(truncated).is_err(), "{name} truncated to {len}");
            }

            run_case(&format!("{name} truncated to {len}"), truncated, &mut panics);

            let mut fixed = truncated.to_vec();

            fix_checksum(&mut fixed);
            run_case(&format!("{name} truncated to {len} checksum-fixed"), &fixed, &mut panics);
        }
    }

    assert!(panics.is_empty(), "panics on truncated input: {panics:?}");
}

#[test]
fn header_field_extremes_never_panic() {
    let seeds = seed_corpus();
    let mut panics = Vec::new();

    for (name, seed) in seeds.iter().take(4) {
        for offset in (32..112).step_by(4) {
            for value in [0, 1, 112, seed.len() as u32, seed.len() as u32 + 1, 0x7fff_ffff, 0xffff_ffff] {
                let mut bytes = seed.clone();

                put_u32(&mut bytes, offset, value);
                fix_checksum(&mut bytes);
                run_case(&format!("{name} header[{offset}]={value:#x}"), &bytes, &mut panics);
            }
        }
    }

    assert!(panics.is_empty(), "panics on header extremes: {panics:?}");
}

#[test]
fn deterministic_mutations_never_panic() {
    let seeds = seed_corpus();
    let mut rng = XorShift64(0x9e37_79b9_7f4a_7c15);
    let mut panics = Vec::new();
    let mut parsed_ok = 0usize;
    let mut parsed_err = 0usize;

    for iteration in 0..4000 {
        let (name, seed) = &seeds[rng.below(seeds.len())];
        let mut bytes = seed.clone();
        let edits = 1 + rng.below(16);

        for _ in 0..edits {
            if rng.below(2) == 0 {
                let at = rng.below(bytes.len());

                bytes[at] ^= 1 << rng.below(8);
            } else if bytes.len() >= 4 {
                let at = rng.below(bytes.len() - 3);
                let value = rng.next() as u32;

                put_u32(&mut bytes, at, value);
            }
        }

        if iteration % 2 == 0 {
            fix_checksum(&mut bytes);
        }

        if run_case(&format!("mutation {iteration} of {name}"), &bytes, &mut panics) {
            parsed_ok += 1;
        } else {
            parsed_err += 1;
        }
    }

    assert!(panics.is_empty(), "panics on mutated input: {panics:?}");
    assert!(parsed_ok > 0, "seam never reached a successful parse");
    assert!(parsed_err > 0, "seam never reached a rejected parse");
}

#[test]
fn deterministic_garbage_never_panics() {
    let mut rng = XorShift64(0x1234_5678_9abc_def0);
    let mut panics = Vec::new();

    for iteration in 0..512 {
        let len = rng.below(4096);
        let mut bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();

        if iteration % 2 == 0 && len >= 112 {
            bytes[0..8].copy_from_slice(b"dex\n039\0");
            put_u32(&mut bytes, 32, len as u32);
            put_u32(&mut bytes, 36, 112);
            put_u32(&mut bytes, 40, 0x1234_5678);
            fix_checksum(&mut bytes);
        }

        run_case(&format!("garbage {iteration} len {len}"), &bytes, &mut panics);
    }

    assert!(panics.is_empty(), "panics on garbage input: {panics:?}");
}

#[test]
fn accessor_extremes_on_valid_dex() {
    let seeds = seed_corpus();
    let dex = DexFile::parse(&seeds[0].1).expect("seed parses");

    assert!(dex.get_string(u32::MAX).is_none());
    assert!(dex.get_type_name(u32::MAX).is_none());
    assert!(dex.get_field(u32::MAX).is_none());
    assert!(dex.get_method(u32::MAX).is_none());
    assert!(dex.find_class("").is_none());
    assert!(dex.find_class("LNoSuchClass;").is_none());
}
