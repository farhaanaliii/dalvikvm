use std::sync::Arc;
use std::time::Duration;

use dalvikvm::vm::{SandboxPolicy, SandboxStats, SandboxTrap, SandboxTrapKind, Vm};

mod common;

use common::smali_string;

enum Outcome {
    Done(String),
    GuestError(String),
    Trap(SandboxTrapKind, String, Option<SandboxStats>),
}

fn run(source: &str, policy: Option<SandboxPolicy>) -> Outcome {
    // Guest frames recurse on the host stack; the CLI and guest
    // threads run on 64 MiB stacks, so the harness does the same
    // instead of overflowing the small test thread in debug.
    let source = source.to_string();
    std::thread::Builder::new().stack_size(64 * 1024 * 1024).spawn(move || run_on_worker(&source, policy)).unwrap().join().unwrap()
}

fn run_on_worker(source: &str, policy: Option<SandboxPolicy>) -> Outcome {
    let dex = Arc::new(dalvikvm::parse_smali(source).unwrap());
    let mut vm = Vm::new();
    vm.stdout_buffer = Some(String::new());
    vm.add_dex(Arc::clone(&dex));
    if let Some(policy) = policy {
        vm.set_sandbox(Some(policy));
    }

    let def = dex.find_class("Lx;").unwrap();
    let encoded = def.direct_methods.iter().find(|m| dex.get_method(m.method_idx).unwrap().1 == "main").unwrap();
    let proto = dex.get_method(encoded.method_idx).unwrap().2.clone();
    let code = encoded.code.clone().unwrap();

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        dalvikvm::interp::ensure_class_initialized(&mut vm, "Lx;").map_err(|e| e.to_string())?;
        dalvikvm::interp::execute_method(&mut vm, &dex, "Lx;", "main", &proto, &code, &[]).map_err(|e| e.to_string())
    }));

    match result {
        Ok(Ok(_)) => Outcome::Done(vm.stdout_buffer.take().unwrap()),
        Ok(Err(err)) => Outcome::GuestError(err),
        Err(payload) => match payload.downcast::<SandboxTrap>() {
            Ok(trap) => {
                let stats = vm.sandbox_stats();
                vm.reset_after_budget_abort();
                Outcome::Trap(trap.kind, vm.stdout_buffer.take().unwrap(), stats)
            }
            Err(payload) => std::panic::resume_unwind(payload),
        },
    }
}

fn program(body: &str) -> String {
    format!(".class public Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n    .registers 10\n{body}\n    return-void\n.end method\n")
}

fn expect_trap(source: &str, policy: SandboxPolicy, kind: SandboxTrapKind) -> (String, SandboxStats) {
    match run(source, Some(policy)) {
        Outcome::Trap(got, stdout, stats) => {
            assert_eq!(got, kind);
            (stdout, stats.unwrap())
        }
        Outcome::Done(stdout) => panic!("expected {:?} trap, ran clean with stdout {:?}", kind, stdout),
        Outcome::GuestError(err) => panic!("expected {:?} trap, guest error {}", kind, err),
    }
}

fn expect_done(source: &str, policy: Option<SandboxPolicy>) -> String {
    match run(source, policy) {
        Outcome::Done(stdout) => stdout,
        Outcome::GuestError(err) => panic!("expected clean run, guest error {}", err),
        Outcome::Trap(kind, _, _) => panic!("expected clean run, trap {:?}", kind),
    }
}

const HELLO: &str = r#"
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#;

#[test]
fn unrestricted_unchanged_and_sandbox_hello() {
    assert_eq!(expect_done(&program(HELLO), None), "hello\n");
    assert_eq!(expect_done(&program(HELLO), Some(SandboxPolicy::deny_host())), "hello\n");
}

