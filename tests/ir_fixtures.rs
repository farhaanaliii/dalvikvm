//! Canonical IR fixture corpus checks.
//!
//! The smali frontend and IR execution do not exist on this branch yet,
//! so these tests validate the corpus the frontend must satisfy: paired
//! smali and expected-IR files, Stage 1 canonical vocabulary, instruction
//! index targets, register bounds, label resolution, hostile defect
//! presence, and full Op coverage. When the frontend lands, the same
//! pairs become direct frontend diffs with no fixture rewrite.
//!
//! Temporary duplication: OPS and OPERANDS below are string copies of the
//! Stage 1 enums from feat/ir-core 739a1db, because dev 532ec84 has no ir
//! module to import. Required follow-up at integration: replace both
//! lists by importing the real Op and Operand enums. Not optional.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const OPS: &[&str] = &[
    "Nop", "Move", "MoveResult", "MoveException", "Return", "Const", "ConstString", "ConstClass",
    "Monitor", "CheckCast", "InstanceOf", "ArrayLength", "NewInstance", "NewArray",
    "FilledNewArray", "FillArrayData", "Throw", "Goto", "Switch", "Compare", "Branch", "ArrayGet",
    "ArrayPut", "InstanceGet", "InstancePut", "StaticGet", "StaticPut", "Invoke", "Unary",
    "Binary", "BinaryLit",
];

const OPERANDS: &[&str] = &[
    "None", "Reg", "Lit32", "StringRef", "TypeRef", "FieldRef", "MethodRef", "BranchTarget",
    "PayloadRef",
];

fn ir_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ir")
}

fn stems(dir: &Path, ext: &str) -> BTreeSet<String> {
    fs::read_dir(dir)
        .unwrap()
        .filter_map(|entry| {
            let path = entry.unwrap().path();
            (path.extension().is_some_and(|e| e == ext))
                .then(|| path.file_stem().unwrap().to_str().unwrap().to_string())
        })
        .collect()
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

struct Method {
    registers: u32,
    insns: Vec<Vec<String>>,
    payloads: usize,
}

fn parse_expected(text: &str) -> Vec<Method> {
    let mut methods = Vec::new();
    let mut current: Option<Method> = None;

    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("result ") {
            continue;
        }

        if line.starts_with("method ") {
            if let Some(method) = current.take() {
                methods.push(method);
            }

            let registers = line
                .split_whitespace()
                .skip_while(|word| *word != "registers")
                .nth(1)
                .unwrap()
                .parse()
                .unwrap();
            current = Some(Method { registers, insns: Vec::new(), payloads: 0 });
            continue;
        }

        if line.starts_with("class ") || line.starts_with("field ") {
            continue;
        }

        let method = current.as_mut().expect("insn outside method");

        if line.starts_with("payload ") {
            method.payloads += 1;
            continue;
        }

        if line.starts_with("try ") {
            continue;
        }

        method.insns.push(line.split_whitespace().map(str::to_string).collect());
    }

    if let Some(method) = current.take() {
        methods.push(method);
    }

    methods
}

#[test]
fn positive_fixtures_are_paired() {
    let dir = ir_dir();
    assert_eq!(stems(&dir, "smali"), stems(&dir, "expected-ir"));
    assert!(stems(&dir, "smali").len() >= 6);
}

#[test]
fn expected_ir_uses_canonical_vocabulary_and_valid_targets() {
    let dir = ir_dir();
    let mut covered = BTreeSet::new();

    for stem in stems(&dir, "expected-ir") {
        let text = read(&dir, &format!("{stem}.expected-ir"));
        assert!(text.contains("result "), "{stem}: missing result line");

        for method in parse_expected(&text) {
            let count = method.insns.len();

            for (index, insn) in method.insns.iter().enumerate() {
                assert_eq!(insn[0], index.to_string(), "{stem}: insn indexes must be dense");
                assert!(OPS.contains(&insn[1].as_str()), "{stem}: unknown Op {}", insn[1]);
                assert!(
                    OPERANDS.contains(&insn[2].as_str()),
                    "{stem}: unknown Operand {}",
                    insn[2]
                );
                covered.insert(insn[1].clone());

                let field = |name: &str| {
                    insn.windows(2)
                        .find(|pair| pair[0] == name)
                        .map(|pair| pair[1].clone())
                };

                if let Some(dst) = field("dst") {
                    let dst: u32 = dst.parse().unwrap();
                    assert!(dst < method.registers, "{stem}: dst {dst} out of registers");
                }

                match insn[2].as_str() {
                    "BranchTarget" => {
                        let target: usize = field("src").unwrap().parse().unwrap();
                        assert!(target < count, "{stem}: branch target {target} out of range");
                    }
                    "PayloadRef" => {
                        let payload: usize = field("src").unwrap().parse().unwrap();
                        assert!(payload < method.payloads, "{stem}: payload {payload} missing");
                    }
                    "Reg" => {
                        let src: u32 = field("src").unwrap().parse().unwrap();
                        assert!(src < method.registers, "{stem}: src {src} out of registers");
                    }
                    _ => {}
                }

                if matches!(insn[1].as_str(), "Invoke" | "FilledNewArray") {
                    let regs = field("regs").unwrap_or_else(|| panic!("{stem}: missing regs list"));
                    if regs != "-" {
                        for reg in regs.split(',') {
                            let reg: u32 = reg.parse().unwrap();
                            assert!(reg < method.registers, "{stem}: reg {reg} out of registers");
                        }
                    }
                }
            }
        }
    }

    let missing: Vec<_> = OPS.iter().filter(|op| !covered.contains(**op)).collect();
    assert!(missing.is_empty(), "Ops with no fixture coverage: {missing:?}");
}

