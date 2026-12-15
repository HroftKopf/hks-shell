import os
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
from types import SimpleNamespace

import profile_launcher as profile
import profile_release as release


def report(cycles):
    return {"edition": "full", "cycles": cycles, "scales": [1.2], "index": {"files": 100000},
            "timings_ms": {"FirstPresent": {"n": cycles}, "Reopen": {"n": cycles-1}},
            "presentation": {"status": "enabled", "submitted": 4 * cycles,
                             "displayed": 3 * cycles, "discarded": cycles, "unconfirmed": 0}}


class ReleaseTests(unittest.TestCase):
    def test_incomplete_or_wrong_workloads_are_rejected(self):
        release.validate(report(100), "full", 100, 100000, 1.2)
        for key, wrong in [("edition", "launcher"), ("cycles", 99), ("scales", [1.2, 1]),
                           ("index", {"files": 99999}), ("timings_ms", {"FirstPresent": {"n": 100}})]:
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                release.validate({**report(100), key: wrong}, "full", 100, 100000, 1.2)
        for key, wrong in [("displayed", 0), ("incomplete_trace", True), ("unconfirmed", 1)]:
            row = report(100)
            row["presentation"][key] = wrong
            with self.subTest(key=key), self.assertRaises(RuntimeError):
                release.validate(row, "full", 100)

    def test_refresh_relative_comparison_excludes_missing_periods(self):
        trace = profile.Presentation()
        trace.status = "enabled"
        trace.phases(0, ["opening"] * 4)
        trace.feedback = {0: (0, 0), 1: (12_000_000, 5_555_556),
                          2: (24_000_000, 16_666_667), 3: (36_000_000, 0)}
        result = trace.report({"Present": [2] * 4, "Prepare": [1] * 4})
        self.assertEqual(result["intervals_with_refresh"], 2)
        self.assertEqual(result["over_1_5_refresh_periods"], 1)

    def test_cold_and_prewarmed_runs_are_isolated(self):
        with tempfile.TemporaryDirectory() as tmp, patch.object(profile, "summarize"), \
                patch.object(profile, "run", side_effect=[report(1), report(100)]) as run, \
                patch.dict(os.environ, {"HKS_GPU_PREWARM": "original"}):
            args = SimpleNamespace(cycles=100, idle_seconds=20, expected_files=100000,
                                   expected_scale=1.2)
            release.experiment(Path(__file__), "full", Path("test"), Path(tmp), args)
            cold, warm = run.call_args_list
            self.assertEqual(cold.args[2:], (1, 1))
            self.assertEqual(warm.args[2:], (100, 20))
            self.assertEqual(cold.kwargs["overrides"]["HKS_GPU_PREWARM"], "0")
            self.assertEqual(warm.kwargs["overrides"]["HKS_GPU_PREWARM"], "1")
            self.assertNotEqual(cold.kwargs["overrides"]["MESA_SHADER_CACHE_DIR"],
                                warm.kwargs["overrides"]["MESA_SHADER_CACHE_DIR"])
            self.assertEqual(os.environ["HKS_GPU_PREWARM"], "original")
            self.assertEqual(len(list(Path(tmp).glob("full-*.json"))), 2)
