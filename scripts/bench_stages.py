#!/usr/bin/env python3
"""Time the ECJ, D8 and apksigner sign stages separately, never totalled.

Each stage is a full command supplied by the operator, run under the
dalvikvm binary being measured, for example:

    DALVIKVM_BIN=target/release/dalvikvm \
    BENCH_WORKLOAD="app build, same input tree" \
    BENCH_RUNS=2 \
    BENCH_ECJ_CMD="{dalvikvm} -cp ecj.dex org.eclipse.jdt.internal.compiler.batch.Main ..." \
    BENCH_D8_CMD="{dalvikvm} -cp d8.dex com.android.tools.r8.D8 ..." \
    BENCH_SIGN_CMD="{dalvikvm} -cp apksigner.dex com.android.apksigner.ApkSignerTool sign ..." \
    python3 scripts/bench_stages.py

Rules, from .rules performance work:
- Every input comes from the environment, with no defaults. A missing
  variable, a missing binary, or a stage command without the
  {dalvikvm} placeholder fails visibly before anything is timed.
- Stages run interleaved, one stage at a time, sequentially on this
  machine. Each stage is reported on its own line with every run and
  the median. There is deliberately no combined total: a stage that
  regresses must not hide inside a total another stage improved.
- Numbers are only what was measured here. The header labels the
  workload, the binary, the machine, the date, and the run count so a
  result can only be compared against the same test. A stage that
  exits non-zero fails the whole run and no timing is reported for it.
- Benchmark artefacts stay out of the repository. This script prints
  to stdout only and writes nothing.
"""

import os
import platform
import shlex
import statistics
import subprocess
import sys
import time
from datetime import date
from pathlib import Path

STAGES = (("ECJ compile", "BENCH_ECJ_CMD"), ("D8 dex", "BENCH_D8_CMD"), ("apksigner sign", "BENCH_SIGN_CMD"))


def require_env(name: str) -> str:
    value = os.environ.get(name, "").strip()

    if not value:
        sys.exit(f"bench_stages: {name} is not set, no default is assumed")

    return value


def stage_command(name: str, env_name: str, dalvikvm: Path) -> list[str]:
    template = require_env(env_name)

    if "{dalvikvm}" not in template:
        sys.exit(f"bench_stages: {env_name} must contain the {{dalvikvm}} placeholder so the measured binary is explicit")

    return shlex.split(template.replace("{dalvikvm}", str(dalvikvm)))


def main() -> int:
    dalvikvm = Path(require_env("DALVIKVM_BIN"))

    if not dalvikvm.is_file() or not os.access(dalvikvm, os.X_OK):
        sys.exit(f"bench_stages: DALVIKVM_BIN {dalvikvm} is not an executable file")

    workload = require_env("BENCH_WORKLOAD")
    runs_text = require_env("BENCH_RUNS")

    if not runs_text.isdigit() or int(runs_text) < 1:
        sys.exit(f"bench_stages: BENCH_RUNS must be a positive integer, got {runs_text!r}")

    runs = int(runs_text)
    commands = [(name, stage_command(name, env_name, dalvikvm)) for name, env_name in STAGES]
    timings: dict[str, list[float]] = {name: [] for name, _ in commands}

    print(f"workload: {workload}")
    print(f"binary: {dalvikvm}")
    print(f"machine: {platform.system()} {platform.machine()}, {platform.node()}")
    print(f"date: {date.today().isoformat()}, runs per stage: {runs}, interleaved, sequential")
    print("runtime: dalvikvm interpreter, no JIT; compare only against the same test, same machine, same profile")

    for run in range(1, runs + 1):
        for name, command in commands:
            started = time.perf_counter()
            completed = subprocess.run(command, capture_output=True, text=True)
            elapsed = time.perf_counter() - started

            if completed.returncode != 0:
                print(f"{name} run {run}: FAILED exit {completed.returncode}, no timing reported", file=sys.stderr)
                print(completed.stderr[-2000:], file=sys.stderr)
                return 1

            timings[name].append(elapsed)
            print(f"{name} run {run}: {elapsed:.3f}s")

    print("\nper-stage medians, reported separately, never totalled:")

    for name, _ in commands:
        print(f"{name}: median {statistics.median(timings[name]):.3f}s over {runs} run(s)")

    return 0


if __name__ == "__main__":
    sys.exit(main())
