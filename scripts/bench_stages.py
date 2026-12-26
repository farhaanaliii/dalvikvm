#!/usr/bin/env python3
"""Time the ECJ, D8 and apksigner sign stages separately, never totalled.

Single-binary mode, one dalvikvm measured on its own:

    DALVIKVM_BIN=target/release/dalvikvm \
    BENCH_WORKLOAD="app build, same input tree" \
    BENCH_RUNS=2 \
    BENCH_ECJ_CMD="{dalvikvm} -cp ecj.dex org.eclipse.jdt.internal.compiler.batch.Main ..." \
    BENCH_D8_CMD="{dalvikvm} -cp d8.dex com.android.tools.r8.D8 ..." \
    BENCH_SIGN_CMD="{dalvikvm} -cp apksigner.dex com.android.apksigner.ApkSignerTool sign ..." \
    python3 scripts/bench_stages.py

A/B mode, two dalvikvm binaries measured against each other on the
same workload. The binary paths are arguments; no candidate or ref
name is hard-coded here, so the same harness measures any pair:

    BENCH_WORKLOAD="app build, same input tree" \
    BENCH_RUNS=5 \
    BENCH_ECJ_CMD="{dalvikvm} -cp ecj.dex org.eclipse.jdt.internal.compiler.batch.Main ..." \
    BENCH_D8_CMD="{dalvikvm} -cp d8.dex com.android.tools.r8.D8 ..." \
    BENCH_SIGN_CMD="{dalvikvm} -cp apksigner.dex com.android.apksigner.ApkSignerTool sign ..." \
    python3 scripts/bench_stages.py --a path/to/dalvikvm-a --b path/to/dalvikvm-b

A/B probes, each reported on its own, never totalled:
- startup: process start to exit on "{binary} --version". Only the
  exit status is checked; the version text itself may differ between
  the two binaries, so it is not compared.
- load: the BENCH_LOAD_CMD template, same {dalvikvm} placeholder
  rule as the stages. Load is optional by design: when BENCH_LOAD_CMD
  is not set the report says load was not run, and no substitute
  probe is invented. When it is set, a missing placeholder fails
  before anything is timed, exactly like a stage command.
- ECJ compile, D8 dex, apksigner sign: the BENCH_ECJ_CMD,
  BENCH_D8_CMD and BENCH_SIGN_CMD templates.

A stage or load template may also contain an {output} placeholder.
The harness replaces it with a fresh per-run path; the command must
write its artefact there, as a file or as a directory tree. A/B
outputs are then compared byte for byte: stdout, stderr, and the
{output} artefact when the placeholder is used. A mismatch fails
the run. Without {output} only stdout and stderr are compared, so a
command that writes its artefact to a fixed path must use {output}
for the artefact itself to be checked. Commands must be
deterministic for this to pass; a command that prints timings or
per-run paths into stdout will mismatch by design.

Rules, from .rules performance work:
- Every input comes from the environment or the --a/--b arguments,
  with no defaults. A missing variable, a missing binary, or a
  command without the {dalvikvm} placeholder fails visibly before
  anything is timed. BENCH_RUNS is required and has no default; in
  A/B mode it is the number of pairs per probe.
- A/B runs warm up once per side per probe, then run interleaved
  pairs with alternating order (A,B then B,A) so neither side always
  runs first on a warming or cooling machine. Every raw pair is
  printed per probe, with medians, min-max spread, and how many
  pairs B won. A loss is flagged when B's median is slower than A's
  median and B won fewer than half the pairs. There is deliberately
  no combined total: a stage that regresses must not hide inside a
  total another stage improved.
- Numbers are only what was measured here. The header labels the
  workload, the binaries, the machine, the date, and the run count
  so a result can only be compared against the same test. A command
  that exits non-zero fails the whole run and no timing is reported
  for it.
- Benchmark artefacts stay out of the repository. This script prints
  to stdout only; {output} artefacts live in a temporary directory
  that is deleted when the run ends.
"""

import hashlib
import os
import platform
import shlex
import statistics
import subprocess
import sys
import tempfile
import time
from datetime import date
from pathlib import Path

STAGES = (("ECJ compile", "BENCH_ECJ_CMD"), ("D8 dex", "BENCH_D8_CMD"), ("apksigner sign", "BENCH_SIGN_CMD"))


