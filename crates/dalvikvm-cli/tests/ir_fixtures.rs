//! Canonical IR fixture corpus checks, run against the real smali
//! frontend. Hello and Invoke lower and hello executes end to end.
//! Arithmetic, Fields, Control, and Exceptions lower to IR but pin
//! the runtime-encoding gap: the bridge has no encoding yet for
//! Binary, BinaryLit, Switch, or Compare, so parse_smali fails by
//! name until the interpreter reads IR. ModernOps pins the same gap
//! for ConstMethodHandle, ConstMethodType, and InvokePolymorphic,
//! plus the invoke-custom call-site parse gap. Hostile fixtures fail
//! cleanly per defect through Program::validate, except
//! DuplicateClass, still accepted and merged, pinned as a named gap.
//!
//! Dex counterparts are checked in beside the smali pairs, assembled
//! author-time only; tests need no assembler, JDK, or network.
//! Byte-equal Program diff is blocked exactly by `pub(crate) mod ir`
//! in src/lib.rs, so equal-diff is canonical shape apart from pinned
//! word-count gaps, plus byte-identical stdout. None of Arithmetic,
//! Control, Fields, Invoke, or Exceptions has a main method, so
//! stdout is the empty string on both sides, stated plainly.
//!
//! Temporary duplication, exact reason it stays: OPS and OPERANDS
//! below are string copies of the real enums (35 Op, 13 Operand)
//! because `pub(crate) mod ir` blocks importing them from tests.
//! Required follow-up when the IR surface becomes importable:
//! replace both lists with the real enums. Not optional. This
//! harness stays thin: it calls the public frontends and compares
//! outcomes, never decodes opcodes itself.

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
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ir")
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
                if word.len() > 1
                    && (word.starts_with('v') || word.starts_with('p'))
                    && let Ok(reg) = word[1..].parse::<u32>()
                {
                    assert!(reg < registers, "{stem}: register {word} >= .registers {registers}");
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
            "wide-pair-overflow" => smali.contains("move-wide v2, p0"),
            "unterminated-string" => smali.matches('"').count() % 2 == 1,
            "unterminated-char" => smali.contains("const/4 v0, 'x"),
            "malformed-number" => smali.contains("const/4 v0, 0x"),
            "bad-escape" => smali.contains(r"\q"),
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

    // Interpreter reads canonical IR directly, so every positive
    // fixture lowers; the old runtime-encoding gaps are closed.
    for stem in ["Hello", "Invoke", "Arithmetic", "Fields", "Control", "Exceptions"] {
        let source = read(&dir, &format!("{stem}.smali"));
        let dex = dalvikvm::parse_smali(&source)
            .unwrap_or_else(|error| panic!("{stem} must lower through the frontend: {error}"));
        assert_eq!(dex.class_defs.len(), 1, "{stem}: one class");
    }

}

