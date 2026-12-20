"""Exercise the offline test command and check publication dependencies locally.

No GitHub calls or real tags. This checks the workflow definition and the
exit status it consumes. Only a hosted run exercises GitHub's scheduler.
"""
import io
import os
from pathlib import Path
import subprocess
import tarfile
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
    assert release["publish"]["if"] == (
        "success() && github.event_name == 'push' && startsWith(github.ref, 'refs/tags/v')"
    )
    linux = check["jobs"]["linux"]
    test, = [step for step in linux["steps"] if step.get("run") == "tests/release-offline.sh"]
    regressions, = [step for step in linux["steps"] if "tests/review/regression.py" in step.get("run", "")]
    assert linux["steps"].index(test) < linux["steps"].index(regressions)
    for node in (test, regressions, linux, release["verify"], release["archive"]):
        assert "if" not in node and "continue-on-error" not in node
    archive = release["archive"]["steps"]
    commands = [step.get("run") or step["uses"] for step in archive]
    checkout = commands.index('test "$(git rev-parse HEAD)" = "$GITHUB_SHA"')
    verify = next(i for i, command in enumerate(commands) if "*/release.txt" in command)
    assert 'git rev-parse --short=12 "$GITHUB_SHA"' in commands[verify]
    install = commands.index("tests/install.sh dist/*.tar.gz")
    upload = next(i for i, command in enumerate(commands) if command.startswith("actions/upload-artifact@"))
    assert checkout < commands.index("cargo build --release --workspace --locked")
    assert commands.index("scripts/package.sh dist") < verify < install < upload
    for index in (checkout, verify, install):
        assert "if" not in archive[index] and "continue-on-error" not in archive[index]
    return commands[verify]


def check_manifest(command):
    """Run the workflow's comparison against a clean, dirty and different commit."""
    with tempfile.TemporaryDirectory() as folder:
        root = Path(folder)
        (root / "dist").mkdir()
        subprocess.run(["git", "init", "-q"], cwd=root, check=True)
        subprocess.run(
            ["git", "-c", "user.email=test@example.invalid", "-c", "user.name=Fixture",
             "-c", "core.hooksPath=/dev/null", "commit", "--no-gpg-sign", "-qm", "fixture", "--allow-empty"],
            cwd=root, check=True,
        )
        sha = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=root, text=True).strip()
        other = ("1" if sha[0] == "0" else "0") + sha[1:12]
        for commit in (sha[:12], sha[:12] + "-modified", "unknown", other):
            with tarfile.open(root / "dist/test.tar.gz", "w:gz") as archive:
                content = f"commit={commit}\n".encode()
                info = tarfile.TarInfo("fixture/release.txt")
                info.size = len(content)
                archive.addfile(info, io.BytesIO(content))
            result = subprocess.run(["sh", "-ec", command], cwd=root, env=dict(os.environ, GITHUB_SHA=sha))
            assert (result.returncode == 0) == (commit == sha[:12]), commit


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
    check_manifest(check_graph())
    print("PASS only archives from the checked commit are accepted.")
    check_failure()
    print("PASS deliberate test failure reaches the required release check. Publication requires both jobs.")
