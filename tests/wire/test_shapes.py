"""Small negative tests for the GET comparison gate."""
import io
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch
import shapes


class Comparison(unittest.TestCase):
    def run_gate(self, override=None):
        good = (200, {"setup": {}, "models": [], "ui": {},
                      "status": "idle", "settings_error": "", "schema": "happy_bot_daemon.v1"})

        def get(base, token, path):
            if override and (base, path) == override[:2]:
                return override[2]
            if path == "/health":
                return good
            return 200, {"ok": True}

        routes = ["/models", "/health", *[f"/test/{i}" for i in range(60)]]
        with tempfile.TemporaryDirectory() as folder, patch.object(shapes, "get", get):
            file = Path(folder) / "profile.json"
            file.write_text(json.dumps({"version": 2}))
            with patch("sys.stdout", new=io.StringIO()):
                shapes.main(file, "python", "", "rust", "", *routes)

    def test_no_unexpected_differences_passes(self):
        self.run_gate()

    def test_either_daemon_in_recovery_fails_before_comparison(self):
        for side in ("python", "rust"):
            with self.subTest(side=side), self.assertRaisesRegex(SystemExit, side):
                self.run_gate((side, "/health", (200, {
                    "status": "idle", "schema": "happy_bot_daemon.v1", "settings_error": "bad URL"
                })))

    def test_status_shape_and_value_regressions_fail(self):
        for response in ((503, {"ok": False}), (200, {"ok": True, "changed": 1}), (200, {"ok": False})):
            with self.subTest(response=response), self.assertRaisesRegex(SystemExit, "1 route"):
                self.run_gate(("rust", "/models", response))
        self.assertTrue(list(shapes.check("/models", (503, {}), (503, {}), False, False)))

    def test_later_elements_and_allowance_scope(self):
        left = {"facts": [{"text": "a"}, {"text": "b"}]}
        for second in ({"text": "c"}, {"text": True}, {"text": "b", "started": 1}):
            right = {"facts": [left["facts"][0], second]}
            self.assertTrue(list(shapes.check("/memory", (200, left), (200, right), False, False)))
        self.assertFalse(list(shapes.compare("/system/programs", {"programs": [{}]},
                                            {"programs": [{"started": 1}]})))
