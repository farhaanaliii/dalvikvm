// Sandbox layer 2 proof: disposable worker, broker IPC, OS
// limits, layer 1 contract inside the worker. CLI-level, Unix
// only; isolation fails by name elsewhere.
#![cfg(unix)]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct Run {
    code: Option<i32>,
    stdout: String,
    stderr: String,
    elapsed: Duration,
}

fn run(args: &[&str], env: &[(&str, &str)], cwd: Option<&PathBuf>) -> Run {
    let started = Instant::now();
    let mut command = Command::new(env!("CARGO_BIN_EXE_dalvikvm"));
    command.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    for (name, value) in env {
        command.env(name, value);
    }
    if let Some(cwd) = cwd {
        command.current_dir(cwd);
    }
    let mut child: Child = command.spawn().expect("spawn dalvikvm");
    let mut out_pipe = child.stdout.take().unwrap();
    let mut err_pipe = child.stderr.take().unwrap();
    let out_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_thread = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });
    let code = loop {
        match child.try_wait().expect("wait dalvikvm") {
            Some(status) => break status.code(),
            None if started.elapsed() > Duration::from_secs(30) => {
                let _ = child.kill();
                panic!("dalvikvm {:?} did not finish in 30s", args);
            }
            None => std::thread::sleep(Duration::from_millis(10)),
        }
    };
    Run {
        code,
        stdout: String::from_utf8_lossy(&out_thread.join().unwrap()).into_owned(),
        stderr: String::from_utf8_lossy(&err_thread.join().unwrap()).into_owned(),
        elapsed: started.elapsed(),
    }
}

fn smali_dir(name: &str, programs: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dalvikvm-sandbox2-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for (class, body) in programs {
        let source = format!(
            ".class public L{class};\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"
        );
        std::fs::write(dir.join(format!("{class}.smali")), source).unwrap();
    }
    dir
}

fn cp(dir: &std::path::Path, class: &str) -> String {
    dir.join(format!("{class}.smali")).display().to_string()
}

const HELLO: &str = r#"
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "hello-isolated"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#;

#[test]
fn isolated_hello_and_stats() {
    let dir = smali_dir("hello", &[("Hello", HELLO)]);
    let out = run(&["--sandbox-isolate", "--sandbox-stats", "-cp", &cp(&dir, "Hello"), "Hello"], &[], None);
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "hello-isolated\n");
    assert!(out.stderr.contains("sandbox stats native_calls=1"), "{}", out.stderr);
}

