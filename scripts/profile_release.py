"""Measure production editions using fresh processes and separate shader caches."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

import profile_launcher as profile


def validate(report, edition, cycles, files=None, scale=None):
    if report["edition"] != edition:
        raise RuntimeError(f"Expected {edition}, got {report['edition']}")
    timings = report["timings_ms"]
    if (report["cycles"] != cycles or timings["FirstPresent"]["n"] != cycles
            or timings.get("Reopen", {}).get("n", 0) != cycles - 1):
        raise RuntimeError("Incorrect number of first presentations or reopens")
    if files is not None and report["index"].get("files") != files:
        raise RuntimeError(f"Expected {files} indexed files")
    if scale is not None and (len(report["scales"]) != 1
                              or abs(report["scales"][0] - scale) > 0.001):
        raise RuntimeError(f"Unexpected output scales {report['scales']}")
    trace = report["presentation"]
    if trace.get("incomplete_trace") or trace["submitted"] < cycles:
        raise RuntimeError("Incomplete submission trace")
    if trace["status"] == "enabled":
        total = sum(trace.get(k, 0) for k in ("displayed", "discarded", "unconfirmed"))
        if total != trace["submitted"] or trace.get("displayed", 0) < cycles:
            raise RuntimeError("Insufficient or inconsistent compositor feedback")


def experiment(binary, edition, display, folder, args):
    with binary.open("rb") as stream:
        digest = hashlib.file_digest(stream, "sha256").hexdigest()
    for label, prewarm, cycles, idle in [
            ("cold", "0", 1, 1), ("default", "1", args.cycles, args.idle_seconds)]:
        print(f"Measuring {edition} {label}", flush=True)
        with tempfile.TemporaryDirectory(prefix="hks-shaders-") as directory:
            overrides = {"MESA_SHADER_CACHE_DIR": directory, "__GL_SHADER_DISK_CACHE_PATH": directory,
                         "HKS_PERSIST_GPU": "1", "HKS_GPU_PREWARM": prewarm,
                         "HKS_PRESENTATION_FEEDBACK": "1"}
            report = profile.run(binary, display, cycles, idle, overrides=overrides)
        report.update(binary_sha256=digest, binary_bytes=binary.stat().st_size)
        path = folder / f"{edition}-{label}.json"
        with path.open("x") as stream:
            json.dump(report, stream, indent=2, allow_nan=False)
            stream.write("\n")
        profile.summarize(report)
        print(f"Binary bytes {report['binary_bytes']}   Report {path}", flush=True)
        validate(report, edition, cycles, args.expected_files, args.expected_scale)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--edition", choices=["full", "launcher", "both"], default="both")
    parser.add_argument("--binary", type=Path, help="existing binary, requires a single edition")
    parser.add_argument("--cycles", type=int, default=100)
    parser.add_argument("--idle-seconds", type=int, default=20)
    parser.add_argument("--output", type=Path, help="new directory for all JSON reports")
    parser.add_argument("--expected-files", type=int)
    parser.add_argument("--expected-scale", type=float)
    args = parser.parse_args()
    if args.binary and args.edition == "both":
        parser.error("--binary requires --edition full or --edition launcher")
    if not 2 <= args.cycles <= 1000 or not 1 <= args.idle_seconds <= 3600:
        parser.error("Use 2–1000 cycles and 1–3600 idle seconds")
    display = profile.display_path(os.environ)
    folder = args.output or Path(tempfile.mkdtemp(prefix="hks-release-", dir="/tmp"))
    if args.output:
        folder.mkdir(mode=0o700, parents=True)
    print(f"Reports in {folder}", flush=True)
    editions = ("full", "launcher") if args.edition == "both" else (args.edition,)
    for edition in editions:
        binary = args.binary.resolve() if args.binary else profile.build(edition == "launcher")
        experiment(binary, edition, display, folder, args)


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f"Release check failed. {error}")
