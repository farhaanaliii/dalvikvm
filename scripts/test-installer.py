#!/usr/bin/env python3
"""Local fixture test for install.sh and the manifest generator.

Builds fake release archives, generates latest.json from them, then
installs over file:// URLs in both manifest and pinned modes, and
proves a wrong checksum installs nothing. No network, no real assets.
"""
import hashlib, os, platform, subprocess, sys, tarfile, tempfile, zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
VERSION = "9.9.9-test.1"

def run(cmd, env=None):
    result = subprocess.run(cmd, env=env, text=True, capture_output=True)
    if result.returncode:
        print(result.stdout, result.stderr, file=sys.stderr)
        raise SystemExit(f"failed: {' '.join(map(str, cmd))}")
    return result

def make_assets(dist):
    dist.mkdir(parents=True)
    for name, archive in [("linux-x64", "tar.gz"), ("linux-arm64", "tar.gz"), ("windows-x64", "zip")]:
        stage = dist / f"dalvikvm-v{VERSION}-{name}"
        stage.mkdir()
        binary = stage / ("dalvikvm.exe" if name.startswith("windows") else "dalvikvm")
        binary.write_text('#!/bin/sh\necho "dalvikvm 9.9.9-test.1 (fixture)"\n')
        binary.chmod(0o755)
        path = dist / f"dalvikvm-v{VERSION}-{name}.{archive}"
        if archive == "zip":
            with zipfile.ZipFile(path, "w") as z:
                z.write(binary, f"{stage.name}/{binary.name}")
        else:
            with tarfile.open(path, "w:gz") as t:
                t.add(binary, f"{stage.name}/{binary.name}")
        digest = hashlib.sha256(path.read_bytes()).hexdigest()
        Path(f"{path}.sha256").write_text(f"{digest}  {path.name}\n")

def main():
    machine = platform.machine().lower()
    host = "linux-arm64" if machine in ("aarch64", "arm64") else "linux-x64"
    with tempfile.TemporaryDirectory() as tmp:
        tmp = Path(tmp)
        dist = tmp / "dist"
        make_assets(dist)
        manifest = tmp / "latest.json"
        base = f"file://{tmp}/releases"
        # Lay assets out like direct release URLs: <base>/v<version>/<asset>
        release = tmp / "releases" / f"v{VERSION}"
        release.mkdir(parents=True)
        for path in dist.iterdir():
            if path.is_file():
                path.rename(release / path.name)
        run([sys.executable, ROOT / "scripts/gen-install-manifest.py", "--version", VERSION,
             "--assets-dir", release, "--base-url", base, "--out", manifest])
        run([sys.executable, ROOT / "scripts/gen-install-manifest.py", "--check", manifest])

        env = dict(os.environ, HOME=str(tmp / "home"), SHELL="/bin/bash",
                   PATH="/usr/bin:/bin", DALVIKVM_MANIFEST_URL=f"file://{manifest}")
        out = run(["sh", ROOT / "install.sh"], env).stdout
        installed = tmp / "home/.local/bin/dalvikvm"
        assert installed.is_file() and os.access(installed, os.X_OK), out
        assert "fixture" in out and "Added" in out, out
        assert ".local/bin" in (tmp / "home/.bashrc").read_text()

        pin_env = dict(env, HOME=str(tmp / "pin-home"), DALVIKVM_VERSION=VERSION,
                       DALVIKVM_BASE_URL=base, DALVIKVM_MANIFEST_URL="file:///nonexistent")
        out = run(["sh", ROOT / "install.sh"], pin_env).stdout
        assert (tmp / "pin-home/.local/bin/dalvikvm").is_file(), out

        text = manifest.read_text()
        i = text.index('"sha256": "') + len('"sha256": "')
        bad = text[:i] + ("0" if text[i] != "0" else "1") + text[i + 1:]
        bad_manifest = tmp / "bad.json"
        bad_manifest.write_text(bad)
        bad_env = dict(env, HOME=str(tmp / "bad-home"),
                       DALVIKVM_MANIFEST_URL=f"file://{bad_manifest}")
        result = subprocess.run(["sh", ROOT / "install.sh"], env=bad_env,
                                text=True, capture_output=True)
        assert result.returncode and "SHA256 mismatch" in result.stderr, result
        assert not (tmp / "bad-home/.local/bin/dalvikvm").exists()
    print(f"installer fixture test ok ({host} host, manifest + pin + bad checksum)")

if __name__ == "__main__":
    main()