#[test]
fn isolated_file_escape_traps_and_creates_nothing() {
    let target = std::env::temp_dir().join(format!("dalvikvm-sandbox2-escape-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let body = format!(
        r#"
    new-instance v0, Ljava/io/PrintStream;
    const-string v1, "{}"
    invoke-direct {{v0, v1}}, Ljava/io/PrintStream;-><init>(Ljava/lang/String;)V
    const-string v1, "escaped"
    invoke-virtual {{v0, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#,
        target.display()
    );
    let dir = smali_dir("escape", &[("Escape", &body)]);
    let out = run(&["--sandbox-isolate", "-cp", &cp(&dir, "Escape"), "Escape"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("sandbox trap (file)"), "{}", out.stderr);
    assert!(!target.exists(), "isolated guest created {}", target.display());
}

#[test]
fn isolated_env_scrubbed_unless_allowed() {
    let body = r#"
    const-string v0, "SB2_SECRET"
    invoke-static {v0}, Ljava/lang/System;->getenv(Ljava/lang/String;)Ljava/lang/String;
    move-result-object v1
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#;
    let dir = smali_dir("env", &[("Env", body)]);
    let path = cp(&dir, "Env");

    let denied = run(&["--sandbox-isolate", "-cp", &path, "Env"], &[("SB2_SECRET", "hunter2")], None);
    assert_eq!(denied.code, Some(1));
    assert!(denied.stderr.contains("sandbox trap (env)"), "{}", denied.stderr);
    assert!(!denied.stdout.contains("hunter2"));

    let allowed = run(&["--sandbox-isolate", "--sandbox-allow-env=SB2_SECRET", "-cp", &path, "Env"], &[("SB2_SECRET", "hunter2")], None);
    assert_eq!(allowed.code, Some(0), "{}", allowed.stderr);
    assert_eq!(allowed.stdout, "hunter2\n");
}

#[test]
fn isolated_deadline_kills_blocking_sleep() {
    let body = r#"
    const-wide/32 v0, 60000
    invoke-static {v0, v1}, Ljava/lang/Thread;->sleep(J)V
"#;
    let dir = smali_dir("sleep", &[("Sleep", body)]);
    let out = run(&["--sandbox-isolate", "--sandbox-deadline-ms=300", "-cp", &cp(&dir, "Sleep"), "Sleep"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("sandbox trap (deadline)"), "{}", out.stderr);
    assert!(out.elapsed < Duration::from_secs(10), "broker kill took {:?}", out.elapsed);
}

#[test]
fn isolated_output_flood_capped_by_broker() {
    let body = r#"
    :loop
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx"
    invoke-virtual {v0, v1}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    goto :loop
"#;
    let dir = smali_dir("flood", &[("Flood", body)]);
    let out = run(&["--sandbox-isolate", "--sandbox-output=1000", "-cp", &cp(&dir, "Flood"), "Flood"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("sandbox trap (output)"), "{}", out.stderr);
    assert!(out.stdout.len() <= 1000, "forwarded {} bytes over the cap", out.stdout.len());
}

#[test]
fn isolated_cpu_and_fuel_limits_name_the_trap() {
    let dir = smali_dir("loop", &[("Loop", "    :loop\n    goto :loop")]);
    let path = cp(&dir, "Loop");

    let fuel = run(&["--sandbox-isolate", "--sandbox-fuel=100000", "-cp", &path, "Loop"], &[], None);
    assert_eq!(fuel.code, Some(1));
    assert!(fuel.stderr.contains("sandbox trap (fuel)"), "{}", fuel.stderr);

    let cpu = run(&["--sandbox-isolate", "--sandbox-limit-cpu-seconds=1", "-cp", &path, "Loop"], &[], None);
    assert_eq!(cpu.code, Some(1));
    assert!(cpu.stderr.contains("CPU limit 1s"), "{}", cpu.stderr);
    assert!(cpu.elapsed < Duration::from_secs(10), "cpu kill took {:?}", cpu.elapsed);
}

#[test]
fn isolated_memory_bomb_dies_named_broker_alive() {
    let body = r#"
    new-instance v3, Ljava/util/ArrayList;
    invoke-direct {v3}, Ljava/util/ArrayList;-><init>()V
    :loop
    const v0, 1048576
    new-array v1, v0, [B
    invoke-virtual {v3, v1}, Ljava/util/ArrayList;->add(Ljava/lang/Object;)Z
    goto :loop
"#;
    let dir = smali_dir("bomb", &[("Bomb", body)]);
    let out = run(&["--sandbox-isolate", "--sandbox-limit-memory=256m", "--sandbox-heap=4g", "-cp", &cp(&dir, "Bomb"), "Bomb"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(
        out.stderr.contains("OutOfMemoryError") || out.stderr.contains("sandbox worker died"),
        "{}",
        out.stderr
    );
    assert!(out.elapsed < Duration::from_secs(10), "memory kill took {:?}", out.elapsed);
}

#[test]
fn isolated_allow_root_and_relative_classpath() {
    let read = r#"
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, "ROOT/data.txt"
    invoke-direct {v0, v1}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {v0}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, v2}, Ljava/io/PrintStream;->println(I)V
"#;
    let dir = smali_dir("root", &[("Hello", HELLO)]);
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::write(root.join("data.txt"), b"A").unwrap();
    std::fs::write(dir.join("Read.smali"), format!(
        ".class public LRead;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{}\n    return-void\n.end method\n",
        read.replace("ROOT", &root.display().to_string())
    )).unwrap();

    let allowed = run(
        &["--sandbox-isolate", &format!("--sandbox-allow-root={}", root.display()), "-cp", &cp(&dir, "Read"), "Read"],
        &[],
        None,
    );
    assert_eq!(allowed.code, Some(0), "{}", allowed.stderr);
    assert_eq!(allowed.stdout, "65\n");

    // Relative classpath resolves in the broker, not the empty
    // worker cwd.
    let relative = run(&["--sandbox-isolate", "-cp", "Hello.smali", "Hello"], &[], Some(&dir));
    assert_eq!(relative.code, Some(0), "{}", relative.stderr);
    assert_eq!(relative.stdout, "hello-isolated\n");
}

#[test]
fn isolated_process_exit_and_guest_exception_named() {
    let exit = r#"
    const/4 v0, 7
    invoke-static {v0}, Ljava/lang/System;->exit(I)V
"#;
    let boom = r#"
    new-instance v0, Ljava/lang/RuntimeException;
    const-string v1, "guest-boom"
    invoke-direct {v0, v1}, Ljava/lang/RuntimeException;-><init>(Ljava/lang/String;)V
    throw v0
"#;
    let dir = smali_dir("exit", &[("Exit", exit), ("Boom", boom)]);

    let out = run(&["--sandbox-isolate", "-cp", &cp(&dir, "Exit"), "Exit"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("sandbox trap (process)"), "{}", out.stderr);

    let out = run(&["--sandbox-isolate", "-cp", &cp(&dir, "Boom"), "Boom"], &[], None);
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("guest-boom"), "{}", out.stderr);
}

#[test]
fn worker_flag_alone_and_bad_limits_fail_by_name() {
    let dir = smali_dir("flags", &[("Hello", HELLO)]);
    let path = cp(&dir, "Hello");

    let worker = run(&["--sandbox-worker", "--sandbox", "-cp", &path, "Hello"], &[], None);
    assert_eq!(worker.code, Some(1));
    assert!(worker.stderr.contains("sandbox isolation failed"), "{}", worker.stderr);
    assert!(!worker.stdout.contains("hello-isolated"));

    for flag in ["--sandbox-limit-memory=0", "--sandbox-limit-cpu-seconds=0", "--sandbox-limit-open-files=abc", "--sandbox-limit-bogus=1"] {
        let out = run(&[flag, "-cp", &path, "Hello"], &[], None);
        assert_eq!(out.code, Some(1), "{}", flag);
        assert!(!out.stdout.contains("hello-isolated"), "{}", flag);
    }

    let help = run(&["--help"], &[], None);
    assert!(help.stdout.contains("--sandbox-isolate"), "{}", help.stdout);
    assert!(help.stdout.contains("--sandbox-limit-memory"), "{}", help.stdout);
}
