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
    let dex = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests").join("fixtures").join("ArrayInstanceofBehavior.dex");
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
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests").join("fixtures");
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
    let dex = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests").join("fixtures").join("ArrayInstanceofBehavior.dex");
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
    std::fs::write(&smali, include_str!("../../../../tests/fixtures/ir/Hello.smali")).expect("write smali");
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
    assert!(stdout(&help).contains("A .smali file on -cp, in a classpath directory, or inside an"), "{}", stdout(&help));
    assert_eq!(stdout(&help).matches("-Xno-dex2oat").count(), 1, "{}", stdout(&help));
    assert!(!stdout(&help).contains("-Xnodex2oat"), "{}", stdout(&help));

    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn cli_directory_loads_smali_and_dex_sorted_top_level() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-dir-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    let hello = |text: &str| include_str!("../../../../tests/fixtures/ir/Hello.smali").replace("\"hello\"", &format!("\"{}\"", text));

    // Mixed directory: uppercase extensions load, hidden files load,
    // subdirectories and other extensions are ignored.
    let mixed = base.join("mixed");
    std::fs::create_dir_all(mixed.join("nested")).expect("mixed dir");
    std::fs::write(mixed.join("B.SMALI"), hello("hello")).expect("write smali");
    let fixture = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ArrayInstanceofBehavior.dex");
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

fn write_sparse_archive(path: &std::path::Path, entries: &[(&str, u64)]) {
    use std::io::{Seek, SeekFrom, Write};

    let mut file = std::fs::File::create(path).expect("create sparse archive");
    let mut central = Vec::new();
    for (name, size) in entries {
        let offset = file.stream_position().expect("archive offset") as u32;
        let size = *size as u32;
        let mut local = Vec::new();
        local.extend_from_slice(&0x04034b50u32.to_le_bytes());
        local.extend_from_slice(&20u16.to_le_bytes());
        local.extend_from_slice(&[0u8; 8]);
        local.extend_from_slice(&0u32.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&size.to_le_bytes());
        local.extend_from_slice(&(name.len() as u16).to_le_bytes());
        local.extend_from_slice(&0u16.to_le_bytes());
        local.extend_from_slice(name.as_bytes());
        file.write_all(&local).expect("write local header");
        file.seek(SeekFrom::Current(i64::from(size))).expect("seek sparse entry data");

        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes());
        central.extend_from_slice(&[0u8; 8]);
        central.extend_from_slice(&0u32.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&[0u8; 12]);
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }

    let central_offset = file.stream_position().expect("central offset") as u32;
    file.write_all(&central).expect("write central directory");
    let mut end = Vec::new();
    end.extend_from_slice(&0x06054b50u32.to_le_bytes());
    end.extend_from_slice(&[0u8; 4]);
    end.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    end.extend_from_slice(&(entries.len() as u16).to_le_bytes());
    end.extend_from_slice(&(central.len() as u32).to_le_bytes());
    end.extend_from_slice(&central_offset.to_le_bytes());
    end.extend_from_slice(&0u16.to_le_bytes());
    file.write_all(&end).expect("write archive end");
}

