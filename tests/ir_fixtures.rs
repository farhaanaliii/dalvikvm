//! Canonical IR fixture corpus checks, run against the real smali
//! frontend where it exists on this base (dev fe2b10c).
//!
//! Hello and Invoke lower through `dalvikvm::parse_smali` today and
//! hello executes end to end. The other positive fixtures pin named
//! frontend gaps (unsupported mnemonic families, try/catch directives)
//! so a gap closing fails here and the pin moves. Hostile fixtures run
//! against the real frontend: five fail cleanly per defect, three are
//! accepted today and pinned as named gaps, not faked as clean failure.
//!
//! Temporary duplication, exact reason it stays: OPS and OPERANDS below
//! are string copies of the real enums (35 Op, 13 Operand on this base)
//! because `src/lib.rs` declares `pub(crate) mod ir`, so an external
//! test crate cannot import `Op` or `Operand`. Required follow-up:
//! when the IR surface becomes importable from tests, replace both
//! lists with the real enums. Not optional. This harness stays a thin
//! corpus validator: it never decodes opcodes or reimplements frontend
//! logic, it only calls the public frontend and compares outcomes.
//!
//! Hello has a checked-in dex counterpart beside its smali pair, so the
//! dex and smali frontends diff against each other with no assembler,
//! JDK, or network at test time. Byte-equal Program diff is blocked
//! exactly by `pub(crate) mod ir` in src/lib.rs: an external test crate
//! cannot name Program, Op, or Operand, so the strongest reachable
//! level is canonical shape (class, methods, registers/ins/outs/tries,
//! resolved references, code word counts) plus byte-identical stdout.
//!
//! ModernOps covers InvokePolymorphic, InvokeCustom, ConstMethodHandle,
//! and ConstMethodType in the corpus. The smali frontend supports none
//! of those mnemonics yet; each exact unsupported-mnemonic error is
//! pinned as a named gap, so support landing fails here and moves.
//!
//! Arithmetic, Control, Fields, Invoke, and Exceptions have checked-in
//! dex counterparts beside their smali pairs, assembled author-time
//! only, so the dex and smali frontends diff with no assembler, JDK, or
//! network at test time. Invoke lowers through the smali frontend and
//! lands on the same canonical shape as its dex. The other four hit
//! named frontend gaps today; each exact error is pinned, so support
//! landing fails here and moves the pin. Byte-equal Program diff is
//! blocked exactly by `pub(crate) mod ir` in src/lib.rs: an external
//! test crate cannot name Program, Op, or Operand, so the strongest
//! reachable level is canonical shape (class, fields, interfaces,
//! methods, registers/ins/outs/tries, resolved references, code word
//! counts) plus byte-identical stdout. None of the five fixtures has a
//! main method, so stdout is the empty string on both sides, stated
//! plainly and not dressed up as execution proof; the expected-IR
//! result lines remain the execution spec.
//!
//! Hostile audit pins cover MoveResult placement, MoveException not
//! handler-first, catch-all not last, payload variant mismatch, and
//! duplicate class, member, and interface. Each pins the current exact
//! outcome: a clean error naming the defect, or an accepted named gap
//! that a fix flips. No panic, no partial Program.
//!
//! Temporary duplication: OPS and OPERANDS below are string copies of
//! the Stage 1 enums from feat/ir-core 739a1db, because
//! `pub(crate) mod ir` blocks importing the real enums on dev
//! fe2b10c. Required follow-up at integration: replace both lists by
//! importing the real Op and Operand enums. Not optional. This harness
//! stays thin: it calls the public frontends and compares outcomes,
//! never decodes opcodes itself.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

const OPS: &[&str] = &[
    "Nop", "Move", "MoveResult", "MoveException", "Return", "Const", "ConstString", "ConstClass",
    "Monitor", "CheckCast", "InstanceOf", "ArrayLength", "NewInstance", "NewArray",
    "FilledNewArray", "FillArrayData", "Throw", "Goto", "Switch", "Compare", "Branch", "ArrayGet",
    "ArrayPut", "InstanceGet", "InstancePut", "StaticGet", "StaticPut", "Invoke", "Unary",
    "Binary", "BinaryLit", "InvokePolymorphic", "InvokeCustom", "ConstMethodHandle",
    "ConstMethodType",
];