#[test]
fn file_deny_is_noncatchable() {
    let source = program(r#"
    :try_start
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, "/etc/passwd"
    invoke-direct {v0, v1}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    :try_end
    .catch Ljava/lang/Throwable; {:try_start .. :try_end} :caught
    goto :done
    :caught
    move-exception v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "caught"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done
"#);
    let (stdout, stats) = expect_trap(&source, SandboxPolicy::deny_host(), SandboxTrapKind::File);
    assert_eq!(stdout, "");
    assert_eq!(stats.denied, 1);
    assert_eq!(stats.traps, 1);
}

#[test]
fn file_allowed_root_and_symlink_escape() {
    let root = std::env::temp_dir().join(format!("dalvikvm-sandbox-test-{}", std::process::id()));
    let secret = std::env::temp_dir().join(format!("dalvikvm-sandbox-secret-{}.txt", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("data.txt"), b"A").unwrap();
    std::fs::write(&secret, b"S").unwrap();
    // Symlink escape is proven where the host lets the test create
    // the link; Windows without the privilege names the gap
    // instead of silently passing. Unix creation stays unwrap:
    // there it must prove.
    #[cfg(unix)]
    let linked = {
        std::os::unix::fs::symlink(&secret, root.join("escape")).unwrap();
        true
    };
    #[cfg(windows)]
    let linked = match std::os::windows::fs::symlink_file(&secret, root.join("escape")) {
        Ok(()) => true,
        Err(err) => {
            eprintln!("symlink escape proof unavailable on this Windows host: {err}");
            false
        }
    };
    #[cfg(not(any(unix, windows)))]
    let linked = {
        eprintln!("symlink escape proof unavailable on this platform");
        false
    };

    let read = |path: &std::path::Path| {
        program(&format!(r#"
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, {}
    invoke-direct {{v0, v1}}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {{v0, v2}}, Ljava/io/PrintStream;->println(I)V
"#, smali_string(&path.display().to_string())))
    };

    let mut policy = SandboxPolicy::deny_host();
    policy.allow_roots.push(root.clone());
    assert_eq!(expect_done(&read(&root.join("data.txt")), Some(policy.clone())), "65\n");

    if linked {
        expect_trap(&read(&root.join("escape")), policy, SandboxTrapKind::File);
    }

    let _ = std::fs::remove_dir_all(&root);
    let _ = std::fs::remove_file(&secret);
}

// A host path is data, not smali source: backslash, quote, and
// control characters in it (every Windows temp path carries
// backslashes) must reach the guest byte-exact through the
// escaped literal, inside an allowed root and denied outside it.
#[test]
fn host_path_escapes_into_smali_exactly() {
    #[cfg(windows)]
    let weird = format!("dalvikvm-sandbox-weird-{}-a b", std::process::id());
    #[cfg(not(windows))]
    let weird = format!("dalvikvm-sandbox-weird-{}-a\\b\"c\td", std::process::id());
    let root = std::env::temp_dir().join(weird);
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("data.txt"), b"A").unwrap();

    let read = program(&format!(r#"
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, {}
    invoke-direct {{v0, v1}}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {{v0, v2}}, Ljava/io/PrintStream;->println(I)V
"#, smali_string(&root.join("data.txt").display().to_string())));

    expect_trap(&read, SandboxPolicy::deny_host(), SandboxTrapKind::File);
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_roots.push(root.clone());
    assert_eq!(expect_done(&read, Some(policy)), "65\n");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn net_deny_and_allowed_host_refused_is_guest_error() {
    let source = program(r#"
    :try_start
    new-instance v0, Ljava/net/Socket;
    const-string v1, "127.0.0.1"
    const/16 v2, 9
    invoke-direct {v0, v1, v2}, Ljava/net/Socket;-><init>(Ljava/lang/String;I)V
    :try_end
    .catch Ljava/lang/Throwable; {:try_start .. :try_end} :caught
    goto :done
    :caught
    move-exception v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "caught"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done
"#);
    expect_trap(&source, SandboxPolicy::deny_host(), SandboxTrapKind::Net);

    let mut policy = SandboxPolicy::deny_host();
    policy.allow_hosts.push("127.0.0.1".to_string());
    assert_eq!(expect_done(&source, Some(policy)), "caught\n");
}

#[test]
fn env_process_and_reflection_deny() {
    let getenv = program(r#"
    const-string v0, "PATH"
    invoke-static {v0}, Ljava/lang/System;->getenv(Ljava/lang/String;)Ljava/lang/String;
    move-result-object v0
"#);
    expect_trap(&getenv, SandboxPolicy::deny_host(), SandboxTrapKind::Env);

    let mut policy = SandboxPolicy::deny_host();
    policy.allow_env.push("PATH".to_string());
    expect_done(&getenv, Some(policy));

    let exit = program("    const/4 v0, 0\n    invoke-static {v0}, Ljava/lang/System;->exit(I)V\n");
    expect_trap(&exit, SandboxPolicy::deny_host(), SandboxTrapKind::Process);

    let reflect = program(r#"
    new-instance v0, Ljava/io/File;
    const-string v1, "/etc/passwd"
    invoke-direct {v0, v1}, Ljava/io/File;-><init>(Ljava/lang/String;)V
    const-class v1, Ljava/io/File;
    const-string v2, "exists"
    const/4 v3, 0
    new-array v3, v3, [Ljava/lang/Class;
    invoke-virtual {v1, v2, v3}, Ljava/lang/Class;->getMethod(Ljava/lang/String;[Ljava/lang/Class;)Ljava/lang/reflect/Method;
    move-result-object v1
    const/4 v2, 0
    new-array v2, v2, [Ljava/lang/Object;
    invoke-virtual {v1, v0, v2}, Ljava/lang/reflect/Method;->invoke(Ljava/lang/Object;[Ljava/lang/Object;)Ljava/lang/Object;
    move-result-object v0
"#);
    expect_trap(&reflect, SandboxPolicy::deny_host(), SandboxTrapKind::File);
}

#[test]
fn quotas_fuel_deadline_output_thread_native() {
    let loop_forever = program("    :loop\n    goto :loop\n");

    let mut policy = SandboxPolicy::deny_host();
    policy.fuel = Some(10_000);
    expect_trap(&loop_forever, policy, SandboxTrapKind::Fuel);

    let mut policy = SandboxPolicy::deny_host();
    policy.deadline = Some(Duration::from_millis(50));
    expect_trap(&loop_forever, policy, SandboxTrapKind::Deadline);

    let mut policy = SandboxPolicy::deny_host();
    policy.output_bytes = Some(4);
    expect_trap(&program(HELLO), policy, SandboxTrapKind::Output);

    let thread = program(r#"
    new-instance v0, Ljava/lang/Thread;
    invoke-direct {v0}, Ljava/lang/Thread;-><init>()V
    invoke-virtual {v0}, Ljava/lang/Thread;->start()V
"#);
    let mut policy = SandboxPolicy::deny_host();
    policy.max_threads = Some(0);
    expect_trap(&thread, policy, SandboxTrapKind::Thread);

    let mut policy = SandboxPolicy::deny_host();
    policy.max_native_calls = Some(0);
    expect_trap(&program(HELLO), policy, SandboxTrapKind::Quota);
}

#[test]
fn heap_and_stack_quotas_trap() {
    let heap = program("    const v0, 10000000\n    new-array v0, v0, [B\n");
    let mut policy = SandboxPolicy::deny_host();
    policy.heap_bytes = Some(1024 * 1024);
    expect_trap(&heap, policy, SandboxTrapKind::Heap);

    let stack = ".class public Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n    .registers 2\n    invoke-static {}, Lx;->main()V\n    return-void\n.end method\n";
    let mut policy = SandboxPolicy::deny_host();
    policy.stack_depth = Some(50);
    expect_trap(stack, policy, SandboxTrapKind::Stack);
}

#[test]
fn allow_native_identity() {
    let getenv = program(r#"
    const-string v0, "PATH"
    invoke-static {v0}, Ljava/lang/System;->getenv(Ljava/lang/String;)Ljava/lang/String;
    move-result-object v0
"#);
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_native.push("java/lang/System.getenv".to_string());
    expect_done(&getenv, Some(policy));
}

#[test]
fn print_stream_and_writer_path_forms_are_file_gated() {
    let root = std::env::temp_dir().join(format!("dalvikvm-sandbox-print-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let target = root.join("escape.txt");
    let path = smali_string(&target.display().to_string());

    // Both classes, both path forms: the gate FAIL shape.
    for (class, arg) in [
        ("Ljava/io/PrintStream;", format!("const-string v1, {path}")),
        ("Ljava/io/PrintWriter;", format!("const-string v1, {path}")),
        ("Ljava/io/PrintStream;", format!("new-instance v1, Ljava/io/File;\n    const-string v2, {path}\n    invoke-direct {{v1, v2}}, Ljava/io/File;-><init>(Ljava/lang/String;)V")),
        ("Ljava/io/PrintWriter;", format!("new-instance v1, Ljava/io/File;\n    const-string v2, {path}\n    invoke-direct {{v1, v2}}, Ljava/io/File;-><init>(Ljava/lang/String;)V")),
    ] {
        let source = program(&format!("    new-instance v0, {class}\n    {arg}\n    invoke-direct {{v0, v1}}, {class}-><init>(Ljava/lang/String;)V\n"));
        // File form has a File signature; rebuild that shape exactly.
        let source = if arg.contains("Ljava/io/File;") {
            program(&format!("    new-instance v0, {class}\n    {arg}\n    invoke-direct {{v0, v1}}, {class}-><init>(Ljava/io/File;)V\n"))
        } else {
            source
        };
        expect_trap(&source, SandboxPolicy::deny_host(), SandboxTrapKind::File);
        assert!(!target.exists(), "sandbox escape created {}", target.display());
    }

    // Allowed root: writes, and counts as a file open.
    let write = program(&format!(r#"
    new-instance v0, Ljava/io/PrintStream;
    const-string v1, {path}
    invoke-direct {{v0, v1}}, Ljava/io/PrintStream;-><init>(Ljava/lang/String;)V
    const-string v1, "inside"
    invoke-virtual {{v0, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/PrintStream;->close()V
"#));
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_roots.push(root.clone());
    match run(&write, Some(policy)) {
        Outcome::Done(_) => {}
        Outcome::GuestError(err) => panic!("allowed root write failed: {err}"),
        Outcome::Trap(kind, _, _) => panic!("allowed root write trapped: {kind:?}"),
    }
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "inside\n");

    // Stream form only wraps a gated stream: pure under sandbox.
    let stream_form = program(r#"
    new-instance v1, Ljava/io/ByteArrayOutputStream;
    invoke-direct {v1}, Ljava/io/ByteArrayOutputStream;-><init>()V
    new-instance v0, Ljava/io/PrintStream;
    invoke-direct {v0, v1}, Ljava/io/PrintStream;-><init>(Ljava/io/OutputStream;)V
    const-string v1, "wrapped"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#);
    expect_done(&stream_form, Some(SandboxPolicy::deny_host()));

    // Unrestricted behavior unchanged.
    let _ = std::fs::remove_file(&target);
    expect_done(&write, None);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "inside\n");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn host_constructors_and_unclassified_natives_are_denied() {
    // Same-shape host constructors beyond the gate FAIL pair.
    let scanner = program(r#"
    new-instance v0, Ljava/util/Scanner;
    new-instance v1, Ljava/io/File;
    const-string v2, "/etc/passwd"
    invoke-direct {v1, v2}, Ljava/io/File;-><init>(Ljava/lang/String;)V
    invoke-direct {v0, v1}, Ljava/util/Scanner;-><init>(Ljava/io/File;)V
"#);
    expect_trap(&scanner, SandboxPolicy::deny_host(), SandboxTrapKind::File);

    let formatter = program(r#"
    new-instance v0, Ljava/util/Formatter;
    const-string v1, "/tmp/sandbox-escape-formatter.txt"
    invoke-direct {v0, v1}, Ljava/util/Formatter;-><init>(Ljava/lang/String;)V
"#);
    expect_trap(&formatter, SandboxPolicy::deny_host(), SandboxTrapKind::File);
    assert!(!std::path::Path::new("/tmp/sandbox-escape-formatter.txt").exists());

    let file_handler = program(r#"
    new-instance v0, Ljava/util/logging/FileHandler;
    const-string v1, "/tmp/sandbox-escape-handler.log"
    invoke-direct {v0, v1}, Ljava/util/logging/FileHandler;-><init>(Ljava/lang/String;)V
"#);
    expect_trap(&file_handler, SandboxPolicy::deny_host(), SandboxTrapKind::File);
    assert!(!std::path::Path::new("/tmp/sandbox-escape-handler.log").exists());

    // ZipInputStream spools the guest stream to a host temp file.
    let zip_input = program(r#"
    new-instance v1, Ljava/io/ByteArrayInputStream;
    const/4 v2, 0
    new-array v2, v2, [B
    invoke-direct {v1, v2}, Ljava/io/ByteArrayInputStream;-><init>([B)V
    new-instance v0, Ljava/util/zip/ZipInputStream;
    invoke-direct {v0, v1}, Ljava/util/zip/ZipInputStream;-><init>(Ljava/io/InputStream;)V
"#);
    expect_trap(&zip_input, SandboxPolicy::deny_host(), SandboxTrapKind::File);

    // Console and standard input are host access, not pure streams.
    let console = program("    invoke-static {}, Ljava/lang/System;->console()Ljava/io/Console;\n    move-result-object v0\n");
    expect_trap(&console, SandboxPolicy::deny_host(), SandboxTrapKind::Host);

    let stdin = program(r#"
    sget-object v0, Ljava/lang/System;->in:Ljava/io/InputStream;
    invoke-virtual {v0}, Ljava/io/InputStream;->read()I
    move-result v1
"#);
    expect_trap(&stdin, SandboxPolicy::deny_host(), SandboxTrapKind::Host);

    // Host properties are environment reads; writes always trap.
    let property = program(r#"
    const-string v0, "user.home"
    invoke-static {v0}, Ljava/lang/System;->getProperty(Ljava/lang/String;)Ljava/lang/String;
    move-result-object v0
"#);
    expect_trap(&property, SandboxPolicy::deny_host(), SandboxTrapKind::Env);
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_env.push("user.home".to_string());
    expect_done(&property, Some(policy.clone()));
    let set_property = program(r#"
    const-string v0, "user.home"
    const-string v1, "/tmp"
    invoke-static {v0, v1}, Ljava/lang/System;->setProperty(Ljava/lang/String;Ljava/lang/String;)Ljava/lang/String;
    move-result-object v0
"#);
    expect_trap(&set_property, policy, SandboxTrapKind::Env);

    // A file: URL is file access even when its host is allowed.
    let file_url = program(r#"
    new-instance v0, Ljava/net/URL;
    const-string v1, "file://localhost/etc/passwd"
    invoke-direct {v0, v1}, Ljava/net/URL;-><init>(Ljava/lang/String;)V
    invoke-virtual {v0}, Ljava/net/URL;->openStream()Ljava/io/InputStream;
    move-result-object v0
"#);
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_hosts.push("localhost".to_string());
    expect_trap(&file_url, policy, SandboxTrapKind::File);

    // XML parse over a File is file access.
    let xml_parse = program(r#"
    invoke-static {}, Ljavax/xml/parsers/DocumentBuilderFactory;->newInstance()Ljavax/xml/parsers/DocumentBuilderFactory;
    move-result-object v0
    invoke-virtual {v0}, Ljavax/xml/parsers/DocumentBuilderFactory;->newDocumentBuilder()Ljavax/xml/parsers/DocumentBuilder;
    move-result-object v0
    new-instance v1, Ljava/io/File;
    const-string v2, "/etc/passwd"
    invoke-direct {v1, v2}, Ljava/io/File;-><init>(Ljava/lang/String;)V
    invoke-virtual {v0, v1}, Ljavax/xml/parsers/DocumentBuilder;->parse(Ljava/io/File;)Lorg/w3c/dom/Document;
    move-result-object v0
"#);
    expect_trap(&xml_parse, SandboxPolicy::deny_host(), SandboxTrapKind::File);

    // Unclassified native family: denied by default, named, and
    // runnable only through the exact allowlist (where it then
    // fails visibly as unimplemented, never silently).
    let image_io = program(r#"
    new-instance v1, Ljava/io/File;
    const-string v2, "/etc/passwd"
    invoke-direct {v1, v2}, Ljava/io/File;-><init>(Ljava/lang/String;)V
    invoke-static {v1}, Ljavax/imageio/ImageIO;->read(Ljava/io/File;)Ljava/awt/image/BufferedImage;
    move-result-object v0
"#);
    expect_trap(&image_io, SandboxPolicy::deny_host(), SandboxTrapKind::Unclassified);
    let mut policy = SandboxPolicy::deny_host();
    policy.allow_native.push("javax/imageio/ImageIO.read".to_string());
    match run(&image_io, Some(policy)) {
        Outcome::GuestError(_) => {}
        Outcome::Done(stdout) => panic!("allowlisted unclassified ran clean: {stdout:?}"),
        Outcome::Trap(kind, _, _) => panic!("allowlisted unclassified trapped: {kind:?}"),
    }
}

#[test]
fn pure_families_run_under_sandbox() {
    let source = program(r#"
    new-instance v0, Ljava/util/ArrayList;
    invoke-direct {v0}, Ljava/util/ArrayList;-><init>()V
    const-string v1, "a"
    invoke-virtual {v0, v1}, Ljava/util/ArrayList;->add(Ljava/lang/Object;)Z
    move-result v1
    invoke-virtual {v0}, Ljava/util/ArrayList;->size()I
    move-result v1
    const/4 v2, 3
    const/4 v3, 7
    invoke-static {v2, v3}, Ljava/lang/Math;->max(II)I
    move-result v2
    add-int v1, v1, v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(I)V
"#);
    assert_eq!(expect_done(&source, Some(SandboxPolicy::deny_host())), "8\n");
    assert_eq!(expect_done(&source, None), "8\n");
}

#[test]
fn classpath_resource_read_is_file_gated() {
    let source = program(r#"
    invoke-static {}, Ljava/lang/ClassLoader;->getSystemClassLoader()Ljava/lang/ClassLoader;
    move-result-object v0
    const-string v1, "secret.txt"
    invoke-virtual {v0, v1}, Ljava/lang/ClassLoader;->getResourceAsStream(Ljava/lang/String;)Ljava/io/InputStream;
    move-result-object v0
"#);
    expect_trap(&source, SandboxPolicy::deny_host(), SandboxTrapKind::File);
}

#[test]
fn static_primitive_arg_is_not_stdin_receiver() {
    // Integer.valueOf(i) for small i: the argument word can
    // numerically equal the stdin object's heap id, which must
    // not reclassify a pure static call as standard-input host
    // access.
    let source = program(r#"
    const/4 v0, 0
    :loop
    invoke-static {v0}, Ljava/lang/Integer;->valueOf(I)Ljava/lang/Integer;
    move-result-object v1
    add-int/lit8 v0, v0, 1
    const/16 v2, 128
    if-lt v0, v2, :loop
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "valueof-ok"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#);
    assert_eq!(expect_done(&source, Some(SandboxPolicy::deny_host())), "valueof-ok\n");
}
