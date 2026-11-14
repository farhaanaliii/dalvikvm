import os
import shutil
import subprocess
import sys
import tempfile
from pathlib import Path


def regenerate(fixtures_dir: Path, name: str, javac: Path, java: Path, d8: Path) -> str | None:
    source = fixtures_dir / f"{name}.java"
    with tempfile.TemporaryDirectory() as tmp:
        classes_dir = Path(tmp) / "classes"
        dex_dir = Path(tmp) / "dex"
        work_dir = Path(tmp) / "work"
        classes_dir.mkdir()
        dex_dir.mkdir()
        work_dir.mkdir()
        compiled = subprocess.run([str(javac), "-d", str(classes_dir), str(source)], capture_output=True, text=True)
        if compiled.returncode != 0:
            return f"javac failed:\n{compiled.stderr}"
        class_files = sorted(str(path) for path in classes_dir.rglob("*.class"))
        dexed = subprocess.run([str(d8), "--min-api", "21", "--output", str(dex_dir), *class_files], capture_output=True, text=True)
        if dexed.returncode != 0:
            return f"d8 failed:\n{dexed.stderr}"
        ran = subprocess.run([str(java), "-cp", str(classes_dir), name], capture_output=True, cwd=work_dir)
        if ran.returncode != 0:
            return f"java run failed with exit code {ran.returncode}:\n{ran.stderr.decode(errors='replace')}"
        shutil.copyfile(dex_dir / "classes.dex", fixtures_dir / f"{name}.dex")
        (fixtures_dir / f"{name}.expected").write_bytes(ran.stdout)
    return None


def main() -> int:
    jdk_home = Path(os.environ["JDK_HOME"])
    build_tools = Path(os.environ["ANDROID_BUILD_TOOLS"])
    fixtures_dir = Path(__file__).resolve().parent.parent / "tests" / "fixtures"
    names = [arg.removesuffix(".java") for arg in sys.argv[1:]] or sorted(path.stem for path in fixtures_dir.glob("*.java"))
    failures = {}
    for name in names:
        error = regenerate(fixtures_dir, name, jdk_home / "bin" / "javac", jdk_home / "bin" / "java", build_tools / "d8")
        print(f"{name}: {'FAIL' if error else 'OK'}")
        if error:
            failures[name] = error
    for name, error in failures.items():
        print(f"\n--- {name} ---\n{error}")
    print(f"\n{len(names) - len(failures)}/{len(names)} fixtures regenerated")
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(main())
