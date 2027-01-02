//! Validate register-width pins for Unary and Binary sub-operations,
//! plus referenced register-list bounds, on feat/ir-validate ce377ef.
//!
//! Why dex bytes: `ir` is `pub(crate)`, so an external test cannot
//! construct a Program or call validate directly, and the smali
//! frontend on this base has no Unary or Binary mnemonics. The one
//! public path into validate for these ops is ir::dex::emit, so
//! each case patches the main method code item of the checked-in
//! IntegerMinMaxBehavior.dex (registers 2, ins 0, no tries, no
//! debug) and reads the exact validate verdict back. No shadow
//! parser: the fixture is parsed by DexFile::parse to locate the
//! code item, only code words and the Adler32 checksum are written.
//!
//! Expected widths are the frozen dex semantics (subop numbering is
//! dex opcode order, src/ir/mod.rs subop_limit): a wide value at v1
//! with 2 registers must reject, a narrow value at v1 must accept.
//! Dst, src, and aux are probed separately with the other registers
//! at v0, where any width fits.
//!
//! Every Unary and Binary case below asserts frozen behavior. The
//! two former dst gaps are corrected in reg_widths: subop 10
//! (long-to-float, narrow dst) is out of the wide dst table, so v1
//! accepts where it over-rejected; subop 16 (double-to-long, wide
//! dst) is in, so v1 rejects where it under-rejected.
//!
//! Fix lane 737c311 comparison, read-only, no src cherry-picked:
//! its Unary dst table (1,3,5,6,8,11,13,16) diverges from frozen at
//! subops 1, 2, and 14; its Unary src table diverges at subops 1
//! and 2; its Binary table matches frozen on every valid subop.
//! Validate now matches frozen on every case below and diverges
//! from the fix lane only at Unary dst 1, 2, 14 and src 1, 2.
//!
//! Unreferenced register lists: the fix lane bounds-checked every
//! list in Code.register_lists, validate checks only lists an insn
//! references, plus referenced length against the proto. An
//! unreferenced list cannot be produced by either frontend (dex
//! emit and smali lower build a list only for the insn that uses
//! it) and cannot be forged here while `ir` is pub(crate), so that
//! case is unreachable from tests on this base, named not faked.
//! Referenced cases below pin entry bounds and length exactly,
//! including length mismatches the fix lane accepted.

use dalvikvm::dex::DexFile;

const FIXTURE: &str = "tests/fixtures/IntegerMinMaxBehavior.dex";
const RETURN_VOID: u16 = 0x000e;