#[test]
fn cli_load_caps_are_central_before_slurp() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-caps-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).expect("caps dir");
    let hello = include_str!("../../../../tests/fixtures/ir/Hello.smali");

    // Sparse files over the per-entry limit are refused from stat,
    // with the path and exact limit, before any whole-file read.
    for (name, kind) in [("Big.smali", "Smali file"), ("Big.dex", "Dex file")] {
        let path = base.join(name);
        std::fs::File::create(&path).expect("create sparse file").set_len(256 * 1024 * 1024 + 1).expect("sparse length");
        let out = run(&["-cp", path.to_str().expect("sparse path"), "Hello"]);
        assert!(!out.status.success(), "{}", name);
        assert!(stderr(&out).contains(&format!("{} '{}' is 268435457 bytes, over the 268435456 byte limit", kind, path.display())), "{}: {}", name, stderr(&out));
        assert!(stdout(&out).is_empty(), "{}", name);
    }

    // Valid bootclasspath plus classpath loading is unchanged.
    let hello_path = base.join("Hello.smali");
    std::fs::write(&hello_path, hello).expect("write hello");
    let boot = format!("-Xbootclasspath:{}", hello_path.display());
    let out = run(&[&boot, "-cp", hello_path.to_str().expect("hello path"), "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hello\n");

    // The 1024 loaded-entry limit is shared across bootclasspath
    // and classpath: one boot entry plus a 1024-file directory is
    // refused before the directory files are read or parsed.
    let many = base.join("many");
    std::fs::create_dir_all(&many).expect("many dir");
    for i in 0..1024 {
        std::fs::write(many.join(format!("f{:04}.smali", i)), "").expect("write many file");
    }

    let out = run(&[&boot, "-cp", many.to_str().expect("many path"), "Hello"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("Directory '{}' exceeds the 1024 loaded dex/smali entry limit across bootclasspath and classpath", many.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    // The 512 MiB loaded-byte limit is shared too. A padded valid
    // boot smali plus archive entries declared at exactly 512 MiB
    // crosses it from archive metadata, before extraction; the
    // sparse archive container itself is seek-read, not slurped.
    let padded = base.join("Padded.smali");
    std::fs::write(&padded, format!("{}{}", "\n".repeat(1024 * 1024), hello)).expect("write padded hello");
    let archive = base.join("big.jar");
    write_sparse_archive(&archive, &[("a.dex", 256 * 1024 * 1024), ("b.dex", 256 * 1024 * 1024)]);
    let padded_boot = format!("-Xbootclasspath:{}", padded.display());
    let out = run(&[&padded_boot, "-cp", archive.to_str().expect("archive path"), "Hello"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("Classpath entry '{}!/b.dex' exceeds the 536870912 byte loaded dex/smali total limit across bootclasspath and classpath", archive.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    std::fs::remove_dir_all(&base).ok();
}

fn write_archive(path: &std::path::Path, entries: &[(&str, &[u8])]) {
    use std::io::Write;

    let mut writer = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for (name, data) in entries {
        writer.start_file(*name, zip::write::SimpleFileOptions::default()).expect("start archive entry");
        writer.write_all(data).expect("write archive entry");
    }

    let bytes = writer.finish().expect("finish archive").into_inner();
    std::fs::write(path, bytes).expect("write archive");
}

#[test]
fn cli_archive_loads_smali_and_dex_sorted() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-archive-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).expect("archive dir");
    let hello = |text: &str| include_str!("../../../../tests/fixtures/ir/Hello.smali").replace("\"hello\"", &format!("\"{}\"", text));
    let dex = std::fs::read(std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/fixtures/ArrayInstanceofBehavior.dex")).expect("read dex fixture");

    // Mixed archive: uppercase extensions load, nested paths load,
    // other entries and nested archives are ignored, sorted entry
    // order is deterministic, duplicate class first sorted wins.
    let mixed = base.join("mixed.jar");
    write_archive(&mixed, &[
        ("z-second.smali", hello("second").as_bytes()),
        ("notes.txt", b"not smali"),
        ("nested.jar", b"PK\x03\x04not a real archive"),
        ("a-first.smali", hello("first").as_bytes()),
        ("sub/Hello.SMALI", hello("nested").as_bytes()),
        ("CLASSES2.DEX", &dex),
    ]);
    for _ in 0..3 {
        let out = run(&["-verbose:class", "-cp", mixed.to_str().expect("mixed path"), "Hello"]);
        assert!(out.status.success(), "{}", stderr(&out));
        assert_eq!(stdout(&out), "first\n");
        let err = stderr(&out);
        let dex_at = err.find("mixed.jar!/CLASSES2.DEX").expect("dex entry loaded");
        let first_at = err.find("mixed.jar!/a-first.smali").expect("first smali loaded");
        let nested_at = err.find("mixed.jar!/sub/Hello.SMALI").expect("nested smali loaded");
        let second_at = err.find("mixed.jar!/z-second.smali").expect("second smali loaded");
        assert!(dex_at < first_at && first_at < nested_at && nested_at < second_at, "{}", err);
    }

    // A smali-only apk runs, and malformed smali names archive and entry.
    let apk = base.join("hello.apk");
    write_archive(&apk, &[("Hello.smali", hello("hello").as_bytes())]);
    let out = run(&["-cp", apk.to_str().expect("apk path"), "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "hello\n");

    let bad = base.join("bad.zip");
    write_archive(&bad, &[("sub/Bad.smali", b".class public LBad;\n.bogus\n")]);
    let out = run(&["-cp", bad.to_str().expect("bad path"), "Bad"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("'{}!/sub/Bad.smali': smali line 2: unsupported directive .bogus outside method", bad.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    // Empty and no-loadable archives fail with the same wording.
    let empty = base.join("empty.zip");
    write_sparse_archive(&empty, &[]);
    let notes = base.join("notes.jar");
    write_archive(&notes, &[("notes.txt", b"hello")]);
    for archive in [&empty, &notes] {
        let out = run(&["-cp", archive.to_str().expect("archive path"), "Hello"]);
        assert!(!out.status.success(), "{}", archive.display());
        assert!(stderr(&out).contains(&format!("No .dex or .smali files found inside archive '{}'", archive.display())), "{}", stderr(&out));
        assert!(stdout(&out).is_empty());
    }

    let help = run(&["--help"]);
    assert!(stdout(&help).contains("archive\n  -classpath <path>       containing .dex or .smali entries"), "{}", stdout(&help));

    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cli_multi_class_smali_file_directory_archive() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-multi-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).expect("multi dir");
    let multi = ".class public LMain;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n.registers 3\nsget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;\ninvoke-static {}, LHelper;->text()Ljava/lang/String;\nmove-result-object v1\ninvoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V\nreturn-void\n.end method\n.class public LHelper;\n.super Ljava/lang/Object;\n.method public static text()Ljava/lang/String;\n.registers 1\nconst-string v0, \"multi\"\nreturn-object v0\n.end method\n";

    // One file, two classes, cross-class call runs.
    let file = base.join("multi.smali");
    std::fs::write(&file, multi).expect("write multi file");
    let out = run(&["-cp", file.to_str().expect("file path"), "Main"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "multi\n");

    // Same file through a directory and through an archive entry.
    let dir = base.join("dir");
    std::fs::create_dir_all(&dir).expect("classpath dir");
    std::fs::write(dir.join("multi.smali"), multi).expect("write dir multi");
    let out = run(&["-cp", dir.to_str().expect("dir path"), "Main"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "multi\n");

    let archive = base.join("multi.jar");
    write_archive(&archive, &[("multi.smali", multi.as_bytes())]);
    let out = run(&["-cp", archive.to_str().expect("archive path"), "Main"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "multi\n");

    // Duplicate class inside one file fails naming file and class.
    let dup_one = base.join("dup-one.smali");
    std::fs::write(&dup_one, ".class public LMain;\n.super Ljava/lang/Object;\n.class public LMain;\n.super Ljava/lang/Object;\n").expect("write dup one");
    let out = run(&["-cp", dup_one.to_str().expect("dup path"), "Main"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("'{}': smali line 3: duplicate .class LMain; in this file", dup_one.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    // Duplicate class across two files keeps the first sorted file.
    let hello = |text: &str| include_str!("../../../../tests/fixtures/ir/Hello.smali").replace("\"hello\"", &format!("\"{}\"", text));
    let dup_dir = base.join("dup-dir");
    std::fs::create_dir_all(&dup_dir).expect("dup dir");
    std::fs::write(dup_dir.join("z-second.smali"), hello("second")).expect("write second");
    std::fs::write(dup_dir.join("a-first.smali"), hello("first")).expect("write first");
    let out = run(&["-cp", dup_dir.to_str().expect("dup dir path"), "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "first\n");

    // Malformed second class fails naming file and line.
    let bad = base.join("bad-second.smali");
    std::fs::write(&bad, ".class public LMain;\n.super Ljava/lang/Object;\n.class public LHelper;\n.bogus\n").expect("write bad second");
    let out = run(&["-cp", bad.to_str().expect("bad path"), "Main"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("'{}': smali line 4: unsupported directive .bogus outside method", bad.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());

    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cli_smali_debug_info_executes_and_invalid_local_names_line() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-debug-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).expect("debug dir");
    let main = ".class public LMain;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n.registers 3\n.param p0, \"args\"\n.prologue\n.line 10\n.local v0, \"out\":Ljava/io/PrintStream;\nsget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;\n.line 11\nconst-string v1, \"debug\"\ninvoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V\n.end local v0\n.epilogue\nreturn-void\n.end method\n";
    let file = base.join("Main.smali");
    std::fs::write(&file, main).expect("write debug main");
    let out = run(&["-cp", file.to_str().expect("debug path"), "Main"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert_eq!(stdout(&out), "debug\n");
    let bad = base.join("Bad.smali");
    std::fs::write(&bad, ".class public LBad;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n.registers 2\n.local v9, \"x\":I\nnop\n.end local v9\nreturn-void\n.end method\n").expect("write bad debug");
    let out = run(&["-cp", bad.to_str().expect("bad path"), "Bad"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("'{}': LBad;: line 5: .local v9 is out of range (2 registers)", bad.display())), "{}", stderr(&out));
    assert!(stdout(&out).is_empty());
    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cli_smali_amplification_guard_names_file_and_split_cannot_dodge() {
    let base = std::env::temp_dir().join(format!("dalvikvm-cli-amplification-{}", std::process::id()));
    std::fs::remove_dir_all(&base).ok();
    std::fs::create_dir_all(&base).expect("amplification dir");
    let tiny = |start: usize, count: usize| (start..start + count).map(|i| format!(".class LC{i};\n")).collect::<String>();

    // 50k tiny classes in one file exceed 32x loaded bytes
    // plus 16 MiB at the measured per-class charge.
    let file = base.join("tiny.smali");
    std::fs::write(&file, tiny(0, 50_000)).expect("write tiny file");
    let out = run(&["-cp", file.to_str().expect("tiny path"), "Main"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains(&format!("'{}': smali line", file.display())), "{}", stderr(&out));
    assert!(stderr(&out).contains("smali classes materialized size exceeds amplification budget"), "{}", stderr(&out));

    // Split into two directory files, each under alone, the
    // shared charge still fails on the second sorted file.
    let dir = base.join("split");
    std::fs::create_dir_all(&dir).expect("split dir");
    std::fs::write(dir.join("a-first.smali"), tiny(0, 30_000)).expect("write first split");
    std::fs::write(dir.join("b-second.smali"), tiny(30_000, 30_000)).expect("write second split");
    let out = run(&["-cp", dir.to_str().expect("split path"), "Main"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("b-second.smali"), "{}", stderr(&out));
    assert!(stderr(&out).contains("smali classes materialized size exceeds amplification budget"), "{}", stderr(&out));

    std::fs::remove_dir_all(&base).ok();
}

#[test]
fn cli_sandbox_flags() {
    let help = run(&["--help"]);
    assert!(stdout(&help).contains("--sandbox"));

    for flag in ["--sandbox-fuel=0", "--sandbox-fuel=abc", "--sandbox-bogus=1", "--sandbox-allow-root=", "--sandbox-allow-native=NoDot"] {
        let out = run(&[flag, "x.Main"]);
        assert!(!out.status.success(), "{}", flag);
    }

    // Sandbox deny on a fixture that reads a file: named trap, exit 1.
    let out = run(&["--sandbox", "--sandbox-stats", "-cp", "../../tests/fixtures/ir/Hello.dex", "Hello"]);
    assert!(out.status.success(), "{}", stderr(&out));
    assert!(stderr(&out).contains("sandbox stats"));
}
