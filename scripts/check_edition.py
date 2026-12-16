"""Check the actual Rust sources and embedded assets listed by cargo build."""

import argparse
import shlex
from pathlib import Path


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("edition", choices=["full", "launcher-only"])
    parser.add_argument("--lab", action="store_true")
    parser.add_argument("--dep-info", type=Path, default=Path("target/debug/hks-shell.d"))
    args = parser.parse_args()
    # Cargo emits an absolute Makefile rule for the binary and all its inputs.
    rule = args.dep_info.read_text().replace("\\\n", " ").splitlines()[0]
    inputs = {Path(p).resolve() for p in shlex.split(rule)[1:]}
    full = args.edition == "full"
    checks = [
        (True, ["src/doctor.rs", "src/doctor/probe.rs", "src/doctor/session.rs",
                "src/app.rs", "src/state.rs", "src/wayland_io.rs", "src/launch.rs", "src/update.rs", "src/ipc.rs", "src/search/files.rs", "src/search/calc.rs",
                "src/clipboard.rs", "src/clipboard/history.rs", "src/clipboard/offer.rs",
                "src/clipboard/transfer.rs", "src/clipboard/wayland.rs", "assets/shaders/glass.wgsl"]),
        (False, ["src/clipboard/bench.rs", "src/clipboard/wayland_tests.rs"]),
        (full, ["src/doctor/shell.rs", "src/settings.rs", "src/search/settings.rs", "src/window.rs",
                "src/notifications.rs", "src/audio.rs", "src/displays.rs",
                "src/wallpaper.rs", "src/system_glass.rs", "src/config/shell.rs",
                "src/renderer/groups.rs", "assets/shaders/control_glass.wgsl",
                "assets/icons/settings/sound.svg"]),
        (full and args.lab, ["src/window/lab.rs", "assets/shaders/lab_glass.wgsl"]),
        # The external backend only belongs to the standalone experiment.
        (False, ["src/liquid_lab.rs", "assets/shaders/lab_resolve.wgsl"]),
    ]
    # Launcher code ships in both editions. The standalone windows, audio
    # and settings are Full-only. Exclude test fixtures from release inputs.
    for directory, expected in (("app", True), ("settings", full), ("audio", full), ("window", full)):
        for path in sorted(Path("src", directory).rglob("*.rs")):
            if path == Path("src/window/lab.rs"):
                continue  # Checked separately with both feature flags.
            checks.append((expected and path.name != "tests.rs", [str(path)]))
    for module in ("backdrop", "draw", "glass", "glyphs", "pipeline", "results", "surface", "symbols", "text"):
        checks.append((True, [f"src/renderer/{module}.rs"]))
    checks.append((False, ["src/config/compatibility.rs"]))

    errors = []
    for expected, paths in checks:
        for path in paths:
            if (Path(path).resolve() in inputs) != expected:
                errors.append(f"{'missing' if expected else 'unexpected'} input {path}")
    if errors:
        raise SystemExit("\n".join(errors))
    print(f"Verified compiler inputs for {args.edition}, lab flag={args.lab}")


if __name__ == "__main__":
    main()
