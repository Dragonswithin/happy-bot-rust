"""Collect the licences of everything the Windows package contains.

`collect` fills the package's `licenses` folder. The texts for Qt and the Breeze
icons are kept in this repository (`licenses`). What Qt itself is made of comes
from the records Qt ships (`sbom`), and the Rust libraries bring their own files,
which cargo has unpacked for the build. A library without a licence file stops
the build, so nothing is left out silently, unless `SIBLINGS` names another library
of the same project that has it, or `PROJECTS` a copy of its project's own file, kept in
`library-licenses`. Needs cargo on the PATH.
"""

import json
from pathlib import Path
import shutil
import subprocess

HERE = Path(__file__).resolve().parent
TARGET = "x86_64-pc-windows-msvc"
FILES = ("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE")
# Libraries published without their licence file, and the one of the same project that has it.
SIBLINGS = {"alloc-stdlib": "alloc-no-stdlib"}
# Libraries whose project has the file only in its repository.
PROJECTS = {"flatbuffers": "flatbuffers.txt", "mxc-sdk": "mxc.txt",
            "tracelogging": "tracelogging.txt", "tracelogging_macros": "tracelogging.txt"}
ABOUT = """Happy Bot is free software under the MIT licence (Happy Bot.txt). It contains:

- Qt {qt}, https://www.qt.io, under the GNU Lesser General Public License 3 (LGPL-3.0.txt, which builds on
  GPL-3.0.txt). Happy Bot uses unchanged copies of Qt's own Windows build as separate files in `libexec`, so you
  can replace them with your own build. The source is at https://download.qt.io/archive/qt/. The .spdx files name
  every part of Qt with its authors and licence, and Qt-parts.txt has the texts of those licences.
- Icons of the Breeze theme, https://invent.kde.org/frameworks/breeze-icons, under the GNU Lesser General Public
  License 3 (LGPL-3.0.txt), as separate files in `share`.
- Libraries written in Rust, listed in Rust libraries.txt with their licences.
- Microsoft's Visual C++ runtime in `libexec`, under the terms of Visual Studio.
"""


def rust(root):
    """The licence files of every library in the Windows programs, as one text."""
    # Only names the crates. Nothing is built or downloaded that the build did not need.
    listing = subprocess.run(["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", TARGET],
                             cwd=root, check=True, capture_output=True, encoding="utf-8")
    metadata = json.loads(listing.stdout)
    used = {node["id"] for node in metadata["resolve"]["nodes"]}
    libraries = {p["name"]: p for p in metadata["packages"] if p["id"] in used and p["source"]}

    def files(library):
        folder = Path(library["manifest_path"]).parent
        return sorted(file for file in folder.iterdir() if file.is_file() and file.name.upper().startswith(FILES))

    parts = []
    for library in sorted(metadata["packages"], key=lambda p: (p["name"], p["version"])):
        if library["id"] not in used or library["source"] is None:
            continue
        texts = files(library)
        sibling = libraries.get(SIBLINGS.get(library["name"]))
        if not texts and sibling and all(library[k] == sibling[k] for k in ("repository", "license", "authors")):
            texts = files(sibling)
        if not texts and library["name"] in PROJECTS:
            texts = [HERE / "library-licenses" / PROJECTS[library["name"]]]
        if not texts:
            raise SystemExit(f"{library['name']} {library['version']} has no licence file")
        title = f"{library['name']} {library['version']} ({library['license']})"
        parts.append(f"{title}\n{'=' * len(title)}\n{library['repository'] or ''}\n")
        parts += [f"--- {file.name}\n\n{file.read_text(encoding='utf-8', errors='replace').strip()}\n" for file in texts]
    return "\n".join(parts)


def collect(folder, toolkit, qt):
    """Write all notices into the new `folder`. `toolkit` is the unpacked Qt."""
    shutil.copytree(HERE / "licenses", folder)
    root = HERE.parents[1]
    shutil.copy2(root / "LICENSE", folder / "Happy Bot.txt")
    records = [file for file in toolkit.glob("sbom/*.spdx") if not file.name.endswith(".source.spdx")]
    if not records:
        raise SystemExit(f"{toolkit} has no records of what Qt is made of")
    for file in records:
        shutil.copy2(file, folder)
    (folder / "README.txt").write_text(ABOUT.format(qt=qt), encoding="utf-8")
    (folder / "Rust libraries.txt").write_text(rust(root), encoding="utf-8")
