"""Make Setup, the one file people download, from a package of package.py.

    python desktop/windows/installer.py PACKAGE OUTPUT_FOLDER [--cache FOLDER] [--fast]

PACKAGE is the folder package.py wrote. Its `release.txt` gives Setup its name,
`HappyBot-VERSION-COMMIT.exe`, and the path is printed. `setup.iss` decides what
Setup does. `--fast` leaves the files uncompressed, for tests.

Runs on Windows. Inno Setup comes from its project's release page, pinned by its
SHA-256, and is unpacked into the cache without touching other installed copies.
"""

import argparse
from pathlib import Path
import subprocess

import package

INNO = "7.1.1"
DOWNLOADS = {
    "innosetup.exe": (f"https://github.com/jrsoftware/issrc/releases/download/is-{INNO.replace('.', '_')}/"
                      f"innosetup-{INNO}-x64.exe",
                      "8a5a6711c3766a6e5fb74f280ba0e3551e719ce94538d901fdbd1f8f9920b3f0"),
}


def compiler(cache):
    folder = cache / f"inno-{INNO}"
    if not (folder / "ISCC.exe").exists():
        # /PORTABLE leaves no entry among the installed programs.
        subprocess.run([package.fetch("innosetup.exe", cache, DOWNLOADS), "/VERYSILENT", "/SUPPRESSMSGBOXES",
                        "/CURRENTUSER", "/PORTABLE=1", "/NOICONS", f"/DIR={folder}"], check=True, timeout=300)
    return folder / "ISCC.exe"


def installer(source, output, cache, *options):
    cache.mkdir(parents=True, exist_ok=True)
    about = dict(line.split("=", 1) for line in (source / "release.txt").read_text(encoding="utf-8").splitlines())
    name = f"HappyBot-{about['version']}-{about['commit']}"
    subprocess.run([compiler(cache), "/Qp", f"/DPackage={source}", f"/DVersion={about['version']}",
                    f"/DCommit={about['commit']}", f"/DName={name}", *options, f"/O{output}",
                    Path(__file__).with_name("setup.iss")], check=True)
    return output / f"{name}.exe"


if __name__ == "__main__":
    arguments = argparse.ArgumentParser(description="Make Setup from a package.")
    arguments.add_argument("package", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("output", type=lambda text: Path(text).resolve())
    arguments.add_argument("--cache", type=lambda text: Path(text).resolve(),
                           default=package.DESKTOP.parent / "target" / "windows-package")
    arguments.add_argument("--fast", action="store_true")
    chosen = arguments.parse_args()
    print(installer(chosen.package, chosen.output, chosen.cache, *(["/DFast"] if chosen.fast else [])))
