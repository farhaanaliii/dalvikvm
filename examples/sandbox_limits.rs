//! Run untrusted guest code under sandbox limits: deny-host
//! policy, fuel, deadline, and captured stdout. A guest that
//! loops forever or reaches for a host file comes back as a
//! distinct typed trap, never a panic and never silent success.
//! This is in-process policy, not OS isolation; see
//! docs/embedding.md for the process sandbox form.
//!
//! Run:
//!
//! ```sh
//! cargo run --example sandbox_limits
//! ```
//!
//! Expected output:
//!
//! ```text
//! captured stdout: "hello from the sandbox\n"
//! loop stopped by trap kind: fuel
//! host file stopped by trap kind: file
//! ```

use std::sync::Arc;
use std::time::Duration;

use dalvikvm::{CallStaticError, ExecuteError, ExecutionBudgetExceeded, SandboxTrap, Vm, VmShutdown, VmTrap};

fn guest() -> Arc<dalvikvm::dex::DexFile> {
    Arc::new(dalvikvm::smali!(r#"
.class public LSandboxGuest;
.super Ljava/lang/Object;

.method public static main([Ljava/lang/String;)V
    .registers 3
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello from the sandbox"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    return-void
.end method

.method public static loop()V
    .registers 1
    :again
    goto :again
.end method

.method public static readHostFile()V
    .registers 3
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, "/etc/hostname"
    invoke-direct {v0, v1}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {v0}, Ljava/io/FileInputStream;->close()V
    return-void
.end method
"#).expect("sandbox_limits: smali source did not assemble"))
}

fn trap_kind(err: &CallStaticError) -> &'static str {
    match err {
        CallStaticError::Execute(ExecuteError::Trap(VmTrap::Sandbox(trap))) => trap.kind.name(),
        other => panic!("sandbox_limits: expected a sandbox trap, got {other}"),
    }
}

fn main() {
    // Traps unwind guest frames internally and return as typed
    // Err values; silence the default panic report for those
    // payloads only, exactly as the CLI does.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if info.payload().downcast_ref::<SandboxTrap>().is_none()
            && info.payload().downcast_ref::<ExecutionBudgetExceeded>().is_none()
            && info.payload().downcast_ref::<VmShutdown>().is_none()
        {
            default_hook(info);
        }
    }));

    // Any sandbox_* builder call installs the deny-host policy
    // first, then applies that limit.
    let mut vm = Vm::builder()
        .dex(guest())
        .sandbox_fuel(100_000)
        .sandbox_deadline(Duration::from_secs(2))
        .sandbox_output_bytes(64 * 1024)
        .capture_stdout(true)
        .build();
    vm.run_main("SandboxGuest", &[]).expect("sandbox_limits: main threw");
    println!("captured stdout: {:?}", vm.take_captured_stdout().expect("sandbox_limits: stdout capture was enabled"));

    let err = vm.call_static("SandboxGuest", "loop", "()V", &[]).unwrap_err();
    println!("loop stopped by trap kind: {}", trap_kind(&err));
    vm.reset_after_budget_abort();

    let err = vm.call_static("SandboxGuest", "readHostFile", "()V", &[]).unwrap_err();
    println!("host file stopped by trap kind: {}", trap_kind(&err));
}