fn adler32(bytes: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for byte in bytes {
        a = (a + *byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    (b << 16) | a
}

/// Patch the fixture main method to `words` plus return-void in a
/// 2-register frame, then return the validate verdict via emit.
fn verdict(words: &[u16]) -> Result<(), String> {
    let mut bytes = std::fs::read(FIXTURE).unwrap();
    let dex = DexFile::parse(&bytes).unwrap();
    // EncodedMethod no longer carries code_off (deleted write-only
    // dex field); locate the largest code item by its insns words,
    // which sit 16 bytes after the code item header.
    let code = dex.class_defs[0]
        .direct_methods
        .iter()
        .chain(&dex.class_defs[0].virtual_methods)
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
    put16(&mut bytes, code_off, 2);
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

fn check(case: &str, words: &[u16], expected: &Result<(), String>) {
    assert_eq!(&verdict(words), expected, "{case}");
}

fn reject(what: &str, width: u16) -> Result<(), String> {
    Err(format!(
        "insn 0 {what} register 1 width {width} out of range (2 registers)"
    ))
}

// (name, dst wide, src wide) in frozen dex opcode order.
const UNARY: &[(&str, bool, bool)] = &[
    ("neg-int", false, false),
    ("not-int", false, false),
    ("neg-long", true, true),
    ("not-long", true, true),
    ("neg-float", false, false),
    ("neg-double", true, true),
    ("int-to-long", true, false),
    ("int-to-float", false, false),
    ("int-to-double", true, false),
    ("long-to-int", false, true),
    ("long-to-float", false, true),
    ("long-to-double", true, true),
    ("float-to-int", false, false),
    ("float-to-long", true, false),
    ("float-to-double", true, false),
    ("double-to-int", false, true),
    ("double-to-long", true, true),
    ("double-to-float", false, true),
    ("int-to-byte", false, false),
    ("int-to-char", false, false),
    ("int-to-short", false, false),
];

#[test]
fn unary_widths_match_frozen() {
    for (subop, (name, dst_wide, src_wide)) in UNARY.iter().enumerate() {
        let opcode = 0x7b + subop as u16;
        let dst_word = opcode | (1 << 8);
        let dst_expected = if *dst_wide { reject("dst", 2) } else { Ok(()) };
        check(&format!("unary {subop} {name} dst v1"), &[dst_word], &dst_expected);
        let src_word = opcode | (1 << 12);
        let src_expected = if *src_wide { reject("src", 2) } else { Ok(()) };
        check(&format!("unary {subop} {name} src v1"), &[src_word], &src_expected);
    }
}

const BINARY_NAMES: &[&str] = &[
    "add-int", "sub-int", "mul-int", "div-int", "rem-int", "and-int", "or-int", "xor-int",
    "shl-int", "shr-int", "ushr-int", "add-long", "sub-long", "mul-long", "div-long", "rem-long",
    "and-long", "or-long", "xor-long", "shl-long", "shr-long", "ushr-long", "add-float",
    "sub-float", "mul-float", "div-float", "rem-float", "add-double", "sub-double", "mul-double",
    "div-double", "rem-double",
];

#[test]
fn binary_widths_match_frozen_on_every_subop() {
    for (subop, name) in BINARY_NAMES.iter().enumerate() {
        let opcode = 0x90 + subop as u16;
        let wide = (11..=21).contains(&subop) || (27..=31).contains(&subop);
        let expected = |what: &str| if wide { reject(what, 2) } else { Ok(()) };
        check(
            &format!("binary {subop} {name} dst v1"),
            &[opcode | (1 << 8), 0],
            &expected("dst"),
        );
        check(
            &format!("binary {subop} {name} src v1"),
            &[opcode, 1],
            &expected("src"),
        );
        check(
            &format!("binary {subop} {name} aux v1"),
            &[opcode, 1 << 8],
            &expected("aux"),
        );
    }
}

fn list_insn(opcode: u16, index: u16, regs: &[u16]) -> [u16; 3] {
    let mut packed = 0u16;
    for (i, reg) in regs.iter().take(4).enumerate() {
        packed |= reg << (i * 4);
    }
    let fifth = regs.get(4).copied().unwrap_or(0);
    [opcode | (fifth << 8) | ((regs.len() as u16) << 12), index, packed]
}

#[test]
fn referenced_register_lists_pin_bounds_and_length() {
    // Fixture method table: 0 <init> ()V, 2 println (I)V, 3 max (II)I.
    // Type table index 7 is [Ljava/lang/String;.
    let cases: &[(&str, [u16; 3], Result<(), String>)] = &[
        ("invoke println {v1}", list_insn(0x71, 2, &[1]), Ok(())),
        (
            "invoke println {v2}",
            list_insn(0x71, 2, &[2]),
            Err("insn 0 register list register 2 width 1 out of range (2 registers)".into()),
        ),
        (
            "invoke println {}",
            list_insn(0x71, 2, &[]),
            Err("insn 0 register list length 0 does not match 1 arguments".into()),
        ),
        (
            "invoke println {v0, v1}",
            list_insn(0x71, 2, &[0, 1]),
            Err("insn 0 register list length 2 does not match 1 arguments".into()),
        ),
        ("invoke init {}", list_insn(0x71, 0, &[]), Ok(())),
        (
            "invoke init {v0}",
            list_insn(0x71, 0, &[0]),
            Err("insn 0 register list length 1 does not match 0 arguments".into()),
        ),
        ("invoke max {v0, v1}", list_insn(0x71, 3, &[0, 1]), Ok(())),
        (
            "invoke max {v1}",
            list_insn(0x71, 3, &[1]),
            Err("insn 0 register list length 1 does not match 2 arguments".into()),
        ),
        ("filled-new-array {v1}", list_insn(0x24, 7, &[1]), Ok(())),
        ("filled-new-array {}", list_insn(0x24, 7, &[]), Ok(())),
        (
            "filled-new-array {v2}",
            list_insn(0x24, 7, &[2]),
            Err("insn 0 register list register 2 width 1 out of range (2 registers)".into()),
        ),
    ];
    for (case, words, expected) in cases {
        check(case, words, expected);
    }
}
