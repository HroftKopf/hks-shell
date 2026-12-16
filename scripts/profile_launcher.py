"""Profile one isolated hks-shell daemon on a Linux Wayland desktop."""

import argparse
import collections
import json
import math
import os
from pathlib import Path
import queue
import re
import socket
import statistics
import subprocess
import sys
import tempfile
import threading
import time
import xml.etree.ElementTree as ET


ROOT = Path(__file__).resolve().parents[1]


def build(launcher_only):
    cmd = ["cargo", "build", "--release", "--locked", "--bin", "hks-shell",
           "--message-format=json-render-diagnostics"]
    if launcher_only:
        cmd.extend(["--no-default-features", "--features", "launcher-only"])
    output = subprocess.check_output(cmd, cwd=ROOT, text=True)
    for line in output.splitlines():
        item = json.loads(line)
        if item.get("executable") and item["target"]["name"] == "hks-shell":
            return Path(item["executable"])
    raise RuntimeError("Cargo did not report a launcher binary")


def display_path(env):
    display = Path(env.get("WAYLAND_DISPLAY", "wayland-0"))
    if not display.is_absolute():
        runtime = env.get("XDG_RUNTIME_DIR", "")
        if not Path(runtime).is_absolute():
            raise RuntimeError("Run from the target Wayland session (missing XDG_RUNTIME_DIR)")
        display = Path(runtime) / display
    if not display.is_socket():
        raise RuntimeError("Wayland display not found. Run from a terminal inside the desktop.")
    return display


def profile_env(display, runtime):
    # Resolve the original display before isolating the daemon socket.
    env = dict(os.environ, XDG_RUNTIME_DIR=str(runtime), WAYLAND_DISPLAY=str(display),
               HKS_PROFILE_SESSION="1", HKS_PROFILE="1", HKS_GPU_PROFILE="1",
               HKS_MEMORY_PROFILE="1")
    env.pop("WAYLAND_SOCKET", None)
    return env


def cpu_ticks(stat):
    # comm is parenthesized and can contain whitespace and closing parentheses.
    fields = stat.rsplit(")", 1)[1].split()
    return int(fields[11]) + int(fields[12])


def idle_cpu(proc, seconds):
    stat = proc / "stat"
    hz = os.sysconf("SC_CLK_TCK")
    ticks = cpu_ticks(stat.read_text())
    start = time.monotonic()
    time.sleep(seconds)
    used = cpu_ticks(stat.read_text()) - ticks
    elapsed = time.monotonic() - start
    step = 100 / (hz * elapsed)
    return {"seconds": round(elapsed, 3), "cpu_percent": round(used * step, 4),
            "tick_percent": round(step, 4)}


def nvidia_mib(xml, pid):
    # The compute-only query misses Vulkan graphics clients. Count only this PID.
    values = []
    for process in ET.fromstring(xml).iter("process_info"):
        if process.findtext("pid", "").strip() == str(pid):
            value = re.fullmatch(r"([0-9]+)\s*MiB", process.findtext("used_memory", "").strip())
            if not value:
                return None
            values.append(int(value[1]))
    return sum(values) if values else None


def vram(pid):
    try:
        data = subprocess.check_output(["nvidia-smi", "-q", "-x"], timeout=4,
                                       stderr=subprocess.DEVNULL)
        return nvidia_mib(data, pid)
    except (OSError, subprocess.SubprocessError, ET.ParseError):
        return None


def memory(proc, phase, cycle):
    lines = (proc / "smaps_rollup").read_text().splitlines()
    kb = {line.split(":")[0]: int(line.split()[1]) for line in lines if line.endswith(" kB")}
    row = {"phase": phase, "cycle": cycle, "pss_mib": round(kb["Pss"] / 1024, 3),
           "rss_mib": round(kb["Rss"] / 1024, 3),
           "fds": len(list((proc / "fd").iterdir())), "gpu_mib": vram(proc.name)}
    for key in ("Pss_Anon", "Pss_File", "Pss_Shmem"):
        if key in kb:
            row[key.lower() + "_mib"] = round(kb[key] / 1024, 3)
    return row


