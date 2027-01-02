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

// Repeated-offset amplification: one shared code item, interface list, or
// annotation set referenced from many places must charge the materialized
// copies to the amplification budget instead of allocating without bound.
fn uleb(mut value: u32, out: &mut Vec<u8>) {
    loop {
        let byte = (value & 0x7f) as u8;
        value >>= 7;
        if value == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

fn uleb5(value: u32, out: &mut Vec<u8>) {
    out.extend_from_slice(&[
        (value & 0x7f) as u8 | 0x80,
        ((value >> 7) & 0x7f) as u8 | 0x80,
        ((value >> 14) & 0x7f) as u8 | 0x80,
        ((value >> 21) & 0x7f) as u8 | 0x80,
        (value >> 28) as u8,
    ]);
}

// Minimal dex: fixed tables plus `class_count` class defs whose
// interfaces/annotations/class_data offsets all point at shared blobs
// appended after the string data. Blob offsets are known only after the
// tables are sized, so blobs are built by a closure receiving them.
fn amplification_dex(class_count: usize, slots: [Option<usize>; 3], make_blobs: impl Fn(&[usize]) -> Vec<Vec<u8>>) -> Vec<u8> {
    let mut strings: Vec<String> = ["LMain;", "Ljava/lang/Object;", "V", "main", "I", "LAnn;", "value"].iter().map(|s| s.to_string()).collect();
    let mut types: Vec<u32> = vec![0, 1, 2, 4, 5];
    let mut class_type_idxs = Vec::new();
    for i in 0..class_count {
        strings.push(format!("LC{i};"));
        types.push(strings.len() as u32 - 1);
        class_type_idxs.push(types.len() as u32 - 1);
    }
    if class_count == 0 {
        class_type_idxs.push(0);
    }
    let class_defs = class_type_idxs.len();
    let string_ids_off = 112usize;
    let type_ids_off = string_ids_off + 4 * strings.len();
    let proto_ids_off = type_ids_off + 4 * types.len();
    let field_ids_off = proto_ids_off + 12;
    let method_ids_off = field_ids_off + 8;
    let class_defs_off = method_ids_off + 8;
    let data_off = class_defs_off + 32 * class_defs;

    let mut string_offsets = Vec::new();
    let mut pos = data_off;
    for s in &strings {
        string_offsets.push(pos);
        pos += 1 + s.len() + 1;
    }
    // Probe blob sizes with zero offsets; blob builders use fixed-width
    // uleb5 for offsets so sizes do not depend on the offset values.
    let probe = make_blobs(&[0; 8]);
    let mut blob_offsets = Vec::new();
    for blob in &probe {
        blob_offsets.push(pos);
        pos += blob.len();
    }
    let blobs = make_blobs(&blob_offsets);
    let file_size = pos;

    let mut out = vec![0u8; file_size];
    out[0..8].copy_from_slice(b"dex\n039\0");
    let header = [file_size as u32, 112, 0x1234_5678, 0, 0, 0,
        strings.len() as u32, string_ids_off as u32, types.len() as u32, type_ids_off as u32,
        1, proto_ids_off as u32, 1, field_ids_off as u32, 1, method_ids_off as u32,
        class_defs as u32, class_defs_off as u32, (file_size - data_off) as u32, data_off as u32];
    for (i, value) in header.iter().enumerate() {
        put_u32(&mut out, 32 + 4 * i, *value);
    }
    for (i, offset) in string_offsets.iter().enumerate() {
        put_u32(&mut out, string_ids_off + 4 * i, *offset as u32);
        let s = &strings[i];
        out[offset + 1..offset + 1 + s.len()].copy_from_slice(s.as_bytes());
        out[*offset] = s.len() as u8;
    }
    for (i, t) in types.iter().enumerate() {
        put_u32(&mut out, type_ids_off + 4 * i, *t);
    }
    put_u32(&mut out, proto_ids_off, 2);
    put_u32(&mut out, proto_ids_off + 4, 2);
    // field: class 0, type 3 (I), name 6 (value)
    out[field_ids_off..field_ids_off + 2].copy_from_slice(&0u16.to_le_bytes());
    out[field_ids_off + 2..field_ids_off + 4].copy_from_slice(&3u16.to_le_bytes());
    put_u32(&mut out, field_ids_off + 4, 6);
    // method: class 0, proto 0, name 3 (main)
    put_u32(&mut out, method_ids_off + 4, 3);
    for (i, class_idx) in class_type_idxs.iter().enumerate() {
        let base = class_defs_off + 32 * i;
        put_u32(&mut out, base, *class_idx);
        put_u32(&mut out, base + 4, 1);
        put_u32(&mut out, base + 8, 1);
        put_u32(&mut out, base + 16, u32::MAX);
        // interfaces, annotations, class_data slots point at chosen blobs
        for (slot, blob) in [(12usize, slots[0]), (20, slots[1]), (24, slots[2])] {
            if let Some(blob) = blob {
                put_u32(&mut out, base + slot, blob_offsets[blob] as u32);
            }
        }
    }
    for (blob, offset) in blobs.iter().zip(&blob_offsets) {
        out[*offset..offset + blob.len()].copy_from_slice(blob);
    }
    fix_checksum(&mut out);
    out
}

#[test]
fn repeated_code_item_amplification_is_rejected() {
    // 5000 encoded methods sharing one 20000-insn code item: 75 KB of
    // dex materializing 200 MB of instruction copies before the fix.
    let bytes = amplification_dex(0, [None, None, Some(2)], |offs| {
        let mut cdata = Vec::new();
        uleb(0, &mut cdata);
        uleb(0, &mut cdata);
        uleb(5000, &mut cdata);
        uleb(0, &mut cdata);
        for _ in 0..5000 {
            uleb(0, &mut cdata);
            uleb(9, &mut cdata);
            uleb5(offs[3] as u32, &mut cdata);
        }
        let mut code = Vec::new();
        code.extend_from_slice(&2u16.to_le_bytes());
        code.extend_from_slice(&0u16.to_le_bytes());
        code.extend_from_slice(&0u16.to_le_bytes());
        code.extend_from_slice(&0u16.to_le_bytes());
        code.extend_from_slice(&0u32.to_le_bytes());
        code.extend_from_slice(&20000u32.to_le_bytes());
        code.resize(code.len() + 40000, 0);
        vec![Vec::new(), Vec::new(), cdata, code]
    });
    let err = DexFile::parse(&bytes).err().expect("repeated code item must hit the budget");
    assert!(err.contains("amplification budget"), "unexpected error: {err}");
}

#[test]
fn repeated_interface_list_amplification_is_rejected() {
    // 2000 classes sharing one 20000-entry interface list.
    let bytes = amplification_dex(2000, [Some(0), None, None], |_offs| {
        let mut list = Vec::new();
        list.extend_from_slice(&20000u32.to_le_bytes());
        for _ in 0..20000 {
            list.extend_from_slice(&1u16.to_le_bytes());
        }
        vec![list]
    });
    let err = DexFile::parse(&bytes).err().expect("repeated interface list must hit the budget");
    assert!(err.contains("amplification budget"), "unexpected error: {err}");
}

#[test]
fn repeated_annotation_set_amplification_is_rejected() {
    // 100 classes sharing one annotation directory whose set holds 2000
    // references to one 20-element annotation item.
    let bytes = amplification_dex(100, [None, Some(1), None], |offs| {
        let mut dir = Vec::new();
        dir.extend_from_slice(&(offs[2] as u32).to_le_bytes());
        dir.extend_from_slice(&0u32.to_le_bytes());
        dir.extend_from_slice(&0u32.to_le_bytes());
        dir.extend_from_slice(&0u32.to_le_bytes());
        let mut set = Vec::new();
        set.extend_from_slice(&2000u32.to_le_bytes());
        for _ in 0..2000 {
            set.extend_from_slice(&(offs[3] as u32).to_le_bytes());
        }
        let mut item = vec![0u8];
        uleb(4, &mut item);
        uleb(20, &mut item);
        for _ in 0..20 {
            uleb(6, &mut item);
            item.push(0x17);
            item.push(6);
        }
        vec![Vec::new(), dir, set, item]
    });
    let err = DexFile::parse(&bytes).err().expect("repeated annotation set must hit the budget");
    assert!(err.contains("amplification budget"), "unexpected error: {err}");
}
