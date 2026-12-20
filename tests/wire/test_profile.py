"""A failed profile write must not leave the shared calendar running."""
from pathlib import Path
import subprocess
import tempfile
import unittest


class Profile(unittest.TestCase):
    def test_failed_calendar_substitution_stops_the_fixture(self):
        root = Path(__file__).resolve().parents[2]
        with tempfile.TemporaryDirectory() as folder:
            profile = Path(folder) / "config.json"
            profile.write_text('{"calendar": "@DAV@"}')
            # The normal caller installs its shutdown trap only after both
            # the calendar and the daemon have started.
            result = subprocess.run(
                ["bash", "-euc", r'''
                    source "$1/tests/visual/profile.sh"
                    sed() { started=$dav; return 1; }
                    trap 'if [[ -n ${dav:-} ]]; then kill "$dav" 2>/dev/null || true; fi' EXIT
                    if start_comparison_calendar "$1" dav.port config.json; then exit 1; fi
                    [[ -s dav.port && -n $started ]]
                    ! kill -0 "$started" 2>/dev/null
                ''', "_", root],
                cwd=folder, timeout=12, capture_output=True, text=True, check=False,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            self.assertIn("@DAV@", profile.read_text())