def idle_mappings(proc):
    """Approximate PSS by mapping. Keep only fixed labels, never local paths."""
    totals = collections.Counter()
    group = "other"
    try:
        executable = os.readlink(proc / "exe")
        with (proc / "smaps").open(errors="replace") as stream:
            for line in stream:
                if line.startswith("Pss:"):
                    totals[group] += int(line.split()[1])
                elif re.match(r"^[0-9a-f]+-[0-9a-f]+ ", line):
                    fields = line.rstrip().split(None, 5)
                    path = fields[5] if len(fields) == 6 else ""
                    name = os.path.basename(path).lower()
                    if path == executable:
                        group = "executable"
                    elif path == "[heap]":
                        group = "heap"
                    elif not path or path.startswith("[anon:"):
                        group = "anonymous"
                    elif path.startswith(("/dev/nvidia", "/dev/dri/")):
                        group = "graphics_device"
                    elif path.startswith("/memfd:"):
                        group = "memfd"
                    elif name.endswith((".ttf", ".ttc", ".otf")):
                        group = "fonts"
                    elif ".so" in name:
                        graphics = ("nvidia", "vulkan", "libegl", "libgl", "libdrm", "mesa", "_dri.")
                        group = "graphics_libs" if any(tag in name for tag in graphics) else "other_libs"
                    else:
                        group = "other"
    except OSError:
        return None
    return {key: round(value / 1024, 3) for key, value in totals.items()} or None


def checkout_revision():
    try:
        return subprocess.check_output(
            ["git", "rev-parse", "--short=12", "HEAD"], cwd=ROOT, text=True,
            stderr=subprocess.DEVNULL, timeout=3).strip()
    except (OSError, subprocess.SubprocessError):
        return None


def distribution(values):
    ordered = sorted(values)
    n = len(ordered)
    return {"n": n, "median": round(statistics.median(ordered), 4),
            "p95": round(ordered[math.ceil(0.95 * n) - 1], 4),
            "p99": round(ordered[math.ceil(0.99 * n) - 1], 4),
            "max": round(ordered[-1], 4)}


class Presentation:
    """Join asynchronous Wayland feedback to the exact client submission."""
    def __init__(self):
        self.status = "unavailable"
        self.cycle = 1
        self.labels = []
        self.feedback = {}
        self.complete = True

    def phases(self, start, phases):
        if start != len(self.labels):
            self.complete = False
        self.labels.extend((self.cycle, phase) for phase in phases)

    def report(self, samples):
        present = samples.get("Present", [])
        prepare = samples.get("Prepare", [])
        result = {"status": self.status, "submitted": len(present),
                  "present_over_16ms": sum(t > 16 for t in present),
                  "present_over_33ms": sum(t > 33 for t in present)}
        if not present or not self.labels:
            return result
        if not self.complete or len(self.labels) != len(present) or len(prepare) != len(present):
            # A capped trace must never silently shift frame associations.
            result["incomplete_trace"] = True
            return result

        intervals = {}
        following = {}
        previous = None
        shown = discarded = 0
        refresh_ms = []
        for i, label in enumerate(self.labels):
            if i not in self.feedback:
                previous = None  # No inference across missing notifications.
                continue
            stamp, refresh = self.feedback[i]
            if stamp < 0:
                discarded += 1
                continue
            shown += 1
            if refresh:
                refresh_ms.append(refresh / 1e6)
            # Ignore deliberate pauses between toggles and steady caret updates.
            if previous is not None and label == self.labels[previous] and label[1] != "steady":
                delta = stamp - self.feedback[previous][0]
                if delta > 0:
                    intervals[i] = delta / 1e6
                    following[previous] = delta / 1e6
            previous = i

        def describe(i):
            cycle, phase = self.labels[i]
            frame = {"cycle": cycle, "phase": phase, "submission": i + 1,
                     "prepare_ms": round(prepare[i], 4), "present_ms": round(present[i], 4)}
            if i in self.feedback:
                frame["displayed"] = self.feedback[i][0] >= 0
            if i in intervals:
                frame["display_interval_before_ms"] = round(intervals[i], 4)
            if i in following:
                frame["display_interval_after_ms"] = round(following[i], 4)
            return frame

        result["longest_present"] = describe(max(range(len(present)), key=present.__getitem__))
        if self.status == "enabled":
            result.update(displayed=shown, discarded=discarded, unconfirmed=len(present)-shown-discarded)
        if refresh_ms:
            result["reported_refresh_ms"] = round(statistics.median(refresh_ms), 4)
        if intervals:
            result["display_intervals_ms"] = distribution(intervals.values())
            # Compare intervals with their own advertised period. Do not infer
            # missed refreshes when the compositor reports no fixed period.
            comparable = [dt / (self.feedback[i][1] / 1e6)
                          for i, dt in intervals.items() if self.feedback[i][1] > 0]
            if comparable:
                result["intervals_with_refresh"] = len(comparable)
                result["over_1_5_refresh_periods"] = sum(ratio > 1.5 for ratio in comparable)
            result["display_over_16ms"] = sum(t > 16 for t in intervals.values())
            result["display_over_33ms"] = sum(t > 33 for t in intervals.values())
            result["longest_display_interval"] = describe(max(intervals, key=intervals.get))
        return result


