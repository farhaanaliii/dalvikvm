//! Smali frontend and canonical IR hostile fuzz seam: mutated,
//! truncated, and token-hostile smali goes through the public
//! frontend and must return a named error or a valid program,
//! never panic. Deterministic: fixed PRNG seed, sorted fixture
//! corpus, no network, no new dependencies. Mutated code is never
//! executed; the differential half compares dex and smali
//! frontends landing on the same canonical IR shape, plus
//! generated arithmetic programs executed against values computed
//! here, so a silent wrong lowering fails by value, not by shape.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;

fn seed_corpus() -> Vec<(String, String)> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ir");
    let mut paths = Vec::new();
    for dir in [root.clone(), root.join("hostile"), root.join("corpus")] {
        for entry in std::fs::read_dir(&dir).expect("fixture dir") {
            let path = entry.expect("fixture entry").path();
            if path.extension().is_some_and(|ext| ext == "smali") {
                paths.push(path);
            }
        }
    }
    paths.sort();
    assert!(paths.len() >= 20, "expected the smali seed corpus, found {}", paths.len());
    paths
        .into_iter()
        .map(|path| {
            let name = path.file_name().expect("fixture name").to_string_lossy().into_owned();
            let text = std::fs::read_to_string(&path).expect("fixture text");
            (name, text)
        })
        .collect()
}

// One exercise: Ok must carry a program that validates and whose
// class count matches the runtime tables; Err must name the
// defect, never an empty or whitespace-only string.
fn exercise(source: &str) -> Result<(), String> {
    let dex = dalvikvm::parse_smali(source)?;
    let program = dex.program().map_err(|err| format!("smali program cell: {err}"))?;
    program.validate().map_err(|err| format!("accepted smali does not validate: {err}"))?;
    if program.classes.len() != dex.class_defs.len() {
        return Err(format!(
            "class count drift: program {} tables {}",
            program.classes.len(),
            dex.class_defs.len()
        ));
    }
    Ok(())
}

fn run_case(case: &str, source: &str, panics: &mut Vec<String>, unnamed: &mut Vec<String>) -> bool {
    match catch_unwind(AssertUnwindSafe(|| exercise(source))) {
        Ok(Ok(())) => true,
        Ok(Err(err)) => {
            if err.trim().is_empty() {
                unnamed.push(case.to_string());
            }
            false
        }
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
fn hostile_seeds_fail_named() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ir/hostile");
    let mut names: Vec<_> = std::fs::read_dir(&root)
        .expect("hostile dir")
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| path.extension().is_some_and(|ext| ext == "smali"))
        .collect();
    names.sort();
    assert!(names.len() >= 16, "hostile corpus shrank: {}", names.len());
    for path in names {
        let source = std::fs::read_to_string(&path).expect("hostile text");
        let name = path.file_name().expect("name").to_string_lossy().into_owned();
        match catch_unwind(AssertUnwindSafe(|| dalvikvm::parse_smali(&source))) {
            Ok(Err(err)) => assert!(!err.trim().is_empty(), "{name}: error must name the defect"),
            Ok(Ok(_)) => panic!("{name}: hostile seed accepted"),
            Err(_) => panic!("{name}: hostile seed panicked"),
        }
    }
}

#[test]
fn truncations_never_panic() {
    let mut panics = Vec::new();
    let mut unnamed = Vec::new();
    for (name, seed) in seed_corpus() {
        let bytes = seed.as_bytes();
        // Every line boundary plus a stride through the body: a
        // truncation inside a token, string, or directive must
        // fail named, not slice mid-char or index past the end.
        let mut cuts: Vec<usize> = seed.match_indices('\n').map(|(at, _)| at).collect();
        cuts.extend((0..bytes.len()).step_by(7));
        cuts.push(bytes.len());
        for cut in cuts {
            if !seed.is_char_boundary(cut) {
                continue;
            }
            run_case(&format!("{name} truncated to {cut}"), &seed[..cut], &mut panics, &mut unnamed);
        }
    }
    assert!(panics.is_empty(), "panics on truncated smali: {panics:?}");
    assert!(unnamed.is_empty(), "unnamed errors on truncated smali: {unnamed:?}");
}

