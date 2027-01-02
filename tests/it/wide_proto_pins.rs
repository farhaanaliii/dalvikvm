//! Wide proto register-list length pins on fix/validate-width-table
//! 1664813, closing the wide proto gap named in validate_width_pins.
//!
//! Why dex bytes: `ir` is `pub(crate)`, so an external test cannot
//! construct a Program or call validate directly. The one public
//! path into validate is ir::dex::emit, so each case patches the
//! largest method code item of the checked-in
//! ArraysConsolidationBehavior.dex and reads the exact validate
//! verdict back. No shadow parser: the fixture is parsed by
//! DexFile::parse to locate the code item, only code words and the
//! Adler32 checksum are written.
//!
//! Fixture method table entries used, all static so no receiver
//! slot: 17 Long.valueOf (J)Ljava/lang/Long;, 14 Double.valueOf
//! (D)Ljava/lang/Double;, 35 Arrays.fill ([JJ)V. Frozen dex
//! semantics: a wide argument occupies two register-list entries,
//! so the list length must equal the sum of argument widths, not
//! the argument count. J gets the full case set. D shares the same
//! width-2 path (descriptor_width matches J and D in one arm), so
//! D pins only correct and short, which prove D counts two; long
//! and bounds for D would duplicate J behavior exactly. Mixed
//! ([JJ)V widths sum to 3 against 2 arguments, a distinct length,
//! so it pins correct and short; a wide-then-narrow order would
//! sum identically and is skipped for that reason.
//!
//! Unreferenced register lists stay as named in
//! validate_width_pins: unreachable from either frontend and
//! unforgeable while `ir` is pub(crate), unchanged by this lane.

use dalvikvm::dex::DexFile;

const FIXTURE: &str = "tests/fixtures/ArraysConsolidationBehavior.dex";
const RETURN_VOID: u16 = 0x000e;
const INVOKE_STATIC: u16 = 0x71;
const INVOKE_STATIC_RANGE: u16 = 0x77;

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in bytes {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Patch the fixture largest method to `words` plus return-void in
/// a `registers`-register frame, then return the validate verdict
/// via emit.
fn verdict(registers: u16, words: &[u16]) -> Result<(), String> {
    let mut bytes = std::fs::read(FIXTURE).unwrap();
    let dex = DexFile::parse(&bytes).unwrap();
    // EncodedMethod no longer carries code_off (deleted write-only
    // dex field); locate the largest code item by its insns words,
    // which sit 16 bytes after the code item header.
    let code = dex
        .class_defs
        .iter()
        .flat_map(|class| class.direct_methods.iter().chain(&class.virtual_methods))
        .filter_map(|method| method.code.as_ref())
        .max_by_key(|code| code.insns_size)
        .unwrap();
    let needle: Vec<u8> = code.insns.iter().flat_map(|word| word.to_le_bytes()).collect();
    let code_off = bytes
        .windows(needle.len())
        .position(|window| window == needle.as_slice())
        .map(|pos| pos - 16)
        .unwrap();
    let put16 = |bytes: &mut [u8], at: usize, value: u16| {
        bytes[at..at + 2].copy_from_slice(&value.to_le_bytes());
    };
    let put32 = |bytes: &mut [u8], at: usize, value: u32| {
        bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
    };
    put16(&mut bytes, code_off, registers);
    put16(&mut bytes, code_off + 2, 0);
    put16(&mut bytes, code_off + 4, 0);
    put16(&mut bytes, code_off + 6, 0);
    put32(&mut bytes, code_off + 8, 0);
    put32(&mut bytes, code_off + 12, words.len() as u32 + 1);
    for (i, word) in words.iter().chain([RETURN_VOID].iter()).enumerate() {
        put16(&mut bytes, code_off + 16 + i * 2, *word);
    }
    let checksum = adler32(&bytes[12..]);
    put32(&mut bytes, 8, checksum);
    let dex = DexFile::parse(&bytes).unwrap();
    dalvikvm::ir::dex::emit(&dex).map(|_| ())
}

fn list_insn(opcode: u16, index: u16, regs: &[u16]) -> [u16; 3] {
    let mut packed = 0u16;
    for (i, reg) in regs.iter().take(4).enumerate() {
        packed |= reg << (i * 4);
    }
    let fifth = regs.get(4).copied().unwrap_or(0);
    [opcode | (fifth << 8) | ((regs.len() as u16) << 12), index, packed]
}

fn check(case: &str, registers: u16, words: &[u16], expected: &Result<(), String>) {
    assert_eq!(&verdict(registers, words), expected, "{case}");
}

fn length_err(got: usize, want: usize) -> Result<(), String> {
    Err(format!(
        "insn 0 register list length {got} does not match {want} arguments"
    ))
}

#[test]
fn long_proto_list_length_is_two_slots() {
    // Long.valueOf (J), method 17, 2-register frame.
    let cases: &[(&str, &[u16], Result<(), String>)] = &[
        ("J {v0, v1} correct", &[0, 1], Ok(())),
        ("J {v0} short", &[0], length_err(1, 2)),
        ("J {} empty", &[], length_err(0, 2)),
        ("J {v0, v1, v0} long", &[0, 1, 0], length_err(3, 2)),
        (
            "J {v1, v2} wide second slot past frame",
            &[1, 2],
            Err("insn 0 register list register 2 width 1 out of range (2 registers)".into()),
        ),
    ];
    for (case, regs, expected) in cases {
        check(case, 2, &list_insn(INVOKE_STATIC, 17, regs), expected);
    }
    // Range form of the same call: count is slots, not arguments.
    check(
        "J range v0 count 2 correct",
        2,
        &[INVOKE_STATIC_RANGE | (2 << 8), 17, 0],
        &Ok(()),
    );
    check(
        "J range v0 count 1 short",
        2,
        &[INVOKE_STATIC_RANGE | (1 << 8), 17, 0],
        &length_err(1, 2),
    );
}

#[test]
fn double_proto_list_length_is_two_slots() {
    // Double.valueOf (D), method 14. Correct and short only: long
    // and bounds share the J path exactly, see header.
    check(
        "D {v0, v1} correct",
        2,
        &list_insn(INVOKE_STATIC, 14, &[0, 1]),
        &Ok(()),
    );
    check(
        "D {v0} short",
        2,
        &list_insn(INVOKE_STATIC, 14, &[0]),
        &length_err(1, 2),
    );
}

#[test]
fn mixed_wide_narrow_list_length_sums_widths() {
    // Arrays.fill ([JJ)V, method 35: widths 1 + 2 = 3 slots for
    // 2 arguments, 3-register frame.
    check(
        "mixed {v0, v1, v2} correct",
        3,
        &list_insn(INVOKE_STATIC, 35, &[0, 1, 2]),
        &Ok(()),
    );
    check(
        "mixed {v0, v1} short, J counted once",
        3,
        &list_insn(INVOKE_STATIC, 35, &[0, 1]),
        &length_err(2, 3),
    );
    check(
        "mixed {v0, v1, v2, v0} long",
        3,
        &list_insn(INVOKE_STATIC, 35, &[0, 1, 2, 0]),
        &length_err(4, 3),
    );
}
