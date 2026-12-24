"""Runs the tests of the BOSL2 library with this engine.

    git clone --depth 1 https://github.com/BelfrySCAD/BOSL2 target/BOSL2
    python tests/bosl2.py target/BOSL2 target/release/makerworkbox-scad.exe
"""

import concurrent.futures
import pathlib
import subprocess
import sys
import tempfile
import tomllib

library, engine = (pathlib.Path(argument).resolve() for argument in sys.argv[1:3])


def run(job):
    file, index, test = job
    # The scripts refer to the library by paths relative to their own folder.
    script = work / f"{file.stem}_{index}.scad"
    script.write_text(test["script"], encoding="utf-8")
    output = script.with_suffix(".echo")
    try:
        done = subprocess.run([engine, "-o", output, script], capture_output=True, text=True, encoding="utf-8", timeout=120)
    except subprocess.TimeoutExpired:
        return f"{file.stem} {test['name']}: timed out"
    log = done.stderr + (output.read_text(encoding="utf-8") if output.exists() else "")
    succeeded = done.returncode == 0 and "ERROR:" not in log
    if succeeded != test.get("expect_success", True):
        return f"{file.stem} {test['name']}: {log[:400]}"
    if test.get("assert_no_warnings") and "WARNING:" in log:
        return f"{file.stem} {test['name']}: unexpected warning: {log[:400]}"
    return None


jobs = [
    (file, index, test)
    for file in sorted((library / "tests").glob("*.scadtest"))
    for index, test in enumerate(tomllib.loads(file.read_text(encoding="utf-8")).get("test", []))
]
with tempfile.TemporaryDirectory(dir=library) as folder, concurrent.futures.ThreadPoolExecutor() as pool:
    work = pathlib.Path(folder)
    problems = [problem for problem in pool.map(run, jobs) if problem]
print(*problems, f"{len(jobs) - len(problems)} of {len(jobs)} passed", sep="\n")
sys.exit(bool(problems))
