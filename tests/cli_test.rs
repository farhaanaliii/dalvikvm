use std::process::{Command, Output};

fn run(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dalvikvm")).args(args).output().expect("run dalvikvm")
}

fn stdout(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn stderr(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

#[test]
fn cli_help_version_and_errors() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    let help = stdout(&help);

    assert!(help.contains("--profile"));
    assert!(help.contains("print rich version info"));
    assert!(!help.contains("--about"));
    assert!(help.contains("--report-unimplemented"));
    assert!(help.contains("Accepted and ignored"));
    assert!(!help.contains("unique to ART"));

    for flag in ["-version", "--version", "-showversion"] {
        let out = run(&[flag]);
        assert!(out.status.success(), "{}", flag);
        let text = stdout(&out);

        assert!(text.contains(&format!("dalvikvm {}", env!("CARGO_PKG_VERSION"))), "{}", text);
        assert!(text.contains(&format!("Target: {}", env!("DALVIKVM_TARGET"))), "{}", text);
        assert!(!text.contains("unknown version"), "{}", text);
        assert!(!text.contains("Target: unknown"), "{}", text);

        let built = text.lines().find(|line| line.starts_with("Built: ")).expect("built line");
        assert!(built.contains(", rustc "), "{}", built);
        assert!(built.ends_with(env!("DALVIKVM_PROFILE_NAME")), "{}", built);

        assert!(text.contains(&format!("Author: {}", env!("CARGO_PKG_AUTHORS"))));
        assert!(text.contains(&format!("License: {}", env!("CARGO_PKG_LICENSE"))));
        assert!(text.contains(env!("CARGO_PKG_REPOSITORY")));
        assert!(!text.contains("ART version"));
    }

    let about = run(&["--about"]);
    assert!(!about.status.success());
    assert!(stderr(&about).contains("Unknown argument: --about"));

    let no_args = run(&[]);
    assert!(!no_args.status.success());
    assert!(stderr(&no_args).contains("Class name required"));

    let unknown = run(&["-Xbogus"]);
    assert!(!unknown.status.success());
    assert!(stderr(&unknown).contains("Unknown argument: -Xbogus"));

    let missing_cp = run(&["-cp"]);
    assert!(!missing_cp.status.success());
    assert!(stderr(&missing_cp).contains("-cp must be followed by an additional argument"));

    let bad_heap = run(&["-Xmxbogus", "com.example.Main"]);
    assert!(!bad_heap.status.success());
    assert!(stderr(&bad_heap).contains("not a valid memory value"));

    let bad_verbose = run(&["-verbose:bogus", "com.example.Main"]);
    assert!(!bad_verbose.status.success());
    assert!(stderr(&bad_verbose).contains("Unknown -verbose option bogus"));

    let script_options = run(&["-Xusejit:false", "-Xnoimage-dex2oat", "-Xcompiler:/bin/dex2oat", "--profile", "--report-unimplemented"]);
    assert!(!script_options.status.success());
    assert!(stderr(&script_options).contains("Class name required"));
    assert!(!stderr(&script_options).contains("Unknown argument"));
    assert!(!stderr(&script_options).contains("dalvikvm: notice:"), "{}", stderr(&script_options));
}

#[test]
fn cli_unwired_verbose_and_semantic_flags_are_not_silent() {
    let dex = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("ArrayInstanceofBehavior.dex");
    let dex = dex.to_str().expect("fixture path");

    let verbose = run(&["-verbose:gc,jit,jni,heap", "-cp", dex, "ArrayInstanceofBehavior"]);
    assert!(verbose.status.success(), "{}", stderr(&verbose));
    let err = stderr(&verbose);

    assert!(err.contains("-verbose:gc accepted"), "{}", err);
    assert!(err.contains("no JIT"), "{}", err);
    assert!(err.contains("no JNI"), "{}", err);
    assert!(err.contains("-verbose:heap accepted"), "{}", err);

    let bare_verbose = run(&["-verbose", "-showversion"]);
    assert!(bare_verbose.status.success(), "{}", stderr(&bare_verbose));
    assert!(stderr(&bare_verbose).contains("-verbose:gc accepted"), "{}", stderr(&bare_verbose));

    let class_verbose = run(&["-verbose:class", "-cp", dex, "ArrayInstanceofBehavior"]);
    assert!(class_verbose.status.success(), "{}", stderr(&class_verbose));
    assert!(stderr(&class_verbose).contains("[Loaded"), "{}", stderr(&class_verbose));
    assert!(!stderr(&class_verbose).contains("dalvikvm: notice:"), "{}", stderr(&class_verbose));

    for (flag, needle) in [
        ("-ea", "assertions are not enabled"),
        ("-agentlib:jdwp=transport=dt_socket", "agents and plugins are not loaded"),
        ("-javaagent:agent.jar", "agents and plugins are not loaded"),
        ("-Xrunjdwp:transport=dt_socket", "no JDWP debugger"),
        ("-Xverify:all", "bytecode verification is not performed"),
        ("-Xgc:concurrent", "GC options"),
        ("-Xusejit:true", "no JIT"),
        ("-XX:HeapDumpOnOutOfMemoryError", "-XX: options are accepted but not applied"),
    ] {
        let out = run(&[flag, "-cp", dex, "ArrayInstanceofBehavior"]);
        assert!(out.status.success(), "{}: {}", flag, stderr(&out));
        assert!(stderr(&out).contains(needle), "{}: {}", flag, stderr(&out));
    }

    let assertions_off = run(&["-da", "-Xverify:none", "-cp", dex, "ArrayInstanceofBehavior"]);
    assert!(assertions_off.status.success(), "{}", stderr(&assertions_off));
    assert!(!stderr(&assertions_off).contains("dalvikvm: notice:"), "{}", stderr(&assertions_off));
}

#[test]
fn cli_empty_values_and_typos_fail_with_usage() {
    for (args, needle) in [
        (vec!["-cp", "", "com.example.Main"], "-cp must be followed by an additional argument"),
        (vec!["-Xbootclasspath:", "com.example.Main"], "-Xbootclasspath: must be followed by a path"),
        (vec!["-D", "com.example.Main"], "-D must name a property"),
        (vec!["-D=value", "com.example.Main"], "-D must name a property"),
        (vec!["-verbose:", "com.example.Main"], "empty tag"),
        (vec!["-verbose:class,", "com.example.Main"], "empty tag"),
        (vec!["", ], "Class name required"),
        (vec!["--", ""], "Class name required"),
        (vec!["-agentbogus", "com.example.Main"], "Unknown argument: -agentbogus"),
        (vec!["-Xssbogus", "com.example.Main"], "not a valid memory value"),
    ] {
        let out = run(&args);
        assert!(!out.status.success(), "{:?}", args);
        assert!(stderr(&out).contains(needle), "{:?}: {}", args, stderr(&out));
        assert!(stderr(&out).contains("Usage: dalvikvm"), "{:?}: {}", args, stderr(&out));
    }

    let bad_stack = run(&["-Xssbogus", "com.example.Main"]);
    assert!(!stderr(&bad_stack).contains("divisible by 1024"), "{}", stderr(&bad_stack));
}

#[test]
fn env_toggles_parse_boolean_values() {
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let run_with = |value: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dalvikvm"));
        command.arg("-cp").arg(dir.join("NumbersBehavior.dex")).arg("NumbersBehavior");
        match value {
            Some(value) => command.env("DALVIKVM_PROFILE", value),
            None => command.env_remove("DALVIKVM_PROFILE"),
        };
        command.output().expect("run dalvikvm")
    };

    for off in [None, Some("0"), Some("false"), Some("FALSE"), Some("no"), Some("off")] {
        let out = run_with(off);
        assert!(out.status.success(), "{off:?}");
        assert!(!stderr(&out).contains("DALVIKVM RUNTIME PROFILE"), "{off:?} must not enable profiling");
    }

    for on in [Some("1"), Some("true"), Some("")] {
        let out = run_with(on);
        assert!(out.status.success(), "{on:?}");
        assert!(stderr(&out).contains("DALVIKVM RUNTIME PROFILE"), "{on:?} must enable profiling");
    }
}

