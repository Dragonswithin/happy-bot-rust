"""Write the tray icon's mascot poses for the standalone app (port of the
reference scripts/mascot_tray_icons.py).

Each robot's tray icon is its base SVG (``happy-bot.svg`` for Pip,
``robots/<style>.svg`` for the others) with the reaction layers of a pose
appended from ``images/reactions``, the same layers the floating mascot
draws. The output folder gets ``<style>.svg`` and ``<style>-<pose>.svg`` for
every robot and pose; ``AppActivation.qml`` hands one of them to the tray
(``bridge/main.cpp``). Run at build time by CMake; nothing else changes.
"""

from pathlib import Path
import shutil
import sys
import xml.etree.ElementTree as ET

IMAGES = Path(__file__).resolve().parent / "plasmoid" / "contents" / "images"
LAYERS = {
    "busy": ("busy",),
    "memory": ("memory",),
    "nudge": ("nudge",),
    "hot": ("hot-face", "sweat"),
    "download": ("download",),
    "upload": ("upload",),
    "transfer": ("transfer",),
    "recording": ("recording",),
}


def main(output: Path) -> None:
    ET.register_namespace("", "http://www.w3.org/2000/svg")
    output.mkdir(parents=True, exist_ok=True)
    bases = {"pip": IMAGES / "happy-bot.svg"}
    bases.update({path.stem: path for path in sorted((IMAGES / "robots").glob("*.svg"))})
    for style, base in bases.items():
        shutil.copyfile(base, output / f"{style}.svg")
        for pose, layers in LAYERS.items():
            icon = ET.parse(base)
            for layer in layers:
                icon.getroot().extend(ET.parse(IMAGES / "reactions" / f"{layer}.svg").getroot())
            icon.write(output / f"{style}-{pose}.svg", encoding="utf-8", xml_declaration=True)


if __name__ == "__main__":
    main(Path(sys.argv[1]))
