import io
import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

import profile_launcher as profile


class ProfileTests(unittest.TestCase):
    def test_isolated_runtime_keeps_original_display(self):
        env = {"WAYLAND_DISPLAY": "wayland-7", "XDG_RUNTIME_DIR": "/run/user/1000",
               "WAYLAND_SOCKET": "5", "HKS_PERSIST_GPU": "0"}
        for display in ("wayland-7", "/run/user/1000/wayland-7"):
            env["WAYLAND_DISPLAY"] = display
            with patch.dict(os.environ, env, clear=True), patch.object(Path, "is_socket", return_value=True):
                child = profile.profile_env(profile.display_path(os.environ), Path("/tmp/private"))
                self.assertEqual(os.environ["XDG_RUNTIME_DIR"], "/run/user/1000")
            self.assertEqual(child["WAYLAND_DISPLAY"], "/run/user/1000/wayland-7")
            self.assertEqual(child["XDG_RUNTIME_DIR"], "/tmp/private")
            self.assertNotIn("WAYLAND_SOCKET", child)
            self.assertEqual(child["HKS_PROFILE_SESSION"], "1")
            self.assertEqual(child["HKS_PERSIST_GPU"], "0")

    def test_missing_display_fails_before_build(self):
        with self.assertRaises(RuntimeError):
            profile.display_path({})

    def test_tick_count_handles_spaces_and_parentheses(self):
        self.assertEqual(profile.cpu_ticks(
            "501 (launcher ) worker) S 4 5 6 7 8 9 10 11 12 13 60 15 16 17"
        ), 75)

    def test_memory_snapshot_and_unavailable_gpu(self):
        with tempfile.TemporaryDirectory() as folder, patch.object(profile, "vram", return_value=None):
            proc = Path(folder)
            (proc / "fd").mkdir()
            (proc / "smaps_rollup").write_text("map\nRss: 4096 kB\nPss: 1536 kB\nSwapPss: 21 kB\n")
            row = profile.memory(proc, "hidden", 77)
            self.assertEqual(row["pss_mib"], 1.5)
            self.assertEqual(row["rss_mib"], 4)
            self.assertIsNone(row["gpu_mib"])
            self.assertNotIn("pss_anon_mib", row)
            (proc / "smaps_rollup").write_text(
                "Rss: 4096 kB\nPss: 1536 kB\nPss_Anon: 1024 kB\nPss_File: 512 kB\nPss_Shmem: 0 kB\n")
            row = profile.memory(proc, "idle", 77)
            self.assertEqual(row["pss_anon_mib"], 1)
            self.assertEqual(row["pss_file_mib"], 0.5)
            self.assertEqual(row["pss_shmem_mib"], 0)

    def test_nvidia_graphics_records_are_pid_scoped(self):
        xml = """<nvidia_smi_log><gpu><processes>
        <process_info><pid>71</pid><type>G</type><used_memory>16 MiB</used_memory></process_info>
        <process_info><pid>7</pid><type>C</type><used_memory>80 MiB</used_memory></process_info>
        </processes></gpu><gpu><processes>
        <process_info><pid>71</pid><type>G</type><used_memory>4 MiB</used_memory></process_info>
        </processes></gpu></nvidia_smi_log>"""
        self.assertEqual(profile.nvidia_mib(xml, 71), 20)
        self.assertIsNone(profile.nvidia_mib(xml, 17))
        self.assertIsNone(profile.nvidia_mib(xml.replace("16 MiB", "N/A"), 71))

    def test_all_samples_are_pooled_even_if_index_is_late(self):
        events = profile.Events(io.StringIO(
            "[profile] samples Frame [700.0]\n"
            "[profile] ready\n[memory] file-index files=0 dirs=1\n"
            "[profile] visible scale=1.2\n[profile] samples Frame [5.0, 7.0]\n"
            "[profile] samples Frame [150.0]\n[profile] samples FirstPresent [18.0]\n"
            "[profile] samples GpuEffectTotal [0.42]\n[memory] hidden icons png_bytes=1234\n"
            "[profile] hidden\n"
        ))
        for phase in ["ready", "visible", "hidden"]:
            events.wait(phase)
        self.assertEqual(events.scales, {1.2})
        self.assertEqual(events.index, {"files": 0, "dirs": 1})
        self.assertEqual(events.icons, {"png_bytes": 1234})
        self.assertEqual(events.samples["GpuEffectTotal"], [0.42])
        self.assertEqual(profile.distribution(events.samples["Frame"]),
                         dict(n=3, median=7, p95=150, p99=150, max=150))

    def test_unexpected_visibility_reports_context(self):
        events = profile.Events(io.StringIO(
            "[diagnostic] surface closed\n[profile] hidden\n"
        ))
        with self.assertRaises(RuntimeError) as caught:
            events.wait("visible")
        self.assertIn("Expected visible, got hidden", str(caught.exception))
        self.assertIn("hidden events=1", str(caught.exception))
        self.assertIn("surface closed", str(caught.exception))

    def test_surface_events_and_first_refresh_exclude_warmup_and_later_opens(self):
        events = profile.Events(io.StringIO(
            "[profile] surface configure_new=1\n[profile] samples Refresh [41.0]\n"
            "[memory] file-index files=0 dirs=1\n[profile] ready\n[profile] visible scale=1.2\n"
            "[profile] surface configure_reattach=1\n[profile] samples Refresh [9.5, 0.2]\n"
            "[profile] samples Prepare [0.6, 0.3]\n[profile] hidden\n"
            "[profile] visible scale=1.2\n[profile] surface configure_reattach=1\n"
            "[profile] surface configure_outdated=3\n[profile] samples Refresh [15.3]\n"
            "[profile] samples Layout [4.1]\n[profile] hidden\n"
        ))
        for phase in ("ready", "visible", "hidden", "visible", "hidden"):
            events.wait(phase)
        self.assertEqual(events.first_cycle_ms, {"Refresh": 9.5, "Prepare": 0.6})
        self.assertEqual(events.surface_events, {"configure_reattach": 2, "configure_outdated": 3})

    def test_reopen_groups_only_count_outdated_before_the_first_present(self):
        events = profile.Events(io.StringIO(
            "[profile] index_ms=86.4\n[memory] file-index files=500 dirs=3\n"
            "[gpu-lifetime] startup prewarm in 78.9 ms; no mapped window\n"
            "[profile] ready\n[profile] samples FirstPresent [12.0]\n[profile] hidden\n"
            "[profile] surface configure_outdated=2\n"
            "[profile] surface outdated_before_first_present=2\n"
            "[profile] samples FirstPresent [9.5]\n[profile] hidden\n"
            "[profile] surface configure_outdated=1\n"
            "[profile] samples FirstPresent [5.1]\n[profile] hidden\n"
        ))
        for phase in ("ready", "hidden", "hidden", "hidden"):
            events.wait(phase)
        self.assertEqual(events.setup_parts_ms, {"index": 86.4, "prewarm": 78.9})
        self.assertEqual(events.samples["ReopenWithOutdated"], [9.5])
        self.assertEqual(events.samples["ReopenNoOutdated"], [5.1])

    def test_idle_mappings_keep_only_aggregated_pss(self):
        with tempfile.TemporaryDirectory() as folder:
            proc = Path(folder)
            self.assertIsNone(profile.idle_mappings(proc))
            (proc / "exe").symlink_to("/tmp/private/hks-shell")
            names = ["/tmp/private/hks-shell", "[heap]", "", "/path/My Font.ttf",
                     "/usr/lib/libnvidia-glcore.so.123", "/usr/lib/libvulkan.so",
                     "/usr/lib/libc.so.6", "/home/user/private", "/dev/nvidia0",
                     "/dev/dri/renderD128", "/memfd:private (deleted)"]
            (proc / "smaps").write_text("".join(
                f"0001-0010 r--p 00000000 00:00 0   {name}\n"
                "Pss: 512 kB\nSwapPss: 2048 kB\nPss_Dirty: 12 kB\n" for name in names))
            self.assertEqual(profile.idle_mappings(proc), {
                "executable": 0.5, "heap": 0.5, "anonymous": 0.5, "fonts": 0.5,
                "graphics_libs": 1.0, "other_libs": 0.5, "other": 0.5,
                "graphics_device": 1.0, "memfd": 0.5})

    def test_presentation_pairs_late_feedback_with_the_submitted_frame(self):
        events = profile.Events(io.StringIO(
            '[profile] presentation=enabled\n'
            '[profile] phases 0 ["opening", "opening", "opening", "closing"]\n'
            '[profile] samples Present [2, 1, 48.2883, 5]\n'
            '[profile] samples Prepare [1.0, 0.1, 0.2, 0.3]\n'
            '[profile] feedback [[0, 1000000000, 5555556], [1, -1, 0]]\n'
            '[profile] hidden\n'
            '[profile] phases 4 ["opening", "opening", "opening"]\n'
            '[profile] samples Present [3, 4, 5]\n'
            '[profile] samples Prepare [0.2, 0.3, 0.4]\n'
            '[profile] feedback [[3, 2500000000, 0], [2, 1048000000, 5555556], '
            '[4, 3000000000, 0], [5, 3005600000, 5555556], [6, 3011200000, 5555556]]\n'
            '[profile] hidden\n'
        ))
        events.wait("hidden")
        events.wait("hidden")
        summary = events.presentation.report(events.samples)
        self.assertEqual(summary["submitted"], 7)
        self.assertEqual(summary["displayed"], 6)
        self.assertEqual(summary["discarded"], 1)
        self.assertEqual(summary["unconfirmed"], 0)
        self.assertEqual(summary["reported_refresh_ms"], 5.5556)
        self.assertEqual(summary["present_over_33ms"], 1)
        self.assertEqual(summary["display_over_33ms"], 1)
        self.assertEqual(summary["display_intervals_ms"]["n"], 3)
        self.assertEqual(summary["display_intervals_ms"]["median"], 5.6)
        self.assertEqual(summary["longest_display_interval"], summary["longest_present"])
        self.assertEqual(summary["longest_present"], dict(
            phase="opening", cycle=1, submission=3, present_ms=48.2883,
            prepare_ms=0.2, displayed=True, display_interval_before_ms=48.0))

    def test_feedback_never_bridges_cycles_steady_frames_or_missing_events(self):
        trace = profile.Presentation()
        trace.status = "enabled"
        trace.phases(0, ["opening"])
        trace.cycle = 2
        trace.phases(1, ["opening", "opening", "opening", "steady", "steady"])
        trace.feedback = {i: (i * 50000000, 0) for i in [0, 1, 3, 4, 5]}
        summary = trace.report({"Present": [2, 25, 1, 2, 3, 4], "Prepare": [1] * 6})
        self.assertEqual(summary["unconfirmed"], 1)
        self.assertEqual(summary["longest_present"]["cycle"], 2)
        self.assertNotIn("display_intervals_ms", summary)
        self.assertNotIn("reported_refresh_ms", summary)

    def test_client_only_measurements_and_truncated_batches(self):
        trace = profile.Presentation()
        trace.phases(0, ["closing"])
        samples = {"Present": [18], "Prepare": [0.25]}
        summary = trace.report(samples)
        self.assertEqual(summary["status"], "unavailable")
        self.assertEqual(summary["longest_present"]["phase"], "closing")
        self.assertNotIn("displayed", summary["longest_present"])
        self.assertNotIn("discarded", summary)
        trace.phases(3, ["opening"])
        incomplete = trace.report({"Present": [18, 19], "Prepare": [0.25, 0.5]})
        self.assertTrue(incomplete["incomplete_trace"])
        self.assertNotIn("longest_present", incomplete)

    def test_abort_on_early_exit_or_out_of_order_event(self):
        for log in ["[profile] ready\n", "[profile] hidden\n", "failed\n"]:
            with self.assertRaises(RuntimeError):
                profile.Events(io.StringIO(log)).wait("visible")

    def test_failure_terminates_only_the_profile_child(self):
        with patch.object(profile.subprocess, "check_output", return_value="full"), \
                patch.object(profile.subprocess, "Popen") as popen, \
                patch.object(profile, "measure", side_effect=RuntimeError("test")):
            with self.assertRaisesRegex(RuntimeError, "test"):
                profile.run(Path("/sample"), Path("/run/user/123/wayland-0"), 1, 1)
            child = popen.return_value.__enter__.return_value
            child.terminate.assert_called_once()
            child.wait.assert_called_once_with(timeout=5)
            self.assertFalse(Path(popen.call_args.kwargs["env"]["XDG_RUNTIME_DIR"]).exists())
