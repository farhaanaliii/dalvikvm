use std::sync::Arc;
use std::time::Duration;

use dalvikvm::vm::{SandboxPolicy, SandboxStats, SandboxTrap, SandboxTrapKind, Vm};

enum Outcome {
    Done(String, Option<SandboxStats>),
    GuestError(String),
    Trap(SandboxTrapKind, String, Option<SandboxStats>),
}

fn run(source: &str, policy: Option<SandboxPolicy>) -> Outcome {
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
        Ok(Ok(_)) => Outcome::Done(vm.stdout_buffer.take().unwrap(), vm.sandbox_stats()),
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
        Outcome::Done(stdout, _) => panic!("expected {:?} trap, ran clean with stdout {:?}", kind, stdout),
        Outcome::GuestError(err) => panic!("expected {:?} trap, guest error {}", kind, err),
    }
}

fn expect_done(source: &str, policy: Option<SandboxPolicy>) -> String {
    match run(source, policy) {
        Outcome::Done(stdout, _) => stdout,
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
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("data.txt"), b"A").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", root.join("escape")).unwrap();

    let read = |path: &std::path::Path| {
        program(&format!(r#"
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, "{}"
    invoke-direct {{v0, v1}}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {{v0, v2}}, Ljava/io/PrintStream;->println(I)V
"#, path.display()))
    };

    let mut policy = SandboxPolicy::deny_host();
    policy.allow_roots.push(root.clone());
    assert_eq!(expect_done(&read(&root.join("data.txt")), Some(policy.clone())), "65\n");

    #[cfg(unix)]
    expect_trap(&read(&root.join("escape")), policy, SandboxTrapKind::File);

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
