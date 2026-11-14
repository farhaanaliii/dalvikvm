use std::path::PathBuf;
use std::process::Command;

fn check(name: &str) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests").join("fixtures");
    let expected = std::fs::read_to_string(dir.join(format!("{name}.expected"))).unwrap();
    let output = Command::new(env!("CARGO_BIN_EXE_dalvikvm")).arg("-cp").arg(dir.join(format!("{name}.dex"))).arg(name).output().unwrap();
    assert!(output.status.success(), "{name} exited with {}", output.status);
    assert_eq!(String::from_utf8(output.stdout).unwrap(), expected, "{name} output diverged from the JDK");
}

#[test]
fn numbers_behavior() {
    check("NumbersBehavior");
}

#[test]
fn strings_behavior() {
    check("StringsBehavior");
}

#[test]
fn collections_behavior() {
    check("CollectionsBehavior");
}

#[test]
fn misc_behavior() {
    check("MiscBehavior");
}

#[test]
fn array_store_behavior() {
    check("ArrayStoreBehavior");
}

#[test]
fn wrappers_behavior() {
    check("WrappersBehavior");
}

#[test]
fn views_behavior() {
    check("ViewsBehavior");
}

#[test]
fn big_math_behavior() {
    check("BigMathBehavior");
}

#[test]
fn big_edge_behavior() {
    check("BigEdgeBehavior");
}

#[test]
fn big_edge2_behavior() {
    check("BigEdge2Behavior");
}

#[test]
fn buffer_math_behavior() {
    check("BufferMathBehavior");
}

#[test]
fn io_behavior() {
    check("IOBehavior");
}

#[test]
fn regex_behavior() {
    check("RegexBehavior");
}

#[test]
fn text_behavior() {
    check("TextBehavior");
}
