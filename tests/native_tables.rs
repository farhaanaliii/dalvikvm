use std::collections::BTreeSet;
use std::path::PathBuf;

// Native class facts live in several tables: the known-class registry,
// the parent table, the Cloneable list, and the direct-dispatch table.
// They drifted before (Cloneable named classes the registry did not
// know), so this test scans the sources and pins the tables together
// until they are generated from one typed registry.

fn source(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {}", path.display(), e))
}

fn quoted_names(text: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find('"') {
        let after = &rest[start + 1..];
        match after.find('"') {
            Some(end) => {
                let name = &after[..end];
                if name.contains('/') && name.chars().all(|c| c.is_ascii_alphanumeric() || "/$_".contains(c)) {
                    names.push(name.to_string());
                }
                rest = &after[end + 1..];
            }
            None => break,
        }
    }
    names
}

fn registry() -> Vec<String> {
    let text = source("src/native/lang/registry.rs");
    let body = text.split("static KNOWN_NATIVE_CLASSES").nth(1).expect("registry table");
    body.lines().filter_map(|line| {
        let line = line.trim();
        line.strip_prefix('"')?.split('"').next().map(|s| s.to_string())
    }).collect()
}

fn section(text: &str, start: &str, end: &str) -> String {
    let from = text.find(start).unwrap_or_else(|| panic!("missing {}", start));
    let rest = &text[from..];
    let to = rest.find(end).unwrap_or(rest.len());
    rest[..to].to_string()
}

#[test]
fn registry_is_sorted_and_unique() {
    let reg = registry();
    assert!(reg.len() > 400, "registry scan found only {}", reg.len());
    let mut sorted = reg.clone();
    sorted.sort();
    sorted.dedup();
    assert_eq!(reg, sorted, "registry must stay sorted for binary search, no duplicates");
}

#[test]
fn parent_table_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/common.rs");
    let body = section(&text, "fn native_parents", "\npub(crate) fn");
    let names = quoted_names(&body);
    assert!(names.len() > 200, "parent scan found only {}", names.len());
    let missing: Vec<&String> = names.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "native_parents names unregistered classes: {:?}", missing);
}

#[test]
fn cloneable_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/lang/mod.rs");
    let body = section(&text, "fn native_cloneable", "\n}\n");
    let names = quoted_names(&body);
    assert!(names.len() > 20, "cloneable scan found only {}", names.len());
    let missing: Vec<&String> = names.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "native_cloneable names unregistered classes: {:?}", missing);
}

#[test]
fn direct_dispatch_classes_are_registered() {
    let reg: BTreeSet<String> = registry().into_iter().collect();
    let text = source("src/native/direct.rs");
    let body = section(&text, "fn find_direct_native", "\n}\n");
    let mut classes = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if line.starts_with("(\"") {
            if let Some(name) = line[2..].split('"').next() {
                classes.insert(name.to_string());
            }
        }
    }
    assert!(classes.len() > 30, "direct scan found only {}", classes.len());
    let missing: Vec<&String> = classes.iter().filter(|n| !reg.contains(*n)).collect();
    assert!(missing.is_empty(), "direct dispatch names unregistered classes: {:?}", missing);
}

#[test]
fn throwable_classes_have_parents() {
    // Catch matching and instanceof walk native_parents. A registered
    // exception or error with no entry stops the walk at itself, so
    // catch (IOException) never matches its subclasses. Every
    // registered throwable must name its parent chain.
    let text = source("src/native/common.rs");
    let body = section(&text, "fn native_parents", "\npub(crate) fn");
    let mut keys = BTreeSet::new();
    for line in body.lines() {
        let line = line.trim_start();
        if line.starts_with('"') {
            if let Some(arm) = line.split("=>").next() {
                for name in quoted_names(arm) {
                    assert!(keys.insert(name.clone()), "duplicate native_parents key {}", name);
                }
            }
        }
    }
    assert!(keys.len() > 200, "parent key scan found only {}", keys.len());

    let missing: Vec<String> = registry().into_iter()
        .filter(|name| (name.ends_with("Exception") || name.ends_with("Error")) && !keys.contains(name))
        .collect();
    assert!(missing.is_empty(), "registered throwables without parents: {:?}", missing);
}