def require_env(name: str) -> str:
    value = os.environ.get(name, "").strip()

    if not value:
        sys.exit(f"bench_stages: {name} is not set, no default is assumed")

    return value


def require_runs() -> int:
    runs_text = require_env("BENCH_RUNS")

    if not runs_text.isdigit() or int(runs_text) < 1:
        sys.exit(f"bench_stages: BENCH_RUNS must be a positive integer, got {runs_text!r}")

    return int(runs_text)


def require_binary(label: str, path: Path) -> Path:
    if not path.is_file() or not os.access(path, os.X_OK):
        sys.exit(f"bench_stages: {label} {path} is not an executable file")

    return path


def template(env_name: str) -> str:
    text = require_env(env_name)

    if "{dalvikvm}" not in text:
        sys.exit(f"bench_stages: {env_name} must contain the {{dalvikvm}} placeholder so the measured binary is explicit")

    return text


def command_from(text: str, dalvikvm: Path, output: Path) -> list[str]:
    return shlex.split(text.replace("{dalvikvm}", str(dalvikvm)).replace("{output}", str(output)))


def run_timed(command: list[str]) -> tuple[float, subprocess.CompletedProcess]:
    started = time.perf_counter()
    completed = subprocess.run(command, capture_output=True)
    elapsed = time.perf_counter() - started

    return elapsed, completed


def fail_run(name: str, label: str, completed: subprocess.CompletedProcess) -> int:
    print(f"{name} {label}: FAILED exit {completed.returncode}, no timing reported", file=sys.stderr)
    print(completed.stderr.decode(errors="replace")[-2000:], file=sys.stderr)

    return 1


def output_digest(completed: subprocess.CompletedProcess, output: Path, uses_output: bool) -> str:
    digest = hashlib.sha256()
    digest.update(completed.stdout)
    digest.update(b"\0")
    digest.update(completed.stderr)

    if uses_output:
        if output.is_file():
            digest.update(b"\0")
            digest.update(output.read_bytes())
        elif output.is_dir():
            for path in sorted(p for p in output.rglob("*") if p.is_file()):
                digest.update(b"\0")
                digest.update(str(path.relative_to(output)).encode())
                digest.update(b"\0")
                digest.update(path.read_bytes())
        else:
            sys.exit(f"bench_stages: command declared {{output}} but produced nothing at {output}")

    return digest.hexdigest()


def header(workload: str, runs: int, mode: str) -> None:
    print(f"workload: {workload}")
    print(f"machine: {platform.system()} {platform.machine()}, {platform.node()}")
    print(f"date: {date.today().isoformat()}, {mode}: {runs}, interleaved, sequential")
    print("runtime: dalvikvm interpreter, no JIT; compare only against the same test, same machine, same profile")


def single_main() -> int:
    dalvikvm = require_binary("DALVIKVM_BIN", Path(require_env("DALVIKVM_BIN")))
    workload = require_env("BENCH_WORKLOAD")
    runs = require_runs()
    commands = [(name, template(env_name)) for name, env_name in STAGES]
    timings: dict[str, list[float]] = {name: [] for name, _ in commands}

    print(f"binary: {dalvikvm}")
    header(workload, runs, "runs per stage")

    for run in range(1, runs + 1):
        for name, text in commands:
            with tempfile.TemporaryDirectory(prefix="bench-stages-") as tmp:
                elapsed, completed = run_timed(command_from(text, dalvikvm, Path(tmp) / "output"))

            if completed.returncode != 0:
                return fail_run(name, f"run {run}", completed)

            timings[name].append(elapsed)
            print(f"{name} run {run}: {elapsed:.3f}s")

    print("\nper-stage medians, reported separately, never totalled:")

    for name, _ in commands:
        print(f"{name}: median {statistics.median(timings[name]):.3f}s over {runs} run(s)")

    return 0


class Probe:
    def __init__(self, name: str, text: str | None, compare_output: bool):
        self.name = name
        self.text = text
        self.compare_output = compare_output
        self.uses_output = text is not None and "{output}" in text

    def command(self, dalvikvm: Path, output: Path) -> list[str]:
        if self.text is None:
            return [str(dalvikvm), "--version"]

        return command_from(self.text, dalvikvm, output)


