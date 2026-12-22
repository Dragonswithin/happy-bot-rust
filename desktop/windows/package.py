"""Put the whole Windows app together: programs, app window, Qt and icons.

    python desktop/windows/package.py PROGRAMS OUTPUT [--cache FOLDER]

Runs on Windows with CMake and the C++ tools of Visual Studio. PROGRAMS is the
folder where cargo left `happy-bot.exe` and `happy-bot-daemon.exe`. OUTPUT must
not exist yet and gets the layout the programs expect: `bin`, `libexec` with Qt
and Microsoft's C++ runtime beside the app, `share`, `licenses` (notices.py), and
`release.txt`, which names the version and commit. `installer.py` makes Setup of it.

Qt and the Breeze icons come from their projects' own servers. `DOWNLOADS` pins
each file by its SHA-256, and a file with another content stops the build. The
cache keeps them, and Qt unpacked, for the next build.
"""

import argparse
import hashlib
import os
from pathlib import Path
import re
import shutil
import subprocess
import urllib.request

import icons
import notices

DESKTOP = Path(__file__).resolve().parents[1]
QT = "6.12.1"
QT_FILES = ("https://download.qt.io/online/qtsdkrepository/windows_x86/desktop/qt6_6121/qt6_6121_msvc2022_64/"
            "qt.qt6.6121.win64_msvc2022_64/6.12.1-0-202611180427{}"
            "-Windows-Windows_11_24H2-MSVC2022-Windows-Windows_11_24H2-X86_64.7z")
DOWNLOADS = {
    "qtbase.7z": (QT_FILES.format("qtbase"), "7e96dac9569f350c4e328be9f4a53ed18175ebfeec3e997cdd16832582ceb71e"),
    "qtdeclarative.7z": (QT_FILES.format("qtdeclarative"),
                         "00e0c3b59893fdb19379a50d695a795ba0264c5038c99b6f291f5b42752ebbe1"),
    "qtsvg.7z": (QT_FILES.format("qtsvg"), "a45551f4e5876ad1b2cd8d969967f78f5040f3c31cf9991892a3da130b8ee739"),
    "breeze-icons.tar.xz": ("https://download.kde.org/stable/frameworks/6.33/breeze-icons-6.33.0.tar.xz",
                            "e1e6d57c1d6c0552c6fff61caff02af857ea46d65c37e9c370b68e6c6dbe15e3"),
}
# Parts of Qt the app never loads: other looks for its controls, and tools for developers.
UNUSED = ("FluentWinUI3", "Imagine", "Material", "Universal", "Windows")


def fetch(name, cache, downloads=DOWNLOADS):
    """A download from the cache or its server, checked either way."""
    address, expected = downloads[name]
    file = cache / name
    if not file.exists():
        with urllib.request.urlopen(address, timeout=120) as source, open(file, "wb") as target:
            shutil.copyfileobj(source, target)
    with open(file, "rb") as content:
        found = hashlib.file_digest(content, "sha256").hexdigest()
    if found != expected:
        file.unlink()
        raise SystemExit(f"{name} from {address} has SHA-256 {found}, not {expected}")
    return file


def qt(cache):
    folder = cache / f"qt-{QT}"
    if not folder.exists():
        unpacked = cache / "qt-unpacking"
        shutil.rmtree(unpacked, ignore_errors=True)
        unpacked.mkdir()
        # Windows' own tar reads 7-Zip archives. Git brings another one that does not.
        tar = Path(os.environ["SystemRoot"], "System32", "tar.exe")
        for name in DOWNLOADS:
            if name.startswith("qt"):
                subprocess.run([tar, "-xf", fetch(name, cache), "-C", unpacked], check=True)
        unpacked.rename(folder)
    return folder