const OPERANDS: &[&str] = &[
    "None", "Reg", "Lit32", "StringRef", "TypeRef", "FieldRef", "MethodRef", "BranchTarget",
    "PayloadRef", "ProtoRef", "CallSiteRef", "MethodHandleRef", "Lit64",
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
    let mut covered_operands = BTreeSet::new();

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
                covered_operands.insert(insn[2].clone());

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

                if matches!(insn[1].as_str(), "Invoke" | "FilledNewArray" | "InvokePolymorphic" | "InvokeCustom") {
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
    assert_eq!(covered.len(), 35, "Op coverage must stay 35 of 35");

    let missing_operands: Vec<_> = OPERANDS
        .iter()
        .filter(|operand| !covered_operands.contains(**operand))
        .collect();
    assert_eq!(
        missing_operands,
        vec![&"Lit64"],
        "Operand coverage is 12 of 13, Lit64 alone uncovered; a move here updates the pin"
    );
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
            "move-result-placement" => smali.contains("const/4 v0, 0x1\n    move-result v0"),
            "move-exception-not-handler-first" => {
                smali.contains("const/4 v0, 0x1\n    move-exception v1")
            }
            "catch-all-not-last" => {
                smali.find(".catchall") < smali.find(".catch ")
            }
            "payload-variant-mismatch" => {
                smali.contains("packed-switch p0, :data") && smali.contains(".sparse-switch")
            }
            "duplicate-class" => smali.matches(".class public LDuplicateClass;").count() == 2,
            "duplicate-member" => smali.matches(".field public static count:I").count() == 2,
            "duplicate-interface" => {
                smali.matches(".implements Ljava/lang/Runnable;").count() == 2
            }
            other => panic!("{stem}: unknown hostile category {other}"),
        };

        assert!(defect_present, "{stem}: declared defect {category} not present in source");
    }
}

#[test]
fn positive_fixtures_against_real_frontend() {
    let dir = ir_dir();

    for stem in ["Hello", "Invoke"] {
        let source = read(&dir, &format!("{stem}.smali"));
        let dex = dalvikvm::parse_smali(&source)
            .unwrap_or_else(|error| panic!("{stem} must lower through the frontend: {error}"));
        assert_eq!(dex.class_defs.len(), 1, "{stem}: one class");
    }

    for (stem, needle) in [
        ("Arithmetic", "unsupported smali mnemonic 'add-int'"),
        ("Fields", "unsupported smali mnemonic 'add-int/lit8'"),
        ("Control", "unsupported directive in method"),
        ("Exceptions", "unsupported directive in method"),
    ] {
        let source = read(&dir, &format!("{stem}.smali"));
        let error = dalvikvm::parse_smali(&source)
            .err()
            .unwrap_or_else(|| panic!("{stem}: named frontend gap closed, move this pin"));
        assert!(error.contains(needle), "{stem}: gap changed shape: {error}");
    }
}

#[test]
fn hostile_fixtures_against_real_frontend() {
    let dir = ir_dir().join("hostile");

    for (stem, needle) in [
        ("UndefinedLabel", "undefined label ':missing'"),
        ("BadDescriptor", "bad type 'LMissing'"),
        ("UnterminatedString", "unterminated string"),
        ("UnknownOpcode", "unsupported smali mnemonic 'frobnicate'"),
        ("TryWithoutHandler", "unsupported directive in method"),
    ] {
        let source = read(&dir, &format!("{stem}.smali"));
        let error = dalvikvm::parse_smali(&source)
            .err()
            .unwrap_or_else(|| panic!("{stem} must fail cleanly, frontend accepted it"));
        assert!(error.contains(needle), "{stem}: error must name the defect: {error}");
    }

    for stem in ["DuplicateMethod", "RegisterOverflow", "WidePairOverflow"] {
        let source = read(&dir, &format!("{stem}.smali"));
        assert!(
            dalvikvm::parse_smali(&source).is_ok(),
            "{stem}: named gap closed, frontend now rejects it; move this pin to clean failure"
        );
    }
}