def probe_run(probe: Probe, side: str, dalvikvm: Path, label: str) -> tuple[float, str] | int:
    with tempfile.TemporaryDirectory(prefix="bench-stages-") as tmp:
        output = Path(tmp) / "output"
        elapsed, completed = run_timed(probe.command(dalvikvm, output))

        if completed.returncode != 0:
            return fail_run(probe.name, f"{side} {label}", completed)

        digest = output_digest(completed, output, probe.uses_output) if probe.compare_output else ""

    return elapsed, digest


def probe_ab(probe: Probe, binaries: dict[str, Path], runs: int) -> int:
    digests: dict[str, str] = {}

    for side in ("A", "B"):
        result = probe_run(probe, side, binaries[side], "warmup")

        if isinstance(result, int):
            return result

        digests[side] = result[1]

    if probe.compare_output and digests["A"] != digests["B"]:
        print(f"{probe.name} warmup: FAILED A/B outputs do not match, no timing reported", file=sys.stderr)
        return 1

    times: dict[str, list[float]] = {"A": [], "B": []}
    matched = "outputs matched" if probe.compare_output else "exit status only, output not compared"

    for pair in range(1, runs + 1):
        order = ("A", "B") if pair % 2 == 1 else ("B", "A")
        pair_times: dict[str, float] = {}
        pair_digests: dict[str, str] = {}

        for side in order:
            result = probe_run(probe, side, binaries[side], f"pair {pair}")

            if isinstance(result, int):
                return result

            pair_times[side], pair_digests[side] = result

        if probe.compare_output and pair_digests["A"] != pair_digests["B"]:
            print(f"{probe.name} pair {pair}: FAILED A/B outputs do not match, no timing reported", file=sys.stderr)
            return 1

        for side in ("A", "B"):
            times[side].append(pair_times[side])

        print(f"{probe.name} pair {pair}: A {pair_times['A']:.3f}s B {pair_times['B']:.3f}s order {','.join(order)} {matched}")

    median_a = statistics.median(times["A"])
    median_b = statistics.median(times["B"])
    wins_b = sum(1 for a, b in zip(times["A"], times["B"]) if b < a)
    loss = median_b > median_a and wins_b * 2 < runs

    print(f"{probe.name}: A median {median_a:.3f}s spread {min(times['A']):.3f}-{max(times['A']):.3f}s")
    print(f"{probe.name}: B median {median_b:.3f}s spread {min(times['B']):.3f}-{max(times['B']):.3f}s")
    print(f"{probe.name}: B wins {wins_b}/{runs} pairs, {matched}, loss flagged: {'yes' if loss else 'no'}")

    return 0


def ab_main(path_a: Path, path_b: Path) -> int:
    binaries = {"A": require_binary("--a", path_a), "B": require_binary("--b", path_b)}
    workload = require_env("BENCH_WORKLOAD")
    runs = require_runs()
    stage_texts = [(name, template(env_name)) for name, env_name in STAGES]

    if "BENCH_LOAD_CMD" in os.environ:
        load_text = template("BENCH_LOAD_CMD")
    else:
        load_text = None

    probes = [Probe("startup", None, compare_output=False)]

    if load_text is not None:
        probes.append(Probe("load", load_text, compare_output=True))

    probes.extend(Probe(name, text, compare_output=True) for name, text in stage_texts)

    print(f"binary A: {binaries['A']}")
    print(f"binary B: {binaries['B']}")
    header(workload, runs, "pairs per probe, 1 warmup per side per probe")

    if load_text is None:
        print("load: not run, BENCH_LOAD_CMD is not set")

    for probe in probes:
        result = probe_ab(probe, binaries, runs)

        if result != 0:
            return result

    print("\nper-probe results above are reported separately, never totalled")

    return 0


def main(argv: list[str]) -> int:
    if not argv:
        return single_main()

    paths: dict[str, Path] = {}
    index = 0

    while index < len(argv):
        flag = argv[index]

        if flag not in ("--a", "--b") or flag in paths or index + 1 >= len(argv):
            sys.exit("bench_stages: usage is bench_stages.py [--a PATH --b PATH]")

        paths[flag] = Path(argv[index + 1])
        index += 2

    if set(paths) != {"--a", "--b"}:
        sys.exit("bench_stages: A/B mode needs both --a PATH and --b PATH")

    return ab_main(paths["--a"], paths["--b"])


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
