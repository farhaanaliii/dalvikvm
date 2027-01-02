use std::env;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn build_date() -> String {
    let secs = match env::var("SOURCE_DATE_EPOCH") {
        Ok(value) => value.parse::<i64>().expect("SOURCE_DATE_EPOCH must be integer seconds"),
        Err(env::VarError::NotPresent) => SystemTime::now().duration_since(UNIX_EPOCH).expect("system clock before Unix epoch").as_secs() as i64,
        Err(error) => panic!("SOURCE_DATE_EPOCH is not valid Unicode: {}", error),
    };
    let days = secs.div_euclid(86400);
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z.rem_euclid(146097);
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { y + 1 } else { y };
    format!("{:04}-{:02}-{:02}", year, month, day)
}

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=TARGET");
    println!("cargo:rerun-if-env-changed=PROFILE");
    println!("cargo:rerun-if-env-changed=RUSTC");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let target = env::var("TARGET").expect("Cargo must set TARGET for build scripts");
    let profile = env::var("PROFILE").expect("Cargo must set PROFILE for build scripts");
    let rustc = env::var("RUSTC").expect("Cargo must set RUSTC for build scripts");
    let output = Command::new(&rustc).arg("--version").output().unwrap_or_else(|error| panic!("failed to run {} --version: {}", rustc, error));
    assert!(output.status.success(), "{} --version failed with {}", rustc, output.status);
    let rustc_version = String::from_utf8(output.stdout).expect("rustc --version output must be UTF-8").trim().to_string();
    assert!(!rustc_version.is_empty(), "rustc --version output was empty");
    println!("cargo:rustc-env=DALVIKVM_TARGET={}", target);
    println!("cargo:rustc-env=DALVIKVM_PROFILE_NAME={}", profile);
    println!("cargo:rustc-env=DALVIKVM_RUSTC={}", rustc_version);
    println!("cargo:rustc-env=DALVIKVM_BUILD_DATE={}", build_date());
}