const HOSTILE_TOKENS: &[&str] = &[
    "v65535", "v65536", "v4294967295", "p65535", "0x7fffffffffffffff", "-0x8000000000000000",
    "0xfffffffffffffffff", "1e999", "NaN", "Infinity", ":missing", "L;", "L", "[[[[[[[[I",
    "()", "(V)V", "\"unterminated", "'\\q'", "\"\\u12\"", ".registers 65536", ".registers -1",
    ".locals 4294967295", "goto :missing", "const/4 v0, 0x8", "move-wide v65534, v65535",
    "\u{0}", "\u{10ffff}", "Ljava/lang/Object", "f(" , "->", "@", "{}", "{v0..v65535}",
    ".catch Ljava/lang/Throwable; {:try_start .. :try_end} :missing", ".array-data 0x7fffffff",
    ".packed-switch 0x7fffffff", "invoke-static/range {v0..v65535}, Lx;->y()V",
];

#[test]
fn hostile_token_injection_never_panics() {
    let mut panics = Vec::new();
    let mut unnamed = Vec::new();
    for (name, seed) in seed_corpus() {
        let lines: Vec<&str> = seed.lines().collect();
        for (index, token) in HOSTILE_TOKENS.iter().enumerate() {
            // Append, prepend, and splice into a rotating line: the
            // same token is a different defect in each position.
            run_case(&format!("{name} append {token:?}"), &format!("{seed}\n{token}\n"), &mut panics, &mut unnamed);
            run_case(&format!("{name} prepend {token:?}"), &format!("{token}\n{seed}"), &mut panics, &mut unnamed);
            if !lines.is_empty() {
                let at = index % lines.len();
                let mut spliced: Vec<String> = lines.iter().map(|line| line.to_string()).collect();
                spliced[at] = format!("{} {token}", spliced[at]);
                run_case(&format!("{name} splice {token:?} line {at}"), &spliced.join("\n"), &mut panics, &mut unnamed);
            }
        }
    }
    assert!(panics.is_empty(), "panics on hostile tokens: {panics:?}");
    assert!(unnamed.is_empty(), "unnamed errors on hostile tokens: {unnamed:?}");
}

#[test]
fn deterministic_mutations_never_panic() {
    let seeds = seed_corpus();
    let mut rng = XorShift64(0x9e37_79b9_7f4a_7c15);
    let mut panics = Vec::new();
    let mut unnamed = Vec::new();
    let mut accepted = 0usize;
    let mut rejected = 0usize;
    const GLYPHS: &[u8] = b"abcvplL0123456789x.;:{}(),->\"'\\#@ \n\t";
    for iteration in 0..6000 {
        let (name, seed) = &seeds[rng.below(seeds.len())];
        let mut bytes: Vec<u8> = seed.bytes().collect();
        let edits = 1 + rng.below(12);
        for _ in 0..edits {
            if bytes.is_empty() {
                break;
            }
            match rng.below(4) {
                0 => {
                    let at = rng.below(bytes.len());
                    bytes[at] = GLYPHS[rng.below(GLYPHS.len())];
                }
                1 => {
                    let at = rng.below(bytes.len());
                    bytes.remove(at);
                }
                2 => {
                    let at = rng.below(bytes.len() + 1);
                    bytes.insert(at, GLYPHS[rng.below(GLYPHS.len())]);
                }
                _ => {
                    // Duplicate a slice: repeated directives, labels,
                    // and methods are the amplification shape.
                    let at = rng.below(bytes.len());
                    let len = 1 + rng.below(64.min(bytes.len() - at));
                    let slice: Vec<u8> = bytes[at..at + len].to_vec();
                    let into = rng.below(bytes.len() + 1);
                    bytes.splice(into..into, slice);
                }
            }
        }
        // Mutations stay ASCII over ASCII seeds, so the source is
        // still text; lossy conversion would hide a lexer defect.
        let source = String::from_utf8(bytes).expect("ascii mutation stays text");
        if run_case(&format!("mutation {iteration} of {name}"), &source, &mut panics, &mut unnamed) {
            accepted += 1;
        } else {
            rejected += 1;
        }
    }
    assert!(panics.is_empty(), "panics on mutated smali: {panics:?}");
    assert!(unnamed.is_empty(), "unnamed errors on mutated smali: {unnamed:?}");
    assert!(accepted > 0, "seam never reached an accepted parse");
    assert!(rejected > 0, "seam never reached a rejected parse");
}

