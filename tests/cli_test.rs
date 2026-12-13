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
    assert!(help.contains("--report-unimplemented"));
    assert!(help.contains("Accepted and ignored"));
    assert!(!help.contains("unique to ART"));

    for flag in ["-version", "--version", "--about", "-showversion"] {
        let out = run(&[flag]);
        assert!(out.status.success(), "{}", flag);
        let text = stdout(&out);
        assert!(text.contains(&format!("dalvikvm {}", env!("CARGO_PKG_VERSION"))), "{}", text);
        assert!(text.contains("Target:"));
        assert!(text.contains("Author: Farhan Ali"));
        assert!(text.contains("License: GPL-3.0-only"));
        assert!(text.contains("https://github.com/farhaanaliii/dalvikvm"));
        assert!(!text.contains("ART version"));
    }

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
}