#[test]
fn cli_threads_arg_env_precedence_and_invalid() {
    let dex = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures").join("ArrayInstanceofBehavior.dex");
    let dex = dex.to_str().expect("fixture path");
    let run_env = |args: &[&str], env_value: Option<&str>| {
        let mut command = Command::new(env!("CARGO_BIN_EXE_dalvikvm"));
        command.args(args);
        match env_value {
            Some(value) => command.env("DALVIKVM_THREADS", value),
            None => command.env_remove("DALVIKVM_THREADS"),
        };
        command.output().expect("run dalvikvm")
    };

    let baseline = run_env(&["-cp", dex, "ArrayInstanceofBehavior"], None);
    assert!(baseline.status.success(), "{}", stderr(&baseline));

    // Arg space and equals forms, 1 sequential, explicit high count,
    // duplicate last wins, env alone, and arg winning over invalid env
    // all produce identical output.
    for (args, env_value) in [
        (vec!["--threads", "1", "-cp", dex, "ArrayInstanceofBehavior"], None),
        (vec!["--threads=64", "-cp", dex, "ArrayInstanceofBehavior"], None),
        (vec!["--threads", "2", "--threads", "1", "-cp", dex, "ArrayInstanceofBehavior"], None),
        (vec!["-cp", dex, "ArrayInstanceofBehavior"], Some("1")),
        (vec!["--threads", "1", "-cp", dex, "ArrayInstanceofBehavior"], Some("bogus")),
    ] {
        let out = run_env(&args, env_value);
        assert!(out.status.success(), "{:?} env {:?}: {}", args, env_value, stderr(&out));
        assert_eq!(stdout(&out), stdout(&baseline), "{:?} env {:?}", args, env_value);
    }

    // A --threads token after the class is a guest argument, untouched
    // even when its value would be invalid as an option.
    let guest = run_env(&["-cp", dex, "ArrayInstanceofBehavior", "--threads", "0"], None);
    assert!(guest.status.success(), "{}", stderr(&guest));
    assert_eq!(stdout(&guest), stdout(&baseline));

    for value in ["0", "-1", "abc", "1.5", "65", "99999999999999999999999999", ""] {
        let out = run_env(&["--threads", value, "-cp", dex, "ArrayInstanceofBehavior"], None);
        assert!(!out.status.success(), "--threads {:?}", value);
        assert!(stderr(&out).contains("not a valid thread count (expected 1 to 64)"), "--threads {:?}: {}", value, stderr(&out));
        assert!(stdout(&out).is_empty(), "--threads {:?} must fail before execution", value);

        let out = run_env(&["-cp", dex, "ArrayInstanceofBehavior"], Some(value));
        assert!(!out.status.success(), "DALVIKVM_THREADS {:?}", value);
        assert!(stderr(&out).contains("DALVIKVM_THREADS"), "env {:?}: {}", value, stderr(&out));
        assert!(stdout(&out).is_empty(), "env {:?} must fail before execution", value);
    }

    let missing = run_env(&["--threads"], None);
    assert!(!missing.status.success());
    assert!(stderr(&missing).contains("--threads must be followed by an additional argument"), "{}", stderr(&missing));

    let help = run_env(&["--help"], None);
    assert!(help.status.success());
    assert!(stdout(&help).contains("--threads <n>"), "{}", stdout(&help));
    assert!(stdout(&help).contains("DALVIKVM_THREADS"), "{}", stdout(&help));
}