#[test]
fn amplification_shapes_fail_named_not_allocate() {
    // Tiny classes are the amplification shape: each materializes
    // far past its source bytes, so the charged budget, not the
    // allocator, stops them, by name.
    let mut source = String::new();
    for index in 0..100_000 {
        source.push_str(&format!(".class La{index};\n"));
    }
    let budget = dalvikvm::smali_amplification_budget(source.len() as u64);
    let mut charged = 0u64;
    match catch_unwind(AssertUnwindSafe(|| dalvikvm::parse_smali_charged(&source, &mut charged, budget))) {
        Ok(Err(err)) => assert!(err.contains("amplification budget"), "tiny classes: {err}"),
        Ok(Ok(_)) => panic!("tiny classes: amplification shape accepted"),
        Err(_) => panic!("tiny classes: amplification shape panicked"),
    }

    // Splitting classes across units cannot dodge the budget:
    // charges accumulate in the caller's counter.
    let mut charged = 0u64;
    let mut outcome = Ok(());
    for index in 0..16 {
        let unit = format!(".class Lb{index};\n.super Ljava/lang/Object;\n");
        match dalvikvm::parse_smali_charged(&unit, &mut charged, 4096) {
            Ok(_) => {}
            Err(err) => {
                outcome = Err(err);
                break;
            }
        }
    }
    let err = outcome.expect_err("split classes must hit the shared budget");
    assert!(err.contains("amplification budget"), "split classes: {err}");

    // Repeated methods fail by duplicate name; a deep array
    // descriptor fails named instead of recursing without bound.
    let method = ".method public static f()V\n    .registers 1\n    return-void\n.end method\n";
    for (name, source, needle) in [
        (
            "repeated method",
            format!(".class public LRepeat;\n.super Ljava/lang/Object;\n{}", method.repeat(4096)),
            "duplicate .method",
        ),
        (
            "deep array descriptor",
            format!(".class public LRepeat;\n.super Ljava/lang/Object;\n.field public static x:{}I\n", "[".repeat(4096)),
            "descriptor",
        ),
    ] {
        match catch_unwind(AssertUnwindSafe(|| dalvikvm::parse_smali(&source))) {
            Ok(Err(err)) => assert!(err.contains(needle), "{name}: {err}"),
            Ok(Ok(_)) => panic!("{name}: hostile shape accepted"),
            Err(_) => panic!("{name}: hostile shape panicked"),
        }
    }

    // Annotation nesting is recursive in parse, lower, validate,
    // and drop: past the dex frontend's depth bound it must fail
    // by name, not overflow the stack. Both nesting shapes, the
    // inline array and the multiline subannotation.
    for (name, source) in [
        (
            "deep annotation array",
            format!(
                ".class public LRepeat;\n.super Ljava/lang/Object;\n.annotation runtime LAnn;\n    value = {}0x1{}\n.end annotation\n",
                "{".repeat(100_000),
                "}".repeat(100_000)
            ),
        ),
        (
            "deep subannotation",
            format!(
                ".class public LRepeat;\n.super Ljava/lang/Object;\n.annotation runtime LAnn;\n{}    value = 0x1\n{}\n.end annotation\n",
                "    value = .subannotation LAnn;\n".repeat(100_000),
                "    .end subannotation\n".repeat(100_000)
            ),
        ),
    ] {
        match catch_unwind(AssertUnwindSafe(|| dalvikvm::parse_smali(&source))) {
            Ok(Err(err)) => assert!(err.contains("annotation nesting exceeds depth"), "{name}: {err}"),
            Ok(Ok(_)) => panic!("{name}: hostile nesting accepted"),
            Err(_) => panic!("{name}: hostile nesting panicked"),
        }
    }
    // Ordinary nesting well under the bound still parses.
    let source = format!(
        ".class public LRepeat;\n.super Ljava/lang/Object;\n.annotation runtime LAnn;\n    value = {}0x1{}\n.end annotation\n",
        "{".repeat(32),
        "}".repeat(32)
    );
    dalvikvm::parse_smali(&source).expect("32-deep annotation array parses");

    // Instructions are bounded by their own source bytes, so a
    // long method is accepted whole: exact count, no silent
    // truncation at a round number.
    let source = format!(
        ".class public LRepeat;\n.super Ljava/lang/Object;\n.method public static f()V\n    .registers 1\n{}    return-void\n.end method\n",
        "    const/4 v0, 0x1\n".repeat(65536)
    );
    let dex = dalvikvm::parse_smali(&source).expect("long method parses");
    let program = dex.program().expect("long method program");
    let count = program.classes[0].direct_methods[0].code.as_ref().expect("code").insns.len();
    assert_eq!(count, 65537, "long method insns must not truncate");
}