class Events:
    """Drain stderr continuously. Retain numeric metrics, never the full log."""

    def __init__(self, stream):
        self.lines = queue.Queue()
        self.samples = collections.defaultdict(list)
        self.presentation = Presentation()
        self.surface_events = collections.Counter()
        self.setup_parts_ms = {}
        self.outdated_before_present = False
        self.first_cycle_ms = None
        self.index = {}
        self.icons = {}
        self.scales = set()
        self.reused = 0
        self.ready = False
        self.tail = collections.deque(maxlen=6)
        threading.Thread(target=self.read, args=(stream,), daemon=True).start()

    def read(self, stream):
        for line in stream:
            self.lines.put(line.strip())
        self.lines.put(None)

    def parse(self, line):
        if line.startswith("[profile] samples "):
            _, _, stage, raw = line.split(" ", 3)
            self.samples[stage].extend(json.loads(raw))
        elif line.startswith("[profile] presentation="):
            self.presentation.status = line.split("=")[1]
        elif line.startswith("[profile] phases "):
            _, _, start, raw = line.split(" ", 3)
            self.presentation.phases(int(start), json.loads(raw))
        elif line.startswith("[profile] feedback "):
            for i, stamp, refresh in json.loads(line.split(" ", 2)[2]):
                self.presentation.feedback[i] = (stamp, refresh)
        elif line.startswith("[profile] surface "):
            counts = counters(line)
            self.surface_events.update(counts)
            if counts.get("outdated_before_first_present"):
                self.outdated_before_present = True
        elif line.startswith("[profile] index_ms="):
            self.setup_parts_ms["index"] = float(line.split("=")[1])
        elif line.startswith("[gpu-lifetime] startup prewarm in "):
            self.setup_parts_ms["prewarm"] = float(line.split()[4])
        elif line.startswith("[memory] file-index "):
            self.index = counters(line)
        elif line.startswith("[memory] hidden icons "):
            self.icons = counters(line)
        elif line.startswith("[gpu-lifetime] reused renderer"):
            self.reused += 1
        elif line == "[profile] ready":
            self.samples.clear()  # Discard offscreen warmup spans.
            self.surface_events.clear()
            self.outdated_before_present = False
            self.ready = True
        elif line.startswith("[profile] visible scale="):
            self.scales.add(float(line.split("=")[1]))
            return "visible"
        elif line == "[profile] hidden":
            self.presentation.cycle += 1
            if self.first_cycle_ms is None:
                # Take the first instance of each stage, never a later cycle's maximum.
                stages = ("Configure", "Refresh", "Layout", "Swapchain", "Acquire", "Prepare", "Present")
                self.first_cycle_ms = {k: round(self.samples[k][0], 4)
                                       for k in stages if self.samples.get(k)}
            opens = self.samples.get("FirstPresent", [])
            if len(opens) > 1:
                group = "ReopenWithOutdated" if self.outdated_before_present else "ReopenNoOutdated"
                self.samples[group].append(opens[-1])
            self.outdated_before_present = False
            return "hidden"
        elif line and not line.startswith(("[perf]", "[memory]", "[gpu]")):
            self.tail.append(line[:240])
        return None

    def wait(self, expected, timeout=15):
        deadline = time.monotonic() + timeout
        while True:
            try:
                line = self.lines.get(timeout=max(0, deadline - time.monotonic()))
            except queue.Empty:
                raise RuntimeError(f"Timed out waiting for {expected}. " + "\n".join(self.tail)) from None
            if line is None:
                raise RuntimeError(f"Launcher exited before {expected}. " + "\n".join(self.tail))
            event = self.parse(line)
            if expected == "ready" and self.ready and self.index:
                return
            if event:
                if event != expected:
                    context = "\n".join(self.tail)
                    raise RuntimeError(
                        f"Expected {expected}, got {event}; "
                        f"hidden events={self.presentation.cycle - 1}, "
                        f"first presents={len(self.samples['FirstPresent'])}.\n{context}"
                    )
                return


def counters(line):
    return {key: int(value) for key, value in re.findall(r"(\w+)=(\d+)", line)}