def trim(folder):
    for style in UNUSED:
        shutil.rmtree(folder / "qml" / "QtQuick" / "Controls" / style)
        for library in folder.glob(f"Qt6QuickControls2{style}*.dll"):
            library.unlink()
    shutil.rmtree(folder / "qmltooling", ignore_errors=True)


def runtime(folder):
    """Copy Microsoft's C++ runtime beside the app, which needs no administrator rights that way."""
    finder = Path(os.environ["ProgramFiles(x86)"], "Microsoft Visual Studio", "Installer", "vswhere.exe")
    studio = subprocess.run([finder, "-latest", "-products", "*", "-property", "installationPath"],
                            check=True, capture_output=True, text=True).stdout.strip()
    found = sorted(Path(studio, "VC", "Redist", "MSVC").glob("[0-9]*/x64/Microsoft.VC*.CRT"),
                   key=lambda path: [int(part) for part in path.parts[-3].split(".")])
    if not found:
        raise SystemExit(f"Visual Studio in {studio} has no C++ runtime to pass on")
    for library in found[-1].glob("*.dll"):
        shutil.copy2(library, folder)


def release(root):
    version = re.search(r'^version = "(.+)"$', (root / "Cargo.toml").read_text(encoding="utf-8"), re.M)[1]

    def git(*words):
        return subprocess.run(["git", "-C", root, *words], check=True, capture_output=True, text=True).stdout.strip()
    changed = git("status", "--porcelain", "--untracked-files=no")
    return f"version={version}\ncommit={git('rev-parse', '--short=12', 'HEAD')}{'-modified' if changed else ''}\nqt={QT}\n"


def package(programs, output, cache):
    if output.exists():
        raise SystemExit(f"{output} exists already")
    cache.mkdir(parents=True, exist_ok=True)
    toolkit = qt(cache)
    build = cache / "app-window"
    subprocess.run(["cmake", "-S", DESKTOP, "-B", build, "-A", "x64", f"-DCMAKE_PREFIX_PATH={toolkit}",
                    f"-DCMAKE_INSTALL_PREFIX={output}"], check=True)
    subprocess.run(["cmake", "--build", build, "--config", "Release", "--parallel"], check=True)
    subprocess.run(["cmake", "--install", build, "--config", "Release"], check=True)
    [contents] = output.glob("share/plasma/plasmoids/*/contents")
    print(icons.pack(fetch("breeze-icons.tar.xz", cache), contents / "icons"), "icons")
    [bridge] = contents.glob("portable/HappyBot/Bridge/*.dll")
    subprocess.run([toolkit / "bin" / "windeployqt.exe", "--release", "--no-translations", "--no-opengl-sw",
                    "--no-system-d3d-compiler", "--no-system-dxc-compiler", "--no-compiler-runtime", "--qmldir", contents / "portable", output / "libexec" / "happy-bot-ui.exe",
                    bridge, "--dir", output / "libexec"], check=True)
    trim(output / "libexec")
    runtime(output / "libexec")
    notices.collect(output / "licenses", toolkit, QT)
    (output / "release.txt").write_text(release(DESKTOP.parent), encoding="utf-8")
    # Windows shows this picture beside notifications. It is `happy-bot.svg` at 256 pixels.
    shutil.copy2(DESKTOP / "windows" / "happy-bot.png", output / "share")
    (output / "bin").mkdir()
    for program in ("happy-bot.exe", "happy-bot-daemon.exe"):
        shutil.copy2(programs / program, output / "bin")
    print(sum(file.stat().st_size for file in output.rglob("*") if file.is_file()) // 1_000_000, "MB")


if __name__ == "__main__":
    arguments = argparse.ArgumentParser(description="Put the Windows app together.")
    arguments.add_argument("programs", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("output", type=lambda text: Path(text).resolve())
    arguments.add_argument("--cache", type=lambda text: Path(text).resolve(),
                           default=DESKTOP.parent / "target" / "windows-package")
    options = arguments.parse_args()
    package(options.programs, options.output, options.cache)
