#![cfg(feature = "smali")]

// Phase 4 facade: builder, sandbox limits, run_main, call_static.
// The wide vm/interp paths stay reachable but doc-hidden; these
// tests use only the crate-root facade plus dex inspection.

use std::sync::Arc;
use std::time::Duration;

use dalvikvm::{ExecuteError, SandboxTrapKind, Vm, VmTrap};

fn dex() -> Arc<dalvikvm::dex::DexFile> {
    Arc::new(dalvikvm::smali!(r#"
.class public LFacade;
.super Ljava/lang/Object;

.method public static main([Ljava/lang/String;)V
    .registers 4
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const/4 v2, 0
    aget-object v1, p0, v2
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method

.method public static add(II)I
    .registers 2
    add-int v0, p0, p1
    return v0
.end method

.method public static greet()Ljava/lang/String;
    .registers 1
    const-string v0, "hi facade"
    return-object v0
.end method

.method public static boom()V
    .registers 2
    new-instance v0, Ljava/lang/RuntimeException;
    const-string v1, "facade boom"
    invoke-direct {v0, v1}, Ljava/lang/RuntimeException;-><init>(Ljava/lang/String;)V
    throw v0
.end method

.method public instance()I
    .registers 2
    const/4 v0, 7
    return v0
.end method

.method public static loop()V
    .registers 1
    :again
    goto :again
.end method
"#).unwrap())
}

#[test]
fn builder_run_main_captures_stdout_and_args() {
    let mut vm = Vm::builder().dex(dex()).capture_stdout(true).build();
    vm.run_main("Facade", &["hello facade"]).unwrap();
    assert_eq!(vm.take_captured_stdout().as_deref(), Some("hello facade\n"));
    assert_eq!(vm.take_captured_stdout().as_deref(), Some(""));
}

#[test]
fn call_static_values_string_and_guest_error() {
    let mut vm = Vm::builder().dex(dex()).build();
    assert_eq!(vm.call_static("LFacade;", "add", "(II)I", &[19, 23]).unwrap() as i32, 42);
    let id = vm.call_static("Facade", "greet", "()Ljava/lang/String;", &[]).unwrap();
    assert_eq!(vm.string_value(id as u32).as_deref(), Some("hi facade"));
    let err = vm.call_static("Facade", "boom", "()V", &[]).unwrap_err();
    assert!(matches!(err, ExecuteError::Guest(_)), "{err}");
    assert!(err.to_string().contains("facade boom"), "{err}");
}

#[test]
fn missing_class_method_and_non_static_are_named_guest_errors() {
    let mut vm = Vm::builder().dex(dex()).build();
    let err = vm.run_main("Nope", &[]).unwrap_err();
    assert!(err.to_string().contains("ClassNotFoundException"), "{err}");
    let err = vm.call_static("Facade", "nope", "()V", &[]).unwrap_err();
    assert!(err.to_string().contains("NoSuchMethodError"), "{err}");
    let err = vm.call_static("Facade", "instance", "()I", &[]).unwrap_err();
    assert!(err.to_string().contains("not static"), "{err}");
}

#[test]
fn builder_sandbox_limits_trap_by_name() {
    let mut vm = Vm::builder().dex(dex()).sandbox_fuel(1_000).sandbox_deadline(Duration::from_secs(5)).build();
    let err = vm.call_static("Facade", "loop", "()V", &[]).unwrap_err();
    assert!(matches!(err, ExecuteError::Trap(VmTrap::Sandbox(ref trap)) if trap.kind == SandboxTrapKind::Fuel), "{err}");
    vm.reset_after_budget_abort();

    let mut vm = Vm::builder().dex(dex()).sandbox_output_bytes(4).capture_stdout(true).build();
    let err = vm.run_main("Facade", &["hello facade"]).unwrap_err();
    assert!(matches!(err, ExecuteError::Trap(VmTrap::Sandbox(ref trap)) if trap.kind == SandboxTrapKind::Output), "{err}");
}

#[test]
fn builder_execution_budget_is_budget_trap_without_sandbox() {
    let mut vm = Vm::builder().dex(dex()).execution_budget(1_000).build();
    let err = vm.call_static("Facade", "loop", "()V", &[]).unwrap_err();
    assert!(matches!(err, ExecuteError::Trap(VmTrap::Budget(_))), "{err}");
    vm.reset_after_budget_abort();
}
