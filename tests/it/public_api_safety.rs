use std::sync::Arc;
use std::time::{Duration, Instant};

use dalvikvm::vm::{ExecuteError, SandboxPolicy, SandboxTrapKind, Vm, VmShutdown, VmTrap};

fn source(run_body: &str, main_body: &str) -> String {
    format!(
        ".class public LWorker;\n.super Ljava/lang/Object;\n.implements Ljava/lang/Runnable;\n.method public constructor <init>()V\n    .registers 1\n    invoke-direct {{p0}}, Ljava/lang/Object;-><init>()V\n    return-void\n.end method\n.method public run()V\n    .registers 4\n{run_body}\n    return-void\n.end method\n.class public Lx;\n.super Ljava/lang/Object;\n.method public static main()V\n    .registers 4\n{main_body}\n    return-void\n.end method\n"
    )
}

fn boxed_vm(source: &str) -> (Box<Vm>, Arc<dalvikvm::dex::DexFile>) {
    let dex = Arc::new(dalvikvm::parse_smali(source).unwrap());
    let mut vm = Box::new(Vm::new());
    vm.add_dex(Arc::clone(&dex));
    (vm, dex)
}

fn run_main(vm: &mut Vm, dex: &Arc<dalvikvm::dex::DexFile>) {
    run_main_result(vm, dex).unwrap();
}

fn run_main_result(vm: &mut Vm, dex: &Arc<dalvikvm::dex::DexFile>) -> Result<u64, ExecuteError> {
    let def = dex.find_class("Lx;").unwrap();
    let encoded = def.direct_methods.iter().find(|m| dex.get_method(m.method_idx).unwrap().1 == "main").unwrap();
    let proto = dex.get_method(encoded.method_idx).unwrap().2.clone();
    let code = encoded.code.clone().unwrap();
    dalvikvm::interp::ensure_class_initialized(vm, "Lx;")?;
    dalvikvm::interp::execute_method(vm, dex, "Lx;", "main", &proto, &code, &[])
}

const START_DAEMON: &str = r#"
    new-instance v0, LWorker;
    invoke-direct {v0}, LWorker;-><init>()V
    new-instance v1, Ljava/lang/Thread;
    invoke-direct {v1, v0}, Ljava/lang/Thread;-><init>(Ljava/lang/Runnable;)V
    const/4 v2, 1
    invoke-virtual {v1, v2}, Ljava/lang/Thread;->setDaemon(Z)V
    invoke-virtual {v1}, Ljava/lang/Thread;->start()V
"#;

#[test]
fn drop_joins_busy_daemon_thread() {
    let (mut vm, dex) = boxed_vm(&source("    :loop\n    goto :loop\n", START_DAEMON));
    run_main(&mut vm, &dex);
    let started = Instant::now();
    drop(vm);
    assert!(started.elapsed() < Duration::from_secs(10), "drop hung on busy daemon: {:?}", started.elapsed());
}

#[test]
fn shutdown_wakes_sleeping_daemon_thread() {
    let sleep = r#"
    :loop
    const-wide/32 v0, 60000
    invoke-static {v0, v1}, Ljava/lang/Thread;->sleep(J)V
    goto :loop
"#;
    let (mut vm, dex) = boxed_vm(&source(sleep, START_DAEMON));
    run_main(&mut vm, &dex);
    std::thread::sleep(Duration::from_millis(50));
    let started = Instant::now();
    vm.shutdown();
    assert!(vm.is_shutdown());
    assert!(started.elapsed() < Duration::from_secs(10), "shutdown hung on sleeping daemon: {:?}", started.elapsed());
    vm.shutdown();
}

#[test]
fn drop_stops_busy_executor_worker() {
    let submit = r#"
    invoke-static {}, Ljava/util/concurrent/Executors;->newSingleThreadExecutor()Ljava/util/concurrent/ExecutorService;
    move-result-object v0
    new-instance v1, LWorker;
    invoke-direct {v1}, LWorker;-><init>()V
    invoke-interface {v0, v1}, Ljava/util/concurrent/ExecutorService;->submit(Ljava/lang/Runnable;)Ljava/util/concurrent/Future;
"#;
    let (mut vm, dex) = boxed_vm(&source("    :loop\n    goto :loop\n", submit));
    run_main(&mut vm, &dex);
    let started = Instant::now();
    drop(vm);
    assert!(started.elapsed() < Duration::from_secs(10), "drop hung on executor worker: {:?}", started.elapsed());
}

#[test]
fn shutdown_is_terminal_and_trap_is_distinct() {
    let (mut vm, dex) = boxed_vm(&source("", ""));
    run_main(&mut vm, &dex);
    vm.shutdown();

    // No catch_unwind: the trap is a typed Err, distinct from a
    // guest failure.
    let err = run_main_result(&mut vm, &dex).expect_err("execute after shutdown must trap");
    match err.trap() {
        Some(VmTrap::Shutdown(shutdown)) => assert_eq!(*shutdown, VmShutdown),
        other => panic!("expected distinct shutdown trap, got {:?}", other),
    }
    assert!(err.guest().is_none());
}

#[test]
fn sandbox_and_budget_traps_are_typed_err_not_panic() {
    let loop_body = "    :loop\n    goto :loop\n";
    let (mut vm, dex) = boxed_vm(&source("", loop_body));
    let mut policy = SandboxPolicy::deny_host();
    policy.fuel = Some(10_000);
    vm.set_sandbox(Some(policy));
    let err = run_main_result(&mut vm, &dex).expect_err("fuel quota must trap");
    match err.trap() {
        Some(VmTrap::Sandbox(trap)) => assert_eq!(trap.kind, SandboxTrapKind::Fuel),
        other => panic!("expected sandbox trap, got {:?}", other),
    }
    vm.reset_after_budget_abort();
    drop(vm);

    let (mut vm, dex) = boxed_vm(&source("", loop_body));
    vm.set_execution_budget(Some(10_000));
    let err = run_main_result(&mut vm, &dex).expect_err("budget must trap");
    match err.trap() {
        Some(VmTrap::Budget(exceeded)) => assert_eq!(exceeded.limit, 10_000),
        other => panic!("expected budget trap, got {:?}", other),
    }
    vm.reset_after_budget_abort();
}

#[test]
fn guest_throw_is_guest_err_not_trap() {
    let throw_body = "    new-instance v0, Ljava/lang/IllegalStateException;\n    invoke-direct {v0}, Ljava/lang/IllegalStateException;-><init>()V\n    throw v0\n";
    let (mut vm, dex) = boxed_vm(&source("", throw_body));
    let err = run_main_result(&mut vm, &dex).expect_err("guest throw must fail");
    let guest = err.guest().expect("guest throw must be a guest error");
    assert!(guest.message().contains("IllegalStateException"), "guest error names throwable: {}", guest);
    assert!(err.trap().is_none());
}
