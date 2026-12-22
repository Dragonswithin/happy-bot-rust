"""Pack the part of the Breeze icon theme that Happy Bot uses.

    icons.py BREEZE_TARBALL OUTPUT

Windows has no icon theme, so the package brings one. The archive is KDE's own
release of `breeze-icons`. It is read, never unpacked: many of its icons are
symbolic links, which an ordinary Windows account may not create, so every
link becomes a copy of the icon it names.

An icon is kept if the source of the app or the daemon contains its name as
quoted text, so a newly used icon comes along by itself. All icons for kinds
of files are kept, because those names depend on the user's files. The names
of one color are painted by the app (Bridge.Icons), so the light variant
serves both appearances. Breeze's licenses go beside the icons.

The index follows Breeze's own list of folders. For displays with a scale of 2
or 3 Breeze links whole folders (`16@2x` to `16`). The index names the same
folder once more instead, as `16/.` and `16/./.`.
"""

import configparser
from pathlib import Path, PurePosixPath
import posixpath
import re
import sys
import tarfile

ROOT = Path(__file__).resolve().parents[2]
SOURCES = [ROOT / "desktop", ROOT / "crates"]
QUOTED = re.compile(r"""["']([a-z0-9][a-z0-9+._-]{2,60})["']""")


def names():
    """Every quoted word that could be an icon, with the plainer names it falls back to."""
    found = {"breeze"}
    for folder in SOURCES:
        for path in folder.rglob("*"):
            if path.suffix in {".qml", ".js", ".rs", ".cpp", ".json"} and path.is_file():
                found.update(QUOTED.findall(path.read_text(encoding="utf-8")))
    for name in list(found):
        name = name.removesuffix("-symbolic")
        while "-" in name:
            found.add(name)
            name = name.rpartition("-")[0]
    return found


def read(archive, members, member):
    """The content of a file, through any chain of links inside the archive."""
    for _ in range(10):
        if not member.issym():
            return archive.extractfile(member).read()
        member = members[posixpath.normpath(posixpath.join(posixpath.dirname(member.name), member.linkname))]
    raise ValueError(f"{member.name} links in a circle")


def index(template, theme):
    """The theme's index, with the folders that have icons."""
    known = configparser.ConfigParser(interpolation=None, strict=False)
    known.optionxform = str
    known.read_string("[Icon Theme]\n" + template)
    folders = {}
    for section in known.sections():
        folder, _, scale = section.partition("@")
        if (theme / folder).is_dir() and scale in ("", "2x", "3x"):
            folders[folder + {"": "", "2x": "/.", "3x": "/./."}[scale]] = known[section]
    lines = ["[Icon Theme]", "Name=Breeze", "Comment=Breeze by the KDE VDG", "Directories=" + ",".join(folders)]
    for folder, values in folders.items():
        lines += ["", f"[{folder}]", *(f"{key}={value}" for key, value in values.items())]
    (theme / "index.theme").write_text("\n".join(lines) + "\n", encoding="utf-8")
    return len(folders)


def pack(tarball, output):
    theme = output / "breeze"
    wanted = names()
    count = 0
    with tarfile.open(tarball) as archive:
        members = {member.name: member for member in archive}
        top = next(iter(members)).split("/")[0]
        for name, member in members.items():
            path = PurePosixPath(name)
            if member.isdir() or path.parts[:2] != (top, "icons") or path.suffix != ".svg":
                continue
            inside = path.relative_to(f"{top}/icons")
            if path.stem not in wanted and inside.parts[0] != "mimetypes":
                continue
            target = theme.joinpath(*inside.parts)
            target.parent.mkdir(parents=True, exist_ok=True)
            try:
                target.write_bytes(read(archive, members, member))
            except KeyError:
                continue  # Breeze has a few links to icons it no longer brings
            count += 1
        for name in ("COPYING-ICONS", "COPYING.LIB"):
            (theme / name).write_bytes(read(archive, members, members[f"{top}/{name}"]))
        template = read(archive, members, members[f"{top}/icons/commonthemeinfo.theme.in"]).decode()
    if index(template, theme) < 60 or count < 500:
        raise ValueError(f"only {count} icons were found in {tarball}")
    return count


if __name__ == "__main__":
    print(f"{pack(Path(sys.argv[1]), Path(sys.argv[2]))} icons")
