#![cfg(feature = "smali")]

// Phase 4 facade: builder, sandbox limits, run_main, call_static.
// The wide vm/interp paths stay reachable but doc-hidden; these
// tests use only the crate-root facade plus dex inspection.

use std::sync::Arc;
use std::time::Duration;

use dalvikvm::{CallStaticError, ExecuteError, SandboxTrapKind, Value, Vm, VmTrap};

fn dex() -> Arc<dalvikvm::dex::DexFile> {
    Arc::new(dalvikvm::smali!(r#"
.class public LFacade;
.super Ljava/lang/Object;

.field public static calls:I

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

.method public static bool(Z)Z
    .registers 1
    return p0
.end method

.method public static bytePlus(B)I
    .registers 2
    add-int/lit8 v0, p0, 1
    return v0
.end method

.method public static byte(B)B
    .registers 1
    return p0
.end method

.method public static char(C)C
    .registers 1
    return p0
.end method

.method public static shortPlus(S)I
    .registers 2
    add-int/lit8 v0, p0, 1
    return v0
.end method

.method public static short(S)S
    .registers 1
    return p0
.end method

.method public static long(J)J
    .registers 2
    return-wide p0
.end method

.method public static float(F)F
    .registers 1
    return p0
.end method

.method public static double(D)D
    .registers 2
    return-wide p0
.end method

.method public static text(Ljava/lang/String;)Ljava/lang/String;
    .registers 1
    return-object p0
.end method

.method public static nullString()Ljava/lang/String;
    .registers 1
    const/4 v0, 0
    return-object v0
.end method

.method public static objectIsNull(Ljava/lang/Object;)Z
    .registers 2
    if-eqz p0, :is_null
    const/4 v0, 0
    return v0
    :is_null
    const/4 v0, 1
    return v0
.end method

.method public static arrayIsNull([I)Z
    .registers 2
    if-eqz p0, :is_null
    const/4 v0, 0
    return v0
    :is_null
    const/4 v0, 1
    return v0
.end method

.method public static noop()V
    .registers 0
    return-void
.end method

.method public static makeObject()Ljava/lang/Object;
    .registers 2
    sget v0, LFacade;->calls:I
    add-int/lit8 v0, v0, 1
    sput v0, LFacade;->calls:I
    new-instance v0, Ljava/lang/Object;
    invoke-direct {v0}, Ljava/lang/Object;-><init>()V
    return-object v0
.end method

.method public static makeArray()[I
    .registers 2
    sget v0, LFacade;->calls:I
    add-int/lit8 v0, v0, 1
    sput v0, LFacade;->calls:I
    const/4 v0, 1
    new-array v0, v0, [I
    return-object v0
.end method

.method public static calls()I
    .registers 1
    sget v0, LFacade;->calls:I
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
    assert_eq!(vm.call_static("LFacade;", "add", "(II)I", &[Value::Int(19), Value::Int(23)]).unwrap(), Value::Int(42));
    assert_eq!(vm.call_static("Facade", "greet", "()Ljava/lang/String;", &[]).unwrap(), Value::String("hi facade".to_string()));
    let err = vm.call_static("Facade", "boom", "()V", &[]).unwrap_err();
    assert!(matches!(err, CallStaticError::Execute(ExecuteError::Guest(_))), "{err}");
    assert!(err.to_string().contains("facade boom"), "{err}");
}

#[test]
fn call_static_value_converts_every_narrow_type() {
    let mut vm = Vm::builder().dex(dex()).build();
    assert_eq!(vm.call_static("Facade", "bool", "(Z)Z", &[Value::Boolean(true)]).unwrap(), Value::Boolean(true));
    assert_eq!(vm.call_static("Facade", "byte", "(B)B", &[Value::Byte(-3)]).unwrap(), Value::Byte(-3));
    assert_eq!(vm.call_static("Facade", "bytePlus", "(B)I", &[Value::Byte(-1)]).unwrap(), Value::Int(0));
    assert_eq!(vm.call_static("Facade", "char", "(C)C", &[Value::Char(0x20ac)]).unwrap(), Value::Char(0x20ac));
    assert_eq!(vm.call_static("Facade", "short", "(S)S", &[Value::Short(-300)]).unwrap(), Value::Short(-300));
    assert_eq!(vm.call_static("Facade", "shortPlus", "(S)I", &[Value::Short(-2)]).unwrap(), Value::Int(-1));
    assert_eq!(vm.call_static("Facade", "long", "(J)J", &[Value::Long(-5_000_000_000)]).unwrap(), Value::Long(-5_000_000_000));
    assert_eq!(vm.call_static("Facade", "float", "(F)F", &[Value::Float(1.5)]).unwrap(), Value::Float(1.5));
    assert_eq!(vm.call_static("Facade", "double", "(D)D", &[Value::Double(-2.25)]).unwrap(), Value::Double(-2.25));
    assert_eq!(vm.call_static("Facade", "text", "(Ljava/lang/String;)Ljava/lang/String;", &[Value::String("in".to_string())]).unwrap(), Value::String("in".to_string()));
    assert_eq!(vm.call_static("Facade", "text", "(Ljava/lang/String;)Ljava/lang/String;", &[Value::Null]).unwrap(), Value::Null);
    assert_eq!(vm.call_static("Facade", "nullString", "()Ljava/lang/String;", &[]).unwrap(), Value::Null);
    assert_eq!(vm.call_static("Facade", "objectIsNull", "(Ljava/lang/Object;)Z", &[Value::Null]).unwrap(), Value::Boolean(true));
    assert_eq!(vm.call_static("Facade", "arrayIsNull", "([I)Z", &[Value::Null]).unwrap(), Value::Boolean(true));
    assert_eq!(vm.call_static("Facade", "noop", "()V", &[]).unwrap(), Value::Void);
}

#[test]
fn call_static_value_mismatch_is_named_and_never_runs_guest() {
    let mut vm = Vm::builder().dex(dex()).build();
    for (method, signature, args) in [
        ("add", "(II)I", vec![Value::Int(1)]),
        ("add", "(II)I", vec![Value::Int(1), Value::String("x".to_string())]),
        ("add", "(II)I", vec![Value::Null, Value::Int(1)]),
        ("long", "(J)J", vec![Value::Int(1)]),
        ("objectIsNull", "(Ljava/lang/Object;)Z", vec![Value::String("x".to_string())]),
        ("noop", "()V", vec![Value::Void]),
    ] {
        let err = vm.call_static("Facade", method, signature, &args).unwrap_err();
        assert!(matches!(err, CallStaticError::Value(_)), "{err}");
        assert!(err.to_string().contains("Value conversion failed"), "{err}");
        assert!(err.to_string().contains(method), "{err}");
    }
    for (method, signature) in [("makeObject", "()Ljava/lang/Object;"), ("makeArray", "()[I")] {
        let err = vm.call_static("Facade", method, signature, &[]).unwrap_err();
        assert!(matches!(err, CallStaticError::Value(_)), "{err}");
        assert!(err.to_string().contains("not supported by Value"), "{err}");
    }
    assert_eq!(vm.call_static("Facade", "calls", "()I", &[]).unwrap(), Value::Int(0));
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
    assert!(matches!(err, CallStaticError::Execute(ExecuteError::Trap(VmTrap::Sandbox(ref trap))) if trap.kind == SandboxTrapKind::Fuel), "{err}");
    vm.reset_after_budget_abort();

    let mut vm = Vm::builder().dex(dex()).sandbox_output_bytes(4).capture_stdout(true).build();
    let err = vm.run_main("Facade", &["hello facade"]).unwrap_err();
    assert!(matches!(err, ExecuteError::Trap(VmTrap::Sandbox(ref trap)) if trap.kind == SandboxTrapKind::Output), "{err}");
}

#[test]
fn builder_execution_budget_is_budget_trap_without_sandbox() {
    let mut vm = Vm::builder().dex(dex()).execution_budget(1_000).build();
    let err = vm.call_static("Facade", "loop", "()V", &[]).unwrap_err();
    assert!(matches!(err, CallStaticError::Execute(ExecuteError::Trap(VmTrap::Budget(_)))), "{err}");
    vm.reset_after_budget_abort();
}
