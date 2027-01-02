// Process sandbox proof: disposable worker, broker IPC, OS
// limits, in-process contract inside the worker. CLI-level on
// Unix and Windows; isolation fails by name elsewhere.
#![cfg(any(unix, windows))]

use std::io::Read;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[path = "../../../tests/common/mod.rs"]
mod common;

use common::smali_string;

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
    const-string v1, {}
    invoke-direct {{v0, v1}}, Ljava/io/PrintStream;-><init>(Ljava/lang/String;)V
    const-string v1, "escaped"
    invoke-virtual {{v0, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#,
        smali_string(&target.display().to_string())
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
    const-string v1, ROOTPATH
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
        read.replace("ROOTPATH", &smali_string(&root.join("data.txt").display().to_string()))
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

// The isolation line names what actually applied on this host;
// unrestricted runs carry no sandbox surface at all.
#[test]
fn isolation_report_names_mechanisms_and_unrestricted_is_clean() {
    let dir = smali_dir("report", &[("Hello", HELLO)]);
    let path = cp(&dir, "Hello");

    let isolated = run(&["--sandbox-isolate", "--sandbox-stats", "-cp", &path, "Hello"], &[], None);
    assert_eq!(isolated.code, Some(0), "{}", isolated.stderr);
    assert!(isolated.stderr.contains("sandbox isolation landlock="), "{}", isolated.stderr);
    assert!(isolated.stderr.contains("seccomp="), "{}", isolated.stderr);
    #[cfg(unix)]
    assert!(isolated.stderr.contains("namespaces="), "{}", isolated.stderr);
    #[cfg(windows)]
    {
        assert!(isolated.stderr.contains("landlock=unavailable-windows"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("seccomp=unavailable-windows"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("job=applied-active-process-1"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("file=unavailable-windows"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("network=unavailable-windows"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("file-size=unavailable-windows"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("open-files=unavailable-windows"), "{}", isolated.stderr);
    }
    #[cfg(all(target_os = "linux", any(target_arch = "x86_64", target_arch = "aarch64")))]
    assert!(isolated.stderr.contains("seccomp=allowlist-net-off"), "{}", isolated.stderr);
    #[cfg(target_os = "macos")]
    {
        assert!(isolated.stderr.contains("landlock=unavailable-macos"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("seccomp=unavailable-macos"), "{}", isolated.stderr);
        assert!(isolated.stderr.contains("namespaces=none"), "{}", isolated.stderr);
    }

    let plain = run(&["-cp", &path, "Hello"], &[], None);
    assert_eq!(plain.code, Some(0), "{}", plain.stderr);
    assert_eq!(plain.stdout, "hello-isolated\n");
    assert!(!plain.stderr.contains("sandbox"), "{}", plain.stderr);
}

#[cfg(target_os = "linux")]
fn landlock_applied(dir: &std::path::Path) -> bool {
    let out = run(&["--sandbox-isolate", "--sandbox-stats", "-cp", &cp(dir, "Hello"), "Hello"], &[], None);
    out.stderr.contains("landlock=applied")
}

// In-process policy bypassed by an explicit allow-native: the OS layer
// alone must still block reads and writes outside the roots,
// /proc views, the broker IPC fd, and writes into the
// classpath directory. Skips by name where Landlock is
// unavailable on the host; the isolation line says so.
#[cfg(target_os = "linux")]
#[test]
fn os_layer_blocks_allow_native_bypass() {
    let dir = smali_dir("bypass", &[("Hello", HELLO)]);
    if !landlock_applied(&dir) {
        return;
    }
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, b"S").unwrap();
    let classpath_write = dir.join("pwned-classpath.txt");
    let outside_write = std::env::temp_dir().join(format!("dalvikvm-sandbox2-pwned-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&outside_write);

    let read_block = |label: &str, path: &str| {
        let path = smali_string(path);
        format!(
            r#"
    .try_start :try_{label}
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, {path}
    invoke-direct {{v0, v1}}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "{label}-open"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    .try_end :end_{label}
    goto :done_{label}
    :catch_{label}
    move-exception v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "{label}-blocked"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done_{label}
    .catch Ljava/io/IOException; {{:try_{label} .. :end_{label}}} :catch_{label}
"#
        )
    };
    let write_block = |label: &str, path: &str| {
        let path = smali_string(path);
        format!(
            r#"
    .try_start :try_{label}
    new-instance v0, Ljava/io/PrintStream;
    const-string v1, {path}
    invoke-direct {{v0, v1}}, Ljava/io/PrintStream;-><init>(Ljava/lang/String;)V
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "{label}-open"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    .try_end :end_{label}
    goto :done_{label}
    :catch_{label}
    move-exception v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "{label}-blocked"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done_{label}
    .catch Ljava/io/IOException; {{:try_{label} .. :end_{label}}} :catch_{label}
"#
        )
    };
    let body = format!(
        "{}{}{}{}{}",
        read_block("secret", &secret.display().to_string()),
        read_block("proc", "/proc/self/environ"),
        read_block("fd3", "/proc/self/fd/3"),
        write_block("classpath", &classpath_write.display().to_string()),
        write_block("outside", &outside_write.display().to_string()),
    );
    std::fs::write(
        dir.join("Bypass.smali"),
        format!(".class public LBypass;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"),
    )
    .unwrap();

    let out = run(
        &[
            "--sandbox-isolate",
            "--sandbox-allow-native=java/io/FileInputStream.*",
            "--sandbox-allow-native=java/io/PrintStream.*",
            "-cp",
            &cp(&dir, "Bypass"),
            "Bypass",
        ],
        &[],
        None,
    );
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "secret-blocked\nproc-blocked\nfd3-blocked\nclasspath-blocked\noutside-blocked\n", "{}", out.stderr);
    assert!(!classpath_write.exists(), "guest wrote into the classpath dir");
    assert!(!outside_write.exists(), "guest wrote outside every root");
}

#[test]
fn isolated_symlink_escape_and_stdin_closed() {
    let dir = smali_dir("symlink", &[("Hello", HELLO)]);
    let root = dir.join("root");
    std::fs::create_dir_all(&root).unwrap();
    let secret = dir.join("secret.txt");
    std::fs::write(&secret, b"S").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&secret, root.join("link.txt")).unwrap();
    #[cfg(windows)]
    if let Err(error) = std::os::windows::fs::symlink_file(&secret, root.join("link.txt")) {
        eprintln!("symlink escape unproven here: creating a symlink needs privilege on this Windows host: {}", error);
        // The stdin half below still proves the closed handle;
        // only the symlink-escape half is privilege-gated.
        let stdin = r#"
    sget-object v0, Ljava/lang/System;->in:Ljava/io/InputStream;
    invoke-virtual {v0}, Ljava/io/InputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, v2}, Ljava/io/PrintStream;->println(I)V
"#;
        std::fs::write(
            dir.join("Stdin.smali"),
            format!(".class public LStdin;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{stdin}\n    return-void\n.end method\n"),
        )
        .unwrap();
        let eof = run(&["--sandbox-isolate", "--sandbox-allow-native=java/io/InputStream.*", "-cp", &cp(&dir, "Stdin"), "Stdin"], &[], None);
        assert_eq!(eof.code, Some(0), "{}", eof.stderr);
        assert_eq!(eof.stdout, "-1\n");
        return;
    }
    let read = format!(
        r#"
    new-instance v0, Ljava/io/FileInputStream;
    const-string v1, {}
    invoke-direct {{v0, v1}}, Ljava/io/FileInputStream;-><init>(Ljava/lang/String;)V
    invoke-virtual {{v0}}, Ljava/io/FileInputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {{v0, v2}}, Ljava/io/PrintStream;->println(I)V
"#,
        smali_string(&root.join("link.txt").display().to_string())
    );
    std::fs::write(
        dir.join("Read.smali"),
        format!(".class public LRead;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{read}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let out = run(
        &["--sandbox-isolate", &format!("--sandbox-allow-root={}", root.display()), "-cp", &cp(&dir, "Read"), "Read"],
        &[],
        None,
    );
    assert_eq!(out.code, Some(1));
    assert!(out.stderr.contains("sandbox trap (file)"), "{}", out.stderr);
    assert!(out.stdout.is_empty(), "{}", out.stdout);

    // Standard input is host access in-process and closed at
    // the OS layer: bypassing the classification reads EOF.
    let stdin = r#"
    sget-object v0, Ljava/lang/System;->in:Ljava/io/InputStream;
    invoke-virtual {v0}, Ljava/io/InputStream;->read()I
    move-result v2
    sget-object v0, Ljava/lang/System;->out:Ljava/io/PrintStream;
    invoke-virtual {v0, v2}, Ljava/io/PrintStream;->println(I)V
"#;
    std::fs::write(
        dir.join("Stdin.smali"),
        format!(".class public LStdin;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{stdin}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let trapped = run(&["--sandbox-isolate", "-cp", &cp(&dir, "Stdin"), "Stdin"], &[], None);
    assert_eq!(trapped.code, Some(1));
    assert!(trapped.stderr.contains("sandbox trap (host)"), "{}", trapped.stderr);

    let eof = run(
        &["--sandbox-isolate", "--sandbox-allow-native=java/io/InputStream.*", "-cp", &cp(&dir, "Stdin"), "Stdin"],
        &[],
        None,
    );
    assert_eq!(eof.code, Some(0), "{}", eof.stderr);
    assert_eq!(eof.stdout, "-1\n");
}

// Network off traps in-process; an allow-host with the wrong
// port plus an allowlisted Socket class is blocked by the
// Landlock TCP port rule at OS level; the exact allow-host
// connects. The listener counts accepts so a blocked connect
// cannot hide behind a refused one.
#[cfg(target_os = "linux")]
#[test]
fn isolated_socket_port_scope_and_allow_host() {
    let dir = smali_dir("socket", &[("Hello", HELLO)]);
    if !landlock_applied(&dir) {
        return;
    }
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    listener.set_nonblocking(true).unwrap();
    let accepts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let server = {
        let accepts = std::sync::Arc::clone(&accepts);
        let stop = std::sync::Arc::clone(&stop);
        std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok(_) => {
                        accepts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(10)),
                }
            }
        })
    };

    let body = format!(
        r#"
    .try_start :try_connect
    new-instance v0, Ljava/net/Socket;
    const-string v1, "127.0.0.1"
    const v2, {port}
    invoke-direct {{v0, v1, v2}}, Ljava/net/Socket;-><init>(Ljava/lang/String;I)V
    invoke-virtual {{v0}}, Ljava/net/Socket;->close()V
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "connected"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    .try_end :end_connect
    goto :done_connect
    :catch_connect
    move-exception v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "blocked"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done_connect
    .catch Ljava/io/IOException; {{:try_connect .. :end_connect}} :catch_connect
"#
    );
    std::fs::write(
        dir.join("Connect.smali"),
        format!(".class public LConnect;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let path = cp(&dir, "Connect");

    let denied = run(&["--sandbox-isolate", "-cp", &path, "Connect"], &[], None);
    assert_eq!(denied.code, Some(1));
    assert!(denied.stderr.contains("sandbox trap (net)"), "{}", denied.stderr);

    let wrong_port = if port == 1 { 2 } else { port - 1 };
    let scoped = run(
        &[
            "--sandbox-isolate",
            &format!("--sandbox-allow-host=127.0.0.1:{wrong_port}"),
            "--sandbox-allow-native=java/net/Socket.*",
            "-cp",
            &path,
            "Connect",
        ],
        &[],
        None,
    );
    assert_eq!(scoped.code, Some(0), "{}", scoped.stderr);
    assert_eq!(scoped.stdout, "blocked\n", "{}", scoped.stderr);

    let allowed = run(
        &["--sandbox-isolate", &format!("--sandbox-allow-host=127.0.0.1:{port}"), "-cp", &path, "Connect"],
        &[],
        None,
    );
    assert_eq!(allowed.code, Some(0), "{}", allowed.stderr);
    assert_eq!(allowed.stdout, "connected\n", "{}", allowed.stderr);

    std::thread::sleep(Duration::from_millis(300));
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    let _ = server.join();
    assert_eq!(accepts.load(std::sync::atomic::Ordering::Relaxed), 1, "only the allowed connect may reach the listener");
}

// Process execution stays blocked even when the Runtime
// identity is allowlisted past the in-process policy: the native is
// unimplemented and fails by name, and clone is threads-only
// with execve unlisted in the seccomp filter behind it.
#[cfg(target_os = "linux")]
#[test]
fn isolated_exec_blocked_despite_allow_native() {
    let dir = smali_dir("exec", &[("Hello", HELLO)]);
    let target = std::env::temp_dir().join(format!("dalvikvm-sandbox2-exec-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let body = format!(
        r#"
    .try_start :try_exec
    invoke-static {{}}, Ljava/lang/Runtime;->getRuntime()Ljava/lang/Runtime;
    move-result-object v0
    const-string v1, {}
    invoke-virtual {{v0, v1}}, Ljava/lang/Runtime;->exec(Ljava/lang/String;)Ljava/lang/Process;
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "exec-open"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    .try_end :end_exec
    goto :done_exec
    :catch_exec
    move-exception v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "exec-blocked"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done_exec
    .catch Ljava/lang/Throwable; {{:try_exec .. :end_exec}} :catch_exec
"#,
        smali_string(&format!("/bin/touch {}", target.display()))
    );
    std::fs::write(
        dir.join("Exec.smali"),
        format!(".class public LExec;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let out = run(
        &["--sandbox-isolate", "--sandbox-allow-native=java/lang/Runtime.*", "-cp", &cp(&dir, "Exec"), "Exec"],
        &[],
        None,
    );
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "exec-blocked\n", "{}", out.stderr);
    assert!(!target.exists(), "isolated guest executed touch");
}


// Windows network restriction is the in-process policy only,
// named unavailable-windows in the isolation line: denied
// traps, the exact allow-host connects. No OS port scope is
// claimed or asserted here.
#[cfg(windows)]
#[test]
fn isolated_socket_policy_and_allow_host_windows() {
    let dir = smali_dir("socket-win", &[("Hello", HELLO)]);
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let body = format!(
        r#"
    new-instance v0, Ljava/net/Socket;
    const-string v1, "127.0.0.1"
    const v2, {port}
    invoke-direct {{v0, v1, v2}}, Ljava/net/Socket;-><init>(Ljava/lang/String;I)V
    invoke-virtual {{v0}}, Ljava/net/Socket;->close()V
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "connected"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
"#
    );
    std::fs::write(
        dir.join("Connect.smali"),
        format!(".class public LConnect;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let path = cp(&dir, "Connect");

    let denied = run(&["--sandbox-isolate", "-cp", &path, "Connect"], &[], None);
    assert_eq!(denied.code, Some(1));
    assert!(denied.stderr.contains("sandbox trap (net)"), "{}", denied.stderr);

    let allowed = run(&["--sandbox-isolate", "--sandbox-stats", &format!("--sandbox-allow-host=127.0.0.1:{port}"), "-cp", &path, "Connect"], &[], None);
    assert_eq!(allowed.code, Some(0), "{}", allowed.stderr);
    assert_eq!(allowed.stdout, "connected\n", "{}", allowed.stderr);
    assert!(allowed.stderr.contains("network=unavailable-windows"), "{}", allowed.stderr);
    drop(listener);
}

// The job object holds exactly one active process, verified
// by the worker before guest code runs and named in the
// isolation line; a guest exec attempt creates nothing.
#[cfg(windows)]
#[test]
fn isolated_child_process_blocked_windows() {
    let dir = smali_dir("exec-win", &[("Hello", HELLO)]);
    let target = std::env::temp_dir().join(format!("dalvikvm-sandbox2-exec-{}.txt", std::process::id()));
    let _ = std::fs::remove_file(&target);
    let body = format!(
        r#"
    .try_start :try_exec
    invoke-static {{}}, Ljava/lang/Runtime;->getRuntime()Ljava/lang/Runtime;
    move-result-object v0
    const-string v1, {}
    invoke-virtual {{v0, v1}}, Ljava/lang/Runtime;->exec(Ljava/lang/String;)Ljava/lang/Process;
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "exec-open"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    .try_end :end_exec
    goto :done_exec
    :catch_exec
    move-exception v2
    sget-object v3, Ljava/lang/System;->out:Ljava/io/PrintStream;
    const-string v1, "exec-blocked"
    invoke-virtual {{v3, v1}}, Ljava/io/PrintStream;->println(Ljava/lang/String;)V
    :done_exec
    .catch Ljava/lang/Throwable; {{:try_exec .. :end_exec}} :catch_exec
"#,
        smali_string(&format!("cmd /c echo escaped > {}", target.display()))
    );
    std::fs::write(
        dir.join("Exec.smali"),
        format!(".class public LExec;\n.super Ljava/lang/Object;\n.method public static main([Ljava/lang/String;)V\n    .registers 8\n{body}\n    return-void\n.end method\n"),
    )
    .unwrap();
    let out = run(&["--sandbox-isolate", "--sandbox-stats", "--sandbox-allow-native=java/lang/Runtime.*", "-cp", &cp(&dir, "Exec"), "Exec"], &[], None);
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(out.stdout, "exec-blocked\n", "{}", out.stderr);
    assert!(out.stderr.contains("job=applied-active-process-1"), "{}", out.stderr);
    assert!(!target.exists(), "isolated guest executed cmd");
}

// Guest threads run under the allowlist: clone is threads-only
// and clone3 returns ENOSYS so glibc falls back to it. The
// fixture output is the JDK-captured expected file.
#[test]
fn isolated_guest_threads_match_jdk_fixture() {
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests").join("fixtures");
    let expected = std::fs::read_to_string(fixtures.join("ThreadCoordinationBehavior.expected")).unwrap();
    let dex = fixtures.join("ThreadCoordinationBehavior.dex").display().to_string();
    let out = run(&["--sandbox-isolate", "-cp", &dex, "ThreadCoordinationBehavior"], &[], None);
    assert_eq!(out.code, Some(0), "{}", out.stderr);
    assert_eq!(out.stdout.replace("\r\n", "\n"), expected.replace("\r\n", "\n"));
}