#[test]
fn smali_labels_resolve_and_registers_fit() {
    let dir = ir_dir();

    for stem in stems(&dir, "smali") {
        let text = read(&dir, &format!("{stem}.smali"));
        assert!(text.contains(".class "), "{stem}: missing .class");
        assert!(text.contains(".super "), "{stem}: missing .super");

        let defined: BTreeSet<&str> = text
            .lines()
            .map(str::trim)
            .filter(|line| line.starts_with(':'))
            .map(|line| line.split_whitespace().next().unwrap())
            .collect();

        for line in text.lines() {
            for word in line.split(|c: char| c.is_whitespace() || c == ',' || c == '{' || c == '}') {
                if word.starts_with(':') && word.len() > 1 && !line.trim_start().starts_with(word) {
                    assert!(defined.contains(word), "{stem}: undefined label {word}");
                }
            }
        }

        let mut registers = 0u32;
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix(".registers ") {
                registers = rest.trim().parse().unwrap();
            }

            for word in line.split(|c: char| !c.is_ascii_alphanumeric()) {
                if word.len() > 1 && (word.starts_with('v') || word.starts_with('p')) {
                    if let Ok(reg) = word[1..].parse::<u32>() {
                        assert!(reg < registers, "{stem}: register {word} >= .registers {registers}");
                    }
                }
            }
        }
    }
}

#[test]
fn hostile_fixtures_are_paired_and_defects_present() {
    let dir = ir_dir().join("hostile");
    assert_eq!(stems(&dir, "smali"), stems(&dir, "error"));
    assert!(stems(&dir, "smali").len() >= 8);

    for stem in stems(&dir, "error") {
        let error = read(&dir, &format!("{stem}.error"));
        let smali = read(&dir, &format!("{stem}.smali"));
        assert!(error.contains("category "), "{stem}: missing category");
        assert!(error.contains("no panic"), "{stem}: must demand clean failure");

        let category = error
            .lines()
            .find_map(|line| line.strip_prefix("category "))
            .unwrap()
            .trim();

        let defect_present = match category {
            "undefined-label" => smali.contains("goto :missing") && !smali.contains("\n    :missing"),
            "duplicate-method" => smali.matches(".method public static f()V").count() == 2,
            "bad-descriptor" => smali.contains("f(LMissing)"),
            "register-overflow" => smali.contains("v7") && smali.contains(".registers 2"),
            "wide-pair-overflow" => smali.contains("move-wide v1, p0"),
            "unterminated-string" => smali.matches('"').count() % 2 == 1,
            "unknown-opcode" => smali.contains("frobnicate"),
            "undefined-handler" => smali.contains(":nowhere") && !smali.contains("\n    :nowhere"),
            other => panic!("{stem}: unknown hostile category {other}"),
        };

        assert!(defect_present, "{stem}: declared defect {category} not present in source");
    }
}

#[test]
fn dex_equal_diff_seed_corpus_exists() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for seed in ["ArrayAccessBehavior", "ArrayStoreBehavior", "StringsBehavior"] {
        assert!(fixtures.join(format!("{seed}.dex")).exists(), "missing seed {seed}");
    }

    let readme = read(&ir_dir(), "README.md");
    assert!(readme.contains("Dex equal-diff corpus plan"));
    assert!(readme.contains("blocked"), "hello execution status must be stated plainly");
}
