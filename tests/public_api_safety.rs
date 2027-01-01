use std::sync::Arc;
use std::time::{Duration, Instant};

use dalvikvm::vm::{ExecutionBudgetExceeded, SandboxTrap, SandboxTrapKind, Vm, VmShutdown, VmTrap};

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
    let def = dex.find_class("Lx;").unwrap();
    let encoded = def.direct_methods.iter().find(|m| dex.get_method(m.method_idx).unwrap().1 == "main").unwrap();
    let proto = dex.get_method(encoded.method_idx).unwrap().2.clone();
    let code = encoded.code.clone().unwrap();
    dalvikvm::interp::ensure_class_initialized(vm, "Lx;").unwrap();
    dalvikvm::interp::execute_method(vm, dex, "Lx;", "main", &proto, &code, &[]).unwrap();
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

    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_main(&mut vm, &dex)));
    let payload = result.expect_err("execute after shutdown must trap");
    match VmTrap::from_payload(payload) {
        Ok(VmTrap::Shutdown(shutdown)) => assert_eq!(shutdown, VmShutdown),
        other => panic!("expected distinct shutdown trap, got {:?}", other.map(|trap| trap.to_string())),
    }

    let sandbox = VmTrap::from_payload(Box::new(SandboxTrap { kind: SandboxTrapKind::Fuel, detail: "fuel".to_string() })).unwrap();
    assert!(matches!(sandbox, VmTrap::Sandbox(_)));
    let budget = VmTrap::from_payload(Box::new(ExecutionBudgetExceeded { limit: 1, steps: 2 })).unwrap();
    assert!(matches!(budget, VmTrap::Budget(_)));
}
