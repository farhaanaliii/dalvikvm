#!/usr/bin/env python3
"""Verify Cargo, lock, changelog heading and docs agree.

Single docs source: README.md and docs/*.md carry the real current
version. This fails on any mismatch: Cargo.lock or the latest
CHANGELOG heading differing from Cargo.toml, the README badge not
matching, a pinned rev in docs differing from Cargo.toml, or a
stale duplicate docs source reappearing. Historical changelog and
release-notes literals are not checked.
"""
import re, sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def read(path):
    return path.read_bytes().decode("utf-8").replace("\r\n", "\n").replace("\r", "\n")


def main():
    cargo = read(ROOT / "Cargo.toml")
    version = re.search(r'(?m)^version = "([^"]+)"', cargo).group(1)
    rev = re.search(r'(?m)^pinned_rev = "([0-9a-f]{40})"', cargo).group(1)
    lock = re.search(r'(?ms)^name = "dalvikvm"\nversion = "([^"]+)"', read(ROOT / "Cargo.lock")).group(1)
    changelog = re.search(r"(?m)^## \[(\d+\.\d+\.\d+(?:-[0-9A-Za-z.]+)?)\]", read(ROOT / "CHANGELOG.md")).group(1)
    bad = [f"{name} {found} != Cargo.toml {version}"
           for name, found in [("Cargo.lock", lock), ("CHANGELOG.md", changelog)]
           if found != version]
    # Workspace crates version in lockstep and publish nothing.
    lock_text = read(ROOT / "Cargo.lock")
    for crate in ["dalvikvm", "dalvikvm-ir", "dalvikvm-dex", "dalvikvm-smali", "dalvikvm-cli"]:
        manifest = ROOT / "Cargo.toml" if crate == "dalvikvm" else ROOT / "crates" / crate / "Cargo.toml"
        text = read(manifest)
        found = re.search(r'(?m)^version = "([^"]+)"', text).group(1)
        if found != version:
            bad.append(f"{manifest.relative_to(ROOT)} {found} != Cargo.toml {version}")
        if not re.search(r"(?m)^publish = false$", text):
            bad.append(f"{manifest.relative_to(ROOT)} publish is not false")
        locked = re.search(rf'(?ms)^name = "{crate}"\nversion = "([^"]+)"', lock_text)
        if locked is None or locked.group(1) != version:
            bad.append(f"Cargo.lock {crate} != Cargo.toml {version}")
    badge = version.replace("-", "--")
    if f"badge/version-{badge}-" not in read(ROOT / "README.md"):
        bad.append(f"README.md badge != {badge}")
    for path in [ROOT / "README.md", *sorted((ROOT / "docs").glob("*.md"))]:
        for found in re.findall(r'rev = "([0-9a-f]{40})"', read(path)):
            if found != rev:
                bad.append(f"{path.relative_to(ROOT)} pinned rev {found[:7]} != {rev[:7]}")
    for stale in ["docs-src", "README.template.md", "scripts/render-docs.py"]:
        if (ROOT / stale).exists():
            bad.append(f"stale duplicate docs source: {stale}")
    if bad:
        print("\n".join(bad), file=sys.stderr)
        sys.exit(1)
    print(f"version {version} consistent in Cargo, lock, changelog, README and docs")


if __name__ == "__main__":
    main()
