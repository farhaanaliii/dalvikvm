#!/usr/bin/env python3
"""Regenerate behavior fixtures with a real JDK and D8, authors only.

JDK_HOME and ANDROID_BUILD_TOOLS come from the environment with no
defaults; a missing variable or tool fails visibly before any fixture
is touched. Each stage (javac, d8, java run) is labelled in its error,
and the .dex/.expected pair is only replaced after every stage for
that fixture succeeded, so a failure never leaves a half-updated pair.
"""

import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def require_env(name: str) -> Path:
    value = os.environ.get(name, "").strip()

    if not value:
        sys.exit(f"regenerate_fixtures: {name} is not set, no default is assumed")

    return Path(value)


def require_tool(path: Path, label: str) -> Path:
    if not path.is_file() or not os.access(path, os.X_OK):
        sys.exit(f"regenerate_fixtures: {label} tool {path} is not an executable file")

    return path


def regenerate(fixtures_dir: Path, name: str, javac: Path, java: Path, d8: Path) -> str | None:
    source = fixtures_dir / f"{name}.java"

    if not source.is_file():
        return f"source stage failed: {source} does not exist"

    with tempfile.TemporaryDirectory() as tmp:
        classes_dir = Path(tmp) / "classes"
        dex_dir = Path(tmp) / "dex"
        work_dir = Path(tmp) / "work"
        classes_dir.mkdir()
        dex_dir.mkdir()
        work_dir.mkdir()

        compiled = subprocess.run([str(javac), "-d", str(classes_dir), str(source)], capture_output=True, text=True)

        if compiled.returncode != 0:
            return f"javac stage failed:\n{compiled.stderr}"

        class_files = sorted(str(path) for path in classes_dir.rglob("*.class"))

        if not class_files:
            return "javac stage failed: no .class files produced"

        dexed = subprocess.run([str(d8), "--min-api", "21", "--output", str(dex_dir), *class_files], capture_output=True, text=True)

        if dexed.returncode != 0:
            return f"d8 stage failed:\n{dexed.stderr}"

        dex_output = dex_dir / "classes.dex"

        if not dex_output.is_file():
            return "d8 stage failed: classes.dex was not produced"

        ran = subprocess.run([str(java), "-cp", str(classes_dir), name], capture_output=True, cwd=work_dir)

        if ran.returncode != 0:
            return f"java run stage failed with exit code {ran.returncode}:\n{ran.stderr.decode(errors='replace')}"

        staged_dex = fixtures_dir / f"{name}.dex.new"
        staged_expected = fixtures_dir / f"{name}.expected.new"
        shutil.copyfile(dex_output, staged_dex)
        staged_expected.write_bytes(ran.stdout)
        staged_dex.replace(fixtures_dir / f"{name}.dex")
        staged_expected.replace(fixtures_dir / f"{name}.expected")

    return None


def main() -> int:
    jdk_home = require_env("JDK_HOME")
    build_tools = require_env("ANDROID_BUILD_TOOLS")
    javac = require_tool(jdk_home / "bin" / "javac", "javac")
    java = require_tool(jdk_home / "bin" / "java", "java")
    d8 = require_tool(build_tools / "d8", "d8")
    fixtures_dir = Path(__file__).resolve().parent.parent / "tests" / "fixtures"
    names = [arg.removesuffix(".java") for arg in sys.argv[1:]] or sorted(path.stem for path in fixtures_dir.glob("*.java"))

    for name in names:
        if Path(name).name != name:
            sys.exit(f"regenerate_fixtures: fixture name {name!r} must be a plain file stem, not a path")

    failures = {}

    for name in names:
        error = regenerate(fixtures_dir, name, javac, java, d8)
        print(f"{name}: {'FAIL' if error else 'OK'}")

        if error:
            failures[name] = error

    for name, error in failures.items():
        print(f"\n--- {name} ---\n{error}")

    print(f"\n{len(names) - len(failures)}/{len(names)} fixtures regenerated")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
