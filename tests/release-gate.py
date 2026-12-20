"""Exercise the offline test command and check publication dependencies locally.

No GitHub calls or real tags. This checks the workflow definition and the
exit status it consumes. Only a hosted run exercises GitHub's scheduler.
"""
import os
from pathlib import Path
import subprocess
import tempfile

import yaml


ROOT = Path(__file__).resolve().parents[1]


def workflow(name):
    path = ROOT / ".github/workflows" / (name + ".yml")
    return yaml.load(path.read_text(), Loader=yaml.BaseLoader)


def check_graph():
    check = workflow("check")
    release = workflow("release")["jobs"]
    assert "workflow_call" in check["on"]
    assert release["verify"]["uses"] == "./.github/workflows/check.yml"
    assert set(release["publish"]["needs"]) == {"verify", "archive"}
    assert release["publish"]["if"] == "success() && startsWith(github.ref, 'refs/tags/v')"
    linux = check["jobs"]["linux"]
    test, = [step for step in linux["steps"] if step.get("run") == "tests/release-offline.sh"]
    regressions, = [step for step in linux["steps"] if "tests/review/regression.py" in step.get("run", "")]
    assert linux["steps"].index(test) < linux["steps"].index(regressions)
    for node in (test, regressions, linux, release["verify"], release["archive"]):
        assert "if" not in node and "continue-on-error" not in node
    archive = release["archive"]["steps"]
    commands = [step.get("run") or step["uses"] for step in archive]
    install = commands.index("tests/install.sh dist/*.tar.gz")
    upload = next(i for i, command in enumerate(commands) if command.startswith("actions/upload-artifact@"))
    assert commands.index("scripts/package.sh dist") < install < upload
    assert "if" not in archive[install] and "continue-on-error" not in archive[install]


def check_failure():
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        env = dict(os.environ, CARGO_TARGET_DIR=str(root / "target"), CARGO_NET_OFFLINE="true")
        (root / "src").mkdir()
        (root / "Cargo.toml").write_text('[package]\nname = "release-probe"\nversion = "0.0.0"\nedition = "2024"\n')
        (root / "src/lib.rs").write_text('#[test]\nfn deliberate_failure() { panic!("release gate probe"); }\n')
        subprocess.run(["cargo", "generate-lockfile"], cwd=root, env=env, check=True)
        result = subprocess.run([ROOT / "tests/release-offline.sh"], cwd=root, env=env,
                                text=True, stdout=subprocess.PIPE, stderr=subprocess.STDOUT)
        assert result.returncode != 0 and "deliberate_failure ... FAILED" in result.stdout, result.stdout


if __name__ == "__main__":
    check_graph()
    check_failure()
    print("PASS deliberate test failure reaches the required release check. Publication requires both jobs.")