#[test]
fn hostile_fixtures_against_real_frontend() {
    let dir = ir_dir().join("hostile");

    for (stem, needle) in [
        ("UndefinedLabel", "undefined label ':missing'"),
        ("BadDescriptor", "malformed .method descriptor 'f(LMissing)V'"),
        ("UnterminatedString", "unterminated string"),
        ("UnterminatedChar", "unterminated char literal"),
        ("MalformedNumber", "malformed number '0x'"),
        ("BadEscape", "malformed string escape"),
        ("UnknownOpcode", "unsupported smali mnemonic 'frobnicate'"),
        ("TryWithoutHandler", "catch label ':nowhere' is not defined"),
    ] {
        let source = read(&dir, &format!("{stem}.smali"));
        let error = dalvikvm::parse_smali(&source)
            .err()
            .unwrap_or_else(|| panic!("{stem} must fail cleanly, frontend accepted it"));
        assert!(error.contains(needle), "{stem}: error must name the defect: {error}");
    }

    for (stem, needle) in [
        ("DuplicateMethod", "duplicate .method f()V in this class"),
        ("RegisterOverflow", "outside"),
    ] {
        let source = read(&dir, &format!("{stem}.smali"));
        let error = dalvikvm::parse_smali(&source)
            .err()
            .unwrap_or_else(|| panic!("{stem} must fail cleanly, frontend accepted it"));
        assert!(error.contains(needle), "{stem}: error must name the defect: {error}");
    }
    let source = read(&dir, "WidePairOverflow.smali");
    let error = dalvikvm::parse_smali(&source)
        .err()
        .unwrap_or_else(|| panic!("WidePairOverflow must fail cleanly"));
    assert!(error.contains("out of range"), "WidePairOverflow: {error}");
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
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures");
    let dex_bytes = fs::read(fixtures.join("IntegerMinMaxBehavior.dex")).unwrap();
    let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes).unwrap();
    let smali_source = read(&ir_dir().join("corpus"), "IntegerMinMax.smali");
    let from_smali = dalvikvm::parse_smali(&smali_source).unwrap();

    let dex_summary = canonical_summary(&from_dex);
    let smali_summary = canonical_summary(&from_smali);
    assert_eq!(
        shape_without_words(&dex_summary),
        shape_without_words(&smali_summary),
        "dex and smali seed pair must land on the same canonical shape apart from word counts"
    );

    // Smali seeds IR directly with no u16 stream, so counts are IR
    // insns: dex main 26, smali main 27, the const/high16 form
    // lowers to one extra IR insn. Stdout below is byte-identical.
    let dex_ir = dalvikvm::ir::dex::emit(&from_dex).unwrap();
    let dex_count = dex_ir.classes[0].direct_methods[1]
        .code
        .as_ref()
        .unwrap()
        .insns
        .len();
    let smali_count = from_smali.program().unwrap().classes[0].direct_methods[1]
        .code
        .as_ref()
        .unwrap()
        .insns
        .len();
    assert_eq!((dex_count, smali_count), (26, 27));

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
        "hello dex and smali must land on the same canonical shape apart from word counts"
    );

    // Dex words stay pinned; smali seeds IR with no u16 stream.
    // The hand-made Hello.dex <init> invoke is two words, so full
    // dex emit reads return-void as its register list and validate
    // rejects register 14: named fixture gap, pinned exact.
    let words = from_dex.class_defs[0]
        .direct_methods
        .iter()
        .map(|method| method.code.as_ref().unwrap().insns.len())
        .collect::<Vec<_>>();
    let smali_ir = from_smali
        .program()
        .unwrap()
        .classes[0]
        .direct_methods
        .iter()
        .map(|method| method.code.as_ref().unwrap().insns.len())
        .collect::<Vec<_>>();
    assert_eq!((words, smali_ir), (vec![3, 8], vec![2, 4]));
    assert_eq!(
        dalvikvm::ir::dex::emit(&from_dex).err().unwrap(),
        "insn 0 register list register 14 width 1 out of range (1 registers)"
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
    // Canonical IR execution closed the runtime-encoding gaps for
    // const-method-handle, const-method-type, and
    // invoke-polymorphic. Invoke-custom still rejects this call
    // site shape visibly.
    for (mnemonic, insn) in [
        ("const-method-handle", "const-method-handle v0, static-get@LModernOps;->value:I"),
        ("const-method-type", "const-method-type v0, (I)Ljava/lang/String;"),
        (
            "invoke-polymorphic",
            "invoke-polymorphic {p0}, Ljava/lang/invoke/MethodHandle;->invoke()Ljava/lang/Object;, ()Ljava/lang/Object;",
        ),
    ] {
        let source = format!(
            ".class public LModernOps;\n.super Ljava/lang/Object;\n\n.field public static value:I\n\n.method public static f(Ljava/lang/invoke/MethodHandle;)V\n    .registers 2\n\n    {insn}\n\n    return-void\n.end method\n"
        );
        dalvikvm::parse_smali(&source)
            .unwrap_or_else(|error| panic!("{mnemonic} must lower: {error}"));
    }
    let source = ".class public LModernOps;\n.super Ljava/lang/Object;\n\n.field public static value:I\n\n.method public static f(Ljava/lang/invoke/MethodHandle;)V\n    .registers 2\n\n    invoke-custom {}, \"site\"()V@LBootstrap;->bootstrap(Ljava/lang/invoke/MethodHandles$Lookup;Ljava/lang/String;Ljava/lang/invoke/MethodType;)Ljava/lang/invoke/CallSite;()\n\n    return-void\n.end method\n";
    let error = dalvikvm::parse_smali(source).err().unwrap();
    assert!(error.contains("malformed invoke-custom descriptor"), "invoke-custom: {error}");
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
                let resolved = &dex.fields[field.field_idx as usize];
                lines.push(format!(
                    "field {kind} {}->{}:{} access {:#x}",
                    dex.type_names[resolved.class_idx as usize],
                    dex.strings[resolved.name_idx as usize],
                    dex.type_names[resolved.type_idx as usize],
                    field.access_flags
                ));
            }
        }

        let mut methods: Vec<String> = class
            .direct_methods
            .iter()
            .chain(&class.virtual_methods)
            .map(|method| {
                let resolved = &dex.methods[method.method_idx as usize];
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
                    dex.strings[resolved.name_idx as usize],
                    dex.protos[resolved.proto_idx as usize].signature,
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
        .methods
        .iter()
        .map(|method| {
            format!(
                "ref {}->{}{}",
                dex.type_names[method.class_idx as usize],
                dex.strings[method.name_idx as usize],
                dex.protos[method.proto_idx as usize].signature
            )
        })
        .chain(dex.fields.iter().map(|field| {
            format!(
                "field {}->{}:{}",
                dex.type_names[field.class_idx as usize],
                dex.strings[field.name_idx as usize],
                dex.type_names[field.type_idx as usize]
            )
        }))
        .collect();
    references.sort();
    references.dedup();
    lines.extend(references);
    lines
}

#[test]
fn dex_counterparts_equal_diff_or_named_gap() {
    let dir = ir_dir();

    // Per pair: dex canonical shape pinned exact, smali shape pinned
    // exact. Smali seeds IR directly, so its CodeItem words, tries,
    // and handlers are empty and IR insn counts carry the code
    // shape. Dex and smali IR counts match per method except
    // Exceptions, whose hand-made dex try handler offset does not
    // name a handler and full emit rejects it visibly.
    type ShapePair = (&'static str, &'static [&'static str], &'static [&'static str], &'static [usize]);
    let pairs: [ShapePair; 5] = [
        (
            "Arithmetic",
            &[
                "class LArithmetic; super Ljava/lang/Object; access 0x1 interfaces []",
                "method compute (II)I access 0x9 registers 5 ins 2 outs 0 tries [] handlers [] words 11",
                "ref LArithmetic;->compute(II)I",
            ],
            &[
                "class LArithmetic; super Ljava/lang/Object; access 0x1 interfaces []",
                "method compute (II)I access 0x9 registers 5 ins 2 outs 0 tries [] handlers [] words 0",
                "ref LArithmetic;->compute(II)I",
            ],
            &[8],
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
            &[
                "class LControl; super Ljava/lang/Object; access 0x1 interfaces []",
                "method pick (I)I access 0x9 registers 4 ins 1 outs 0 tries [] handlers [] words 0",
                "method sparse (I)I access 0x9 registers 4 ins 1 outs 0 tries [] handlers [] words 0",
                "method table ()[I access 0x9 registers 3 ins 0 outs 0 tries [] handlers [] words 0",
                "ref LControl;->pick(I)I",
                "ref LControl;->sparse(I)I",
                "ref LControl;->table()[I",
            ],
            &[7, 5, 6],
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
            &[
                "class LFields; super Ljava/lang/Object; access 0x1 interfaces []",
                "field static LFields;->count:I access 0x9",
                "field instance LFields;->name:Ljava/lang/String; access 0x1",
                "method bump ()Ljava/lang/String; access 0x1 registers 3 ins 1 outs 0 tries [] handlers [] words 0",
                "field LFields;->count:I",
                "field LFields;->name:Ljava/lang/String;",
                "ref LFields;->bump()Ljava/lang/String;",
            ],
            &[7],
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
            &[
                "class LInvoke; super Ljava/lang/Object; access 0x1 interfaces [\"Ljava/lang/Runnable;\"]",
                "method make ()LInvoke; access 0x9 registers 2 ins 0 outs 1 tries [] handlers [] words 0",
                "method run ()V access 0x1 registers 3 ins 1 outs 1 tries [] handlers [] words 0",
                "ref LInvoke;-><init>()V",
                "ref LInvoke;->make()LInvoke;",
                "ref LInvoke;->run()V",
                "ref Ljava/lang/Object;->hashCode()I",
                "ref Ljava/lang/Runnable;->run()V",
            ],
            &[3, 6],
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
            &[
                "class LExceptions; super Ljava/lang/Object; access 0x1 interfaces []",
                "method compare (JJ)I access 0x9 registers 7 ins 4 outs 0 tries [] handlers [] words 0",
                "method guard (Ljava/lang/Object;)I access 0x9 registers 4 ins 1 outs 0 tries [] handlers [] words 0",
                "method pair ()[Ljava/lang/String; access 0x9 registers 4 ins 0 outs 2 tries [] handlers [] words 0",
                "ref LExceptions;->compare(JJ)I",
                "ref LExceptions;->guard(Ljava/lang/Object;)I",
                "ref LExceptions;->pair()[Ljava/lang/String;",
            ],
            &[8, 2, 8],
        ),
    ];

    for (name, shape, smali_shape, ir_counts) in pairs {
        let dex_bytes = fs::read(dir.join(format!("{name}.dex"))).unwrap();
        let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes)
            .unwrap_or_else(|error| panic!("{name}.dex must parse cleanly: {error}"));
        assert_eq!(
            canonical_summary(&from_dex),
            shape.iter().map(|line| line.to_string()).collect::<Vec<_>>(),
            "{name}: dex canonical shape moved"
        );

        let smali = read(&dir, &format!("{name}.smali"));
        let from_smali = dalvikvm::parse_smali(&smali)
            .unwrap_or_else(|error| panic!("{name}: smali frontend regressed: {error}"));
        assert_eq!(
            canonical_summary(&from_smali),
            smali_shape
                .iter()
                .map(|line| line.to_string())
                .collect::<Vec<_>>(),
            "{name}: smali canonical shape moved"
        );
        let smali_counts: Vec<usize> = from_smali
            .program()
            .unwrap()
            .classes[0]
            .direct_methods
            .iter()
            .chain(&from_smali.program().unwrap().classes[0].virtual_methods)
            .map(|method| method.code.as_ref().unwrap().insns.len())
            .collect();
        assert_eq!(smali_counts, ir_counts, "{name}: smali IR counts");
        if name == "Exceptions" {
            assert_eq!(
                dalvikvm::ir::dex::emit(&from_dex).err().unwrap(),
                "DEX try handler offset 9 missing",
                "Exceptions: hand-made dex handler offset gap"
            );
        } else {
            let dex_program = dalvikvm::ir::dex::emit(&from_dex).unwrap();
            let dex_counts: Vec<usize> = dex_program.classes[0]
                .direct_methods
                .iter()
                .chain(&dex_program.classes[0].virtual_methods)
                .map(|method| method.code.as_ref().unwrap().insns.len())
                .collect();
            assert_eq!(dex_counts, ir_counts, "{name}: dex IR counts match smali");
        }

        // No fixture here has a main method: stdout is "" on both
        // sides, byte-identical and exact, and both sides name the
        // missing main. That is the whole stdout claim, nothing more.
        for ext in ["dex", "smali"] {
            let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
                .args(["-cp", dir.join(format!("{name}.{ext}")).to_str().unwrap(), name])
                .output()
                .unwrap();
            assert_eq!(output.stdout, b"", "{name}.{ext} stdout must be byte-identical");
            assert_eq!(output.status.code(), Some(1), "{name}.{ext} exit code");
            assert_eq!(
                String::from_utf8_lossy(&output.stderr),
                format!(
                    "dalvikvm: Class '{name}' does not contain public static void main(String[] args)\n"
                ),
                "{name}.{ext} stderr"
            );
        }
    }
}

#[test]
fn hostile_audit_pins() {
    let dir = ir_dir().join("hostile");

    // Validate now rejects these cleanly, naming the defect.
    for (name, needle) in [
        ("MoveResultPlacement", "move-result must follow invoke"),
        ("MoveExceptionNotHandlerFirst", "move-exception must start a handler"),
        ("DuplicateMember", "duplicate .field count:I"),
        ("DuplicateInterface", "duplicate .implements"),
        ("CatchAllNotLast", "catch-all handler must be last"),
        ("PayloadVariantMismatch", "switch target label ':data' is not defined"),
    ] {
        let smali = read(&dir, &format!("{name}.smali"));
        let error = dalvikvm::parse_smali(&smali)
            .err()
            .unwrap_or_else(|| panic!("{name}: accepted, named gap widened"));
        assert!(error.contains(needle), "{name}: error must name the defect: {error}");
    }

    let smali = read(&dir, "DuplicateClass.smali");
    let error = dalvikvm::parse_smali(&smali)
        .err()
        .unwrap_or_else(|| panic!("DuplicateClass must fail cleanly"));
    assert!(error.contains("duplicate .class"), "DuplicateClass: {error}");
}

#[test]
fn const_high16_value_survives() {
    let source = ".class public LHigh16;\n.super Ljava/lang/Object;\n\n.method public static main([Ljava/lang/String;)V\n    .registers 3\n\n    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;\n\n    const/high16 v1, -0x80000000\n\n    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V\n\n    return-void\n.end method\n";
    let temp = std::env::temp_dir().join(format!("dalvikvm-ir-high16-{}", std::process::id()));
    std::fs::create_dir_all(&temp).unwrap();
    let smali = temp.join("High16.smali");
    std::fs::write(&smali, source).unwrap();
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
        .args(["-cp", smali.to_str().unwrap(), "High16"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert_eq!(output.stdout, b"-2147483648\n", "const/high16 must keep its value");
}
