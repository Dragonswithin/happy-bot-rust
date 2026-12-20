"""Real CLI evaluation against the isolated scripted model and daemon."""
from pathlib import Path
import subprocess


def evaluate():
    result = subprocess.run(["happy-bot", "eval", "--model", "Demo"],
                            capture_output=True, text=True, timeout=45)
    assert result.returncode != 0, result.stdout
    return result.stdout.splitlines()


assert Path.home() == Path.cwd() / "home"
# Format smoke check with an answer-only model.
lines = evaluate()
assert lines[-2:] == ["0 of 8 selected an expected tool", "0 of 8 passed"], lines
# One valid time lookup and one invalid file lookup. Both get final text.
marker = Path("eval-fixture")
marker.touch(exist_ok=False)
try:
    lines = evaluate()
    assert lines[-2:] == ["2 of 8 selected an expected tool", "1 of 8 passed"], lines
    assert lines[0].startswith("pass") and "[current_time]" in lines[0], lines
    assert lines[6].startswith("FAIL") and "no successful result" in lines[6], lines
finally:
    marker.unlink()
print("PASS CLI evaluation distinguishes tool choice, tool failure and completion")