def toggle(path):
    with socket.socket(socket.AF_UNIX) as sock:
        sock.settimeout(3)
        sock.connect(str(path))
        sock.sendall(b"toggle\n")


def measure(child, path, cycles, idle_seconds, started):
    events = Events(child.stderr)
    events.wait("ready", timeout=120)
    setup_ms = (time.monotonic() - started) * 1000
    proc = Path("/proc") / str(child.pid)
    samples = [memory(proc, "startup", 0)]
    checkpoints = {1, 10, cycles // 4, cycles // 2, cycles * 3 // 4, cycles}
    # Count process CPU only across the active part of each cycle, excluding
    # the scripted pauses and idle memory reads between toggles.
    tick_hz = os.sysconf("SC_CLK_TCK")
    active_ticks = 0
    active_seconds = 0.0
    for i in range(1, cycles + 1):
        tick_start = cpu_ticks((proc / "stat").read_text())
        cycle_start = time.monotonic()
        try:
            toggle(path)
            events.wait("visible")
            if i == 1:
                samples.append(memory(proc, "visible", i))
            toggle(path)
            events.wait("hidden")
        except (OSError, RuntimeError) as error:
            raise RuntimeError(f"Cycle {i}/{cycles}: {error}") from error
        active_seconds += time.monotonic() - cycle_start
        active_ticks += cpu_ticks((proc / "stat").read_text()) - tick_start
        if len(events.samples["FirstPresent"]) != i:
            raise RuntimeError(f"Missing or duplicate first presentation on cycle {i}")
        if i in checkpoints:
            # Give the parked renderer a maintenance tick to retire submitted work.
            time.sleep(1.05)
            samples.append(memory(proc, "hidden", i))
            print(f"Closed {i}/{cycles}   PSS {samples[-1]['pss_mib']:.2f} MiB",
                  file=sys.stderr, flush=True)
        else:
            time.sleep(0.1)
    idle = idle_cpu(proc, idle_seconds)
    samples.append(memory(proc, "idle", cycles))
    if child.poll() is not None:
        raise RuntimeError("Launcher exited during idle measurement")
    # Include the last asynchronous timestamp reports without waking the daemon.
    while not events.lines.empty():
        line = events.lines.get_nowait()
        if line is None or events.parse(line):
            raise RuntimeError("Unexpected change in launcher state while idle")
    first = events.samples["FirstPresent"]
    if len(first) > 1:
        events.samples["Reopen"] = first[1:]
    active = {"seconds": round(active_seconds, 3),
              "cpu_percent": round(100 * active_ticks / (tick_hz * active_seconds), 4),
              "cpu_ms_per_cycle": round(1000 * active_ticks / (tick_hz * cycles), 4)}
    return {"cycles": cycles, "scales": sorted(events.scales), "idle": idle, "active": active,
            "memory": samples,
            "setup_ms": round(setup_ms, 3), "setup_parts_ms": events.setup_parts_ms,
            "idle_pss_by_mapping_mib": idle_mappings(proc),
            "first_open_ms": round(first[0], 4), "renderer_reuses": events.reused,
            "presentation": events.presentation.report(events.samples),
            "first_cycle_ms": events.first_cycle_ms, "surface_events": dict(events.surface_events),
            "timings_ms": {k: distribution(v) for k, v in events.samples.items() if v},
            "index": events.index, "icons": events.icons}


def run(binary, display, cycles, idle_seconds, *, overrides=None):
    edition = subprocess.check_output([binary, "--edition"], text=True, timeout=5).strip()
    if edition not in {"full", "launcher"}:
        raise RuntimeError("Unexpected --edition response")
    with tempfile.TemporaryDirectory(prefix="hks-profile-", dir="/tmp") as directory:
        runtime = Path(directory)
        env = profile_env(display, runtime)
        if overrides:
            env.update(overrides)
        started = time.monotonic()
        with subprocess.Popen([binary, "--daemon"], env=env, stdin=subprocess.DEVNULL,
                              stdout=subprocess.DEVNULL, stderr=subprocess.PIPE,
                              text=True, errors="replace") as child:
            try:
                result = measure(child, runtime / "hks-shell.sock", cycles, idle_seconds, started)
            finally:
                # The desktop's own daemon and socket are never targeted.
                child.terminate()
                try:
                    child.wait(timeout=5)
                except subprocess.TimeoutExpired:
                    child.kill()
                    child.wait()
    result["edition"] = edition
    result["checkout_revision"] = checkout_revision()
    result["settings"] = {key: env.get(key) for key in
                          ("HKS_FIXED_CANVAS", "HKS_FRAME_CALLBACKS", "HKS_PERSIST_GPU",
                           "HKS_GPU_PREWARM", "HKS_LOW_MEMORY", "WGPU_BACKEND",
                           "HKS_PRESENTATION_FEEDBACK")}
    return result


def summarize(report):
    print("Profiler checkout", report["checkout_revision"] or "unknown")
    print(f"Edition {report['edition']}   Scale {report['scales']}   "
          f"Renderer reused {report['renderer_reuses']}/{report['cycles']}")
    idle = report["idle"]
    print(f"Idle CPU {idle['cpu_percent']:.3f}%   One tick {idle['tick_percent']:.3f}%")
    print("Open/close CPU", report["active"])
    print("Phase       Cycle     PSS MiB     RSS MiB     GPU MiB      FDs")
    for row in report["memory"]:
        gpu = row["gpu_mib"] if row["gpu_mib"] is not None else "n/a"
        print(f"{row['phase']:<11} {row['cycle']:>5} {row['pss_mib']:11.2f}"
              f" {row['rss_mib']:11.2f} {gpu:>11} {row['fds']:8}")
    print(f"Daemon setup including indexing {report['setup_ms']:.3f} ms")
    print("Setup stages (ms, overlapping)", report["setup_parts_ms"])
    print("Idle PSS by mapping (MiB)", report["idle_pss_by_mapping_mib"])
    index = report["index"]
    size = sum(value for key, value in index.items() if key.endswith("_bytes"))
    print(f"Index {index.get('files', 0)} files  {size / 2**20:.2f} MiB estimated")
    print(f"First open to client present {report['first_open_ms']:.3f} ms")
    print("First cycle (ms)", report["first_cycle_ms"])
    print("Surface events", report["surface_events"])
    trace = report["presentation"]
    print("Wayland feedback", {k: v for k, v in trace.items() if not isinstance(v, dict)})
    for key in ("longest_present", "display_intervals_ms", "longest_display_interval"):
        if key in trace:
            print(key, trace[key])
    print("Client timings (ms)          n     median        p95        p99        max")
    for name in ("Reopen", "ReopenWithOutdated", "ReopenNoOutdated", "Configure", "Swapchain",
                 "Refresh", "Layout", "Frame", "Acquire", "Prepare",
                 "Glyphs", "Submit", "Present", "PresentInterval",
                 "PresentGap", "CallbackInterval", "CallbackGap", "GpuDirectTotal",
                 "GpuEffectTotal"):
        d = report["timings_ms"].get(name)
        if d:
            print(f"{name:<22} {d['n']:7} {d['median']:10.3f} {d['p95']:10.3f}"
                  f" {d['p99']:10.3f} {d['max']:10.3f}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    source = parser.add_mutually_exclusive_group()
    source.add_argument("--binary", type=Path, help="already built executable from this checkout")
    source.add_argument("--launcher-only", action="store_true", help="build the launcher edition")
    parser.add_argument("--cycles", type=int, default=100, help="visible open/close cycles (100)")
    parser.add_argument("--idle-seconds", type=int, default=20, help="hidden CPU sample length (20)")
    parser.add_argument("--output", type=Path, help="new report file, default /tmp/hks-profile-*.json")
    args = parser.parse_args()
    if not 1 <= args.cycles <= 1000 or not 1 <= args.idle_seconds <= 3600:
        parser.error("Use 1–1000 cycles and 1–3600 idle seconds")
    if args.output and args.output.exists():
        parser.error("Use a new report filename")
    display = display_path(os.environ)
    binary = args.binary.resolve() if args.binary else build(args.launcher_only)
    print(f"Running {args.cycles} visible open/close cycles in an isolated daemon.",
          file=sys.stderr, flush=True)
    report = run(binary, display, args.cycles, args.idle_seconds)
    summarize(report)
    with (args.output.open("x") if args.output else tempfile.NamedTemporaryFile(
            mode="w", prefix="hks-profile-", suffix=".json", dir="/tmp", delete=False)) as output:
        json.dump(report, output, indent=2, allow_nan=False)
        output.write("\n")
        print(f"Report saved to {output.name}")


if __name__ == "__main__":
    try:
        main()
    except (OSError, ValueError, RuntimeError, subprocess.SubprocessError) as error:
        sys.exit(f"Profile failed. {error}")