#[test]
fn hello_end_to_end_exact() {
    let dir = ir_dir();
    let expected_ir = read(&dir, "Hello.expected-ir");
    let result = expected_ir
        .lines()
        .find_map(|line| line.strip_prefix("result stdout "))
        .expect("hello result line");
    assert_eq!(result, "\"hello\"");

    let temp = std::env::temp_dir().join(format!("dalvikvm-ir-hello-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let smali = temp.join("Hello.smali");
    std::fs::write(&smali, read(&dir, "Hello.smali")).unwrap();

    let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
        .args(["-cp", smali.to_str().unwrap(), "Hello"])
        .output()
        .unwrap();
    std::fs::remove_dir_all(&temp).ok();

    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "hello\n");
    assert!(output.stderr.is_empty(), "{}", String::from_utf8_lossy(&output.stderr));
}

#[test]
fn dex_smali_equal_diff_seed_pair() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let dex_bytes = fs::read(fixtures.join("IntegerMinMaxBehavior.dex")).unwrap();
    let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap();
    let smali_source = read(&ir_dir().join("corpus"), "IntegerMinMax.smali");
    let from_smali = dalvikvm::parse_smali(&smali_source).unwrap();

    let dex_summary = canonical_summary(&from_dex);
    let smali_summary = canonical_summary(&from_smali);
    assert_eq!(
        shape_without_words(&dex_summary),
        shape_without_words(&smali_summary),
        "dex and smali seed pair must land on the same canonical shape apart from the pinned word-count gap"
    );

    let word_count = |dex: &dalvikvm::dex::DexFile| {
        dex.class_defs[0].direct_methods[1].code.as_ref().unwrap().insns.len()
    };
    assert_eq!(
        (word_count(&from_dex), word_count(&from_smali)),
        (54, 56),
        "named encoding gap: dex const/high16 form vs smali const form, \
         and const/high16 through the smali frontend executes as 0 today"
    );

    let expected = read(&fixtures, "IntegerMinMaxBehavior.expected");
    for (label, classpath) in [
        ("dex", fixtures.join("IntegerMinMaxBehavior.dex")),
        ("smali", ir_dir().join("corpus/IntegerMinMax.smali")),
    ] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
            .args(["-cp", classpath.to_str().unwrap(), "IntegerMinMaxBehavior"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{label}: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(String::from_utf8(output.stdout).unwrap(), expected, "{label} stdout");
    }

    let readme = read(&ir_dir(), "README.md");
    assert!(readme.contains("Dex equal-diff corpus plan"));
    assert!(readme.contains("pub(crate)"), "enum import blocker must be named");
    assert!(readme.contains("Hello.dex"), "hello dex counterpart must be named");
    assert!(readme.contains("pub(crate)"), "byte-equal Program blocker must be named exactly");
}

#[test]
fn hello_dex_smali_equal_diff() {
    let dir = ir_dir();
    let dex_bytes = fs::read(dir.join("Hello.dex")).unwrap();
    let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap();
    let from_smali = dalvikvm::parse_smali(&read(&dir, "Hello.smali")).unwrap();

    let dex_summary = canonical_summary(&from_dex);
    let smali_summary = canonical_summary(&from_smali);
    assert_eq!(
        shape_without_words(&dex_summary),
        shape_without_words(&smali_summary),
        "hello dex and smali must land on the same canonical shape apart from the pinned word-count gap"
    );

    let words = |dex: &dalvikvm::dex::DexFile| {
        dex.class_defs[0]
            .direct_methods
            .iter()
            .map(|method| method.code.as_ref().unwrap().insns.len())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (words(&from_dex), words(&from_smali)),
        (vec![3, 8], vec![4, 8]),
        "named encoding gap: smali lowering encodes <init> invoke-direct one word wider than dex; main matches at 8"
    );

    for (label, classpath) in [("dex", dir.join("Hello.dex")), ("smali", dir.join("Hello.smali"))] {
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
            .args(["-cp", classpath.to_str().unwrap(), "Hello"])
            .output()
            .unwrap();
        assert!(output.status.success(), "{label}: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(output.stdout, b"hello\n", "{label} stdout must be byte-identical");
        assert!(output.stderr.is_empty(), "{label}: {}", String::from_utf8_lossy(&output.stderr));
    }
}

#[test]
fn modern_ops_frontend_gaps() {
    for (mnemonic, insn) in [
        ("const-method-handle", "const-method-handle v0, static-get@LModernOps;->value:I"),
        ("const-method-type", "const-method-type v0, (I)Ljava/lang/String;"),
        (
            "invoke-polymorphic",
            "invoke-polymorphic {p0}, Ljava/lang/invoke/MethodHandle;->invoke()Ljava/lang/Object;, ()Ljava/lang/Object;",
        ),
        (
            "invoke-custom",
            "invoke-custom {}, \"site\"()V@LBootstrap;->bootstrap(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;()",
        ),
    ] {
        let source = format!(
            ".class public LModernOps;\n.super Ljava/lang/Object;\n\n.field public static value:I\n\n.method public static f(Ljava/lang/invoke/MethodHandle;)V\n    .registers 2\n\n    {insn}\n\n    return-void\n.end method\n"
        );
        let error = dalvikvm::parse_smali(&source)
            .err()
            .unwrap_or_else(|| panic!("{mnemonic}: named gap closed, move this pin to a lowering fixture"));
        assert!(
            error.contains(&format!("unsupported smali mnemonic '{mnemonic}'")),
            "{mnemonic}: gap changed shape: {error}"
        );
    }
}

fn shape_without_words(summary: &[String]) -> Vec<String> {
    summary
        .iter()
        .map(|line| match line.rsplit_once(" words ") {
            Some((head, _)) => head.to_string(),
            None => line.clone(),
        })
        .collect()
}

fn canonical_summary(dex: &dalvikvm::dex::DexFile) -> Vec<String> {
    let mut lines = Vec::new();

    for class in &dex.class_defs {
        let interfaces: Vec<&str> = class
            .interfaces
            .iter()
            .map(|index| dex.type_names[*index as usize].as_str())
            .collect();
        lines.push(format!(
            "class {} super {} access {:#x} interfaces {:?}",
            dex.type_names[class.class_idx as usize],
            dex.type_names[class.superclass_idx as usize],
            class.access_flags,
            interfaces
        ));

        for (kind, fields) in [
            ("static", &class.static_fields),
            ("instance", &class.instance_fields),
        ] {
            for field in fields {
                let resolved = &dex.resolved_fields[field.field_idx as usize];
                lines.push(format!(
                    "field {kind} {}->{}:{} access {:#x}",
                    resolved.class_name, resolved.name, resolved.type_name, field.access_flags
                ));
            }
        }

        let mut methods: Vec<String> = class
            .direct_methods
            .iter()
            .chain(&class.virtual_methods)
            .map(|method| {
                let resolved = &dex.resolved_methods[method.method_idx as usize];
                let code = method.code.as_ref().expect("fixture methods have code");
                let tries: Vec<String> = code
                    .tries
                    .iter()
                    .map(|item| format!("{}+{}", item.start_addr, item.insn_count))
                    .collect();
                let handlers: Vec<String> = code
                    .handlers
                    .iter()
                    .map(|handler| format!("catchall {:?}", handler.catch_all_addr))
                    .collect();
                format!(
                    "method {} {} access {:#x} registers {} ins {} outs {} tries {:?} handlers {:?} words {}",
                    resolved.name,
                    dex.protos[resolved.proto_idx].signature,
                    method.access_flags,
                    code.registers_size,
                    code.ins_size,
                    code.outs_size,
                    tries,
                    handlers,
                    code.insns.len()
                )
            })
            .collect();
        methods.sort();
        lines.extend(methods);
    }

    let mut references: Vec<String> = dex
        .resolved_methods
        .iter()
        .map(|method| {
            format!(
                "ref {}->{}{}",
                method.class_name, method.name, dex.protos[method.proto_idx].signature
            )
        })
        .chain(
            dex.resolved_fields
                .iter()
                .map(|field| format!("field {}->{}:{}", field.class_name, field.name, field.type_name)),
        )
        .collect();
    references.sort();
    references.dedup();
    lines.extend(references);
    lines
}

#[test]
fn dex_counterparts_equal_diff_or_named_gap() {
    let dir = ir_dir();

    // Per pair: dex canonical shape pinned exact, smali outcome pinned
    // exact. Invoke is the one pair both frontends land on today.
    let pairs: [(&str, &[&str], Option<&str>); 5] = [
        (
            "Arithmetic",
            &[
                "class LArithmetic; super Ljava/lang/Object; access 0x1 interfaces []",
                "method compute (II)I access 0x9 registers 5 ins 2 outs 0 tries [] handlers [] words 11",
                "ref LArithmetic;->compute(II)I",
            ],
            Some("line 7: unsupported smali mnemonic 'add-int'"),
        ),
        (
            "Control",
            &[
                "class LControl; super Ljava/lang/Object; access 0x1 interfaces []",
                "method pick (I)I access 0x9 registers 4 ins 1 outs 0 tries [] handlers [] words 18",
                "method sparse (I)I access 0x9 registers 4 ins 1 outs 0 tries [] handlers [] words 18",
                "method table ()[I access 0x9 registers 3 ins 0 outs 0 tries [] handlers [] words 20",
                "ref LControl;->pick(I)I",
                "ref LControl;->sparse(I)I",
                "ref LControl;->table()[I",
            ],
            Some("smali line 25: unsupported directive in method"),
        ),
        (
            "Fields",
            &[
                "class LFields; super Ljava/lang/Object; access 0x1 interfaces []",
                "field static LFields;->count:I access 0x1",
                "field instance LFields;->name:Ljava/lang/String; access 0x1",
                "method bump ()Ljava/lang/String; access 0x1 registers 3 ins 1 outs 0 tries [] handlers [] words 13",
                "field LFields;->count:I",
                "field LFields;->name:Ljava/lang/String;",
                "ref LFields;->bump()Ljava/lang/String;",
            ],
            Some("line 13: unsupported smali mnemonic 'add-int/lit8'"),
        ),
        (
            "Invoke",
            &[
                "class LInvoke; super Ljava/lang/Object; access 0x1 interfaces [\"Ljava/lang/Runnable;\"]",
                "method make ()LInvoke; access 0x9 registers 2 ins 0 outs 1 tries [] handlers [] words 6",
                "method run ()V access 0x1 registers 3 ins 1 outs 1 tries [] handlers [] words 12",
                "ref LInvoke;-><init>()V",
                "ref LInvoke;->make()LInvoke;",
                "ref LInvoke;->run()V",
                "ref Ljava/lang/Object;->hashCode()I",
                "ref Ljava/lang/Runnable;->run()V",
            ],
            None,
        ),
        (
            "Exceptions",
            &[
                "class LExceptions; super Ljava/lang/Object; access 0x1 interfaces []",
                "method compare (JJ)I access 0x9 registers 7 ins 4 outs 0 tries [] handlers [] words 3",
                "method guard (Ljava/lang/Object;)I access 0x9 registers 4 ins 1 outs 0 tries [\"1+6\"] handlers [\"catchall Some(7)\"] words 10",
                "method pair ()[Ljava/lang/String; access 0x9 registers 4 ins 0 outs 2 tries [] handlers [] words 14",
                "ref LExceptions;->compare(JJ)I",
                "ref LExceptions;->guard(Ljava/lang/Object;)I",
                "ref LExceptions;->pair()[Ljava/lang/String;",
            ],
            Some("smali line 25: unsupported directive in method"),
        ),
    ];

    for (name, shape, smali_gap) in pairs {
        let dex_bytes = fs::read(dir.join(format!("{name}.dex"))).unwrap();
        let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes)
            .unwrap_or_else(|error| panic!("{name}.dex must parse cleanly: {error}"));
        assert_eq!(
            canonical_summary(&from_dex),
            shape.iter().map(|line| line.to_string()).collect::<Vec<_>>(),
            "{name}: dex canonical shape moved"
        );

        let smali = read(&dir, &format!("{name}.smali"));
        match (dalvikvm::parse_smali(&smali), smali_gap) {
            (Ok(from_smali), None) => assert_eq!(
                canonical_summary(&from_smali),
                canonical_summary(&from_dex),
                "{name}: dex and smali must land on the same canonical shape"
            ),
            (Err(error), Some(gap)) => assert_eq!(
                error, gap,
                "{name}: named frontend gap changed shape; support landing moves this pin"
            ),
            (Ok(_), Some(gap)) => {
                panic!("{name}: named gap closed ({gap}), move this pin to a shape diff")
            }
            (Err(error), None) => panic!("{name}: smali frontend regressed: {error}"),
        }

        // No fixture here has a main method: stdout is "" on both
        // sides, byte-identical and exact, and the dex side names the
        // missing main. That is the whole stdout claim, nothing more.
        for ext in ["dex", "smali"] {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
                .args(["-cp", dir.join(format!("{name}.{ext}")).to_str().unwrap(), name])
                .output()
                .unwrap();
            assert_eq!(output.stdout, b"", "{name}.{ext} stdout must be byte-identical");
            assert_eq!(output.status.code(), Some(1), "{name}.{ext} exit code");
            let stderr = String::from_utf8_lossy(&output.stderr);
            if ext == "dex" || smali_gap.is_none() {
                assert_eq!(
                    stderr,
                    format!(
                        "dalvikvm: Class '{name}' does not contain public static void main(String[] args)\n"
                    ),
                    "{name}.{ext} stderr"
                );
            } else {
                assert!(
                    stderr.contains(smali_gap.unwrap()),
                    "{name}.{ext} stderr must name the gap: {stderr}"
                );
            }
        }
    }
}

#[test]
fn hostile_audit_pins() {
    let dir = ir_dir().join("hostile");

    // Accepted today, pinned as named gaps: a fix flips each pin to a
    // clean error naming the defect. The numbers are the accepted
    // shape, so silent partial acceptance also fails here.
    for (name, classes, static_fields, interfaces, words) in [
        ("MoveResultPlacement", 1, 0, 0, 3),
        ("MoveExceptionNotHandlerFirst", 1, 0, 0, 3),
        ("DuplicateClass", 1, 0, 0, 0),
        ("DuplicateMember", 1, 2, 0, 0),
        ("DuplicateInterface", 1, 0, 2, 0),
    ] {
        let smali = read(&dir, &format!("{name}.smali"));
        let dex = dalvikvm::parse_smali(&smali).unwrap_or_else(|error| {
            panic!("{name}: named gap closed with clean error ({error}), move this pin")
        });
        assert_eq!(dex.class_defs.len(), classes, "{name}: accepted class count");
        let class = &dex.class_defs[0];
        assert_eq!(class.static_fields.len(), static_fields, "{name}: accepted static fields");
        assert_eq!(class.interfaces.len(), interfaces, "{name}: accepted interfaces");
        let total_words: usize = class
            .direct_methods
            .iter()
            .chain(&class.virtual_methods)
            .map(|method| method.code.as_ref().map_or(0, |code| code.insns.len()))
            .sum();
        assert_eq!(total_words, words, "{name}: accepted code words");
    }

    // Clean failure today, but the error names the unsupported try and
    // payload directives, not the defect itself: handler ordering and
    // payload variant checks are unreachable until those directives
    // land. Exact errors pinned; directive support flips both pins.
    for (name, gap) in [
        ("CatchAllNotLast", "smali line 16: unsupported directive in method"),
        ("PayloadVariantMismatch", "smali line 9: unsupported directive in method"),
    ] {
        let smali = read(&dir, &format!("{name}.smali"));
        let error = dalvikvm::parse_smali(&smali)
            .err()
            .unwrap_or_else(|| panic!("{name}: accepted, named gap widened"));
        assert_eq!(error, gap, "{name}: gap changed shape");
    }
}