#[test]
fn cli_smali_hello_executes_and_wrong_inputs_fail_by_name() {
    let dir = std::env::temp_dir().join(format!("dalvikvm-cli-smali-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let smali = dir.join("Hello.smali");
    std::fs::write(&smali, include_str!("fixtures/ir/Hello.smali")).expect("write smali");
    let smali = smali.to_str().expect("smali path").to_string();

    let out = run(&["-cp", &smali, "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hello\n");

    for (args, needle) in [
        (vec!["-cp", "missing.smali", "Main"], "Classpath entry not found: 'missing.smali'"),
        (vec!["Hello.smali"], "is a smali source file, not a class name"),
        (vec!["-cp", "Main.class", "Main"], "Unsupported classpath entry 'Main.class'"),
        (vec!["-cp", "Main.java", "Main"], "Unsupported classpath entry 'Main.java'"),
    ] {
        let out = run(&args);
        assert!(!out.status.success(), "{:?}", args);
        assert!(stderr(&out).contains(needle), "{:?}: {}", args, stderr(&out));
        assert!(stdout(&out).is_empty(), "{:?} must fail before execution", args);
    }

    let help = run(&["--help"]);
    assert!(stdout(&help).contains("A .smali file on -cp runs"), "{}", stdout(&help));
    assert_eq!(stdout(&help).matches("-Xno-dex2oat").count(), 1, "{}", stdout(&help));
    assert!(!stdout(&help).contains("-Xnodex2oat"), "{}", stdout(&help));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_directory_loads_smali_and_dex_sorted_top_level() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-dir-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let hello = |text: &str| include_str!("fixtures/ir/Hello.smali").replace("\"hello\"", &format!("\"{}\"", text));

    // Mixed directory: uppercase extensions load, hidden files load,
    // subdirectories and other extensions are ignored.
    let mixed = base.join("mixed");
    std::fs::create_dir_all(mixed.join("nested")).expect("mixed dir");
    std::fs::write(mixed.join("B.SMALI"), hello("hello")).expect("write smali");
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ArrayInstanceofBehavior.dex");
    std::fs::copy(&fixture, mixed.join("Z.DEX")).expect("copy dex");
    std::fs::write(mixed.join("nested/Bad.smali"), "not smali").expect("write nested");
    std::fs::write(mixed.join("notes.txt"), "not smali").expect("write notes");
    let out = run(&["-verbose:class", "-cp", mixed.to_str().expect("mixed path"), "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hello\n");
    assert!(stderr(&out).contains("B.SMALI"), "{}", stderr(&out));
    assert!(stderr(&out).contains("Z.DEX"), "{}", stderr(&out));

    // Duplicate class: first file in sorted order wins, every run.
    let dup = base.join("dup");
    std::fs::create_dir_all(&dup).expect("dup dir");
    std::fs::write(dup.join("z-second.smali"), hello("second")).expect("write second");
    std::fs::write(dup.join("a-first.smali"), hello("first")).expect("write first");
    for _ in 0..3 {
        let out = run(&["-cp", dup.to_str().expect("dup path"), "Hello"]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(stdout(&out), "first\n");
    }

    // Hidden smali file loads.
    let hidden = base.join("hidden");
    std::fs::create_dir_all(&hidden).expect("hidden dir");
    std::fs::write(hidden.join(".hidden.smali"), hello("hidden")).expect("write hidden");
    let out = run(&["-cp", hidden.to_str().expect("hidden path"), "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hidden\n");

    // Malformed smali in a directory fails by file path.
    let bad = base.join("bad");
    std::fs::create_dir_all(&bad).expect("bad dir");
    std::fs::write(bad.join("Bad.smali"), ".class public LBad;\n.bogus\n").expect("write bad");
    let out = run(&["-cp", bad.to_str().expect("bad path"), "Bad"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("Bad.smali"), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    // Empty directory keeps the current main-not-found error.
    let empty = base.join("empty");
    std::fs::create_dir_all(&empty).expect("empty dir");
    let out = run(&["-cp", empty.to_str().expect("empty path"), "Hello"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("does not contain public static void main"), "{}", stderr(&out));

    std::fs::remove_dir_all(&base).ok();
}