// Canonical IR shape one frontend landed on: class, member, and
// per-method op sequence, resolved through the program tables so
// interned ids never leak into the comparison.
fn ir_shape(program: &dalvikvm::ir::Program) -> Vec<String> {
    let text = |id: dalvikvm::ir::StringId| program.strings[id.index()].to_string();
    let ty = |id: dalvikvm::ir::TypeId| text(program.types[id.index()]);
    let mut lines = Vec::new();
    for class in &program.classes {
        lines.push(format!("class {} super {:?}", ty(class.ty), class.superclass.map(ty)));
        for field in class.static_fields.iter().chain(&class.instance_fields) {
            let resolved = &program.fields[field.reference.index()];
            lines.push(format!("field {}->{}:{}", ty(resolved.class), text(resolved.name), ty(resolved.ty)));
        }
        let mut methods: Vec<String> = class
            .direct_methods
            .iter()
            .chain(&class.virtual_methods)
            .map(|method| {
                let resolved = &program.methods[method.reference.index()];
                let proto = &program.protos[resolved.proto.index()];
                let ops: Vec<String> = method
                    .code
                    .as_ref()
                    .map(|code| code.insns.iter().map(|insn| format!("{:?}", insn.op)).collect())
                    .unwrap_or_default();
                let params: Vec<String> = proto.parameters.iter().map(|param| ty(*param)).collect();
                format!(
                    "method {}->{}({}){} ops {:?}",
                    ty(resolved.class),
                    text(resolved.name),
                    params.join(","),
                    ty(proto.return_type),
                    ops
                )
            })
            .collect();
        methods.sort();
        lines.extend(methods);
    }
    lines.sort();
    lines
}

#[test]
fn dex_smali_ir_differential_pairs() {
    // Paired fixtures: dex frontend and smali frontend must land
    // on the same canonical shape. Hello and Exceptions dex are
    // hand-made with named emit gaps pinned in ir_fixtures, so
    // they stay out of the equal-shape claim, stated plainly.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ir");
    for stem in ["Arithmetic", "Control", "Fields", "Invoke"] {
        let dex_bytes = std::fs::read(root.join(format!("{stem}.dex"))).expect("dex fixture");
        let from_dex = dalvikvm::dex::DexFile::parse(&dex_bytes).expect("dex parses");
        let dex_program = dalvikvm::ir::dex::emit(&from_dex).expect("dex emits IR");
        let source = std::fs::read_to_string(root.join(format!("{stem}.smali"))).expect("smali fixture");
        let from_smali = dalvikvm::parse_smali(&source).expect("smali parses");
        let smali_program = from_smali.program().expect("smali program");
        assert_eq!(
            ir_shape(&dex_program),
            ir_shape(smali_program),
            "{stem}: dex and smali frontends diverged in canonical IR"
        );
    }
}

#[test]
fn generated_arithmetic_differential() {
    // Generated programs, executed: each prints one value the
    // test computes independently with wrapping i32 arithmetic,
    // the Dalvik int contract. A lowering that swaps operands,
    // drops a sign, or misroutes a branch fails by value.
    let mut rng = XorShift64(0x2545_f491_4f6c_dd1d);
    let temp = std::env::temp_dir().join(format!("dalvikvm-smali-fuzz-{}", std::process::id()));
    std::fs::create_dir_all(&temp).expect("temp dir");
    for case in 0..48 {
        let a = rng.next() as i32;
        let b = (rng.next() as i32) | 1;
        let (mnemonic, expected) = match case % 6 {
            0 => ("add-int", a.wrapping_add(b)),
            1 => ("sub-int", a.wrapping_sub(b)),
            2 => ("mul-int", a.wrapping_mul(b)),
            3 => ("and-int", a & b),
            4 => ("xor-int", a ^ b),
            _ => ("shl-int", a.wrapping_shl((b & 31) as u32)),
        };
        let shift = if mnemonic == "shl-int" { b & 31 } else { b };
        let source = format!(
            ".class public LGen;\n.super Ljava/lang/Object;\n\n.method public static main([Ljava/lang/String;)V\n    .registers 4\n    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;\n    const v1, {a}\n    const v2, {shift}\n    {mnemonic} v1, v1, v2\n    invoke-virtual {{v0, v1}}, Ljava/io/PrintStream;->println(I)V\n    return-void\n.end method\n"
        );
        let path = temp.join("Gen.smali");
        std::fs::write(&path, &source).expect("generated smali");
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_dalvikvm"))
            .args(["-cp", path.to_str().expect("temp path"), "Gen"])
            .output()
            .expect("run generated");
        assert!(output.status.success(), "case {case} {mnemonic}: {}", String::from_utf8_lossy(&output.stderr));
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            format!("{expected}\n"),
            "case {case} {mnemonic} a={a} b={b}"
        );
    }
    std::fs::remove_dir_all(&temp).ok();
}
