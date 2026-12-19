"""Build the shared Wayland window against Qt controls on systems without Plasma."""

from pathlib import Path
import re
import shutil
import sys
import xml.etree.ElementTree as ET

ROOT = Path(__file__).resolve().parent
CONTENTS = ROOT / "plasmoid" / "contents"
PLASMA_ONLY = {"main.qml", "PositionedWindow.qml", "PopupMovePreview.qml",
               "PanelBar.qml", "PanelIcon.qml", "PanelResults.qml", "PanelPressObserver.qml",
               "CompactRepresentation.qml", "FloatingApp.qml", "FloatingButton.qml", "ResultsPopup.qml", "ConfigPanel.qml"}
# Files with a separate portable implementation, used instead of the Plasma one.
PORTABLE = {name: ROOT / "portable" / name for name in ("ConfigPage.qml", "ConfigKeyboardShortcuts.qml")}
NATIVE = 'import "Native" as Kirigami'
BRIDGE = 'import "HappyBot/Bridge" as Bridge'
LOCATIONS = {"Home": "home", "GenericData": "data", "Documents": "documents", "Pictures": "pictures"}


def artwork(output):
    """Export the same groups KSvg renders on Plasma, for the Qt SVG loader."""
    layers = output / "Native" / "layers"
    layers.mkdir(exist_ok=True)
    ET.register_namespace("", "http://www.w3.org/2000/svg")
    images = CONTENTS / "images"
    for path in [images / "happy-bot.svg", *(images / "robots").glob("*.svg")]:
        root = ET.parse(path).getroot()
        style = "pip" if path.stem == "happy-bot" else path.stem
        for part in ("shell", "beacon"):
            svg = ET.Element(root.tag, root.attrib)
            svg.append(root.find(f"./*[@id='{part}']"))
            ET.ElementTree(svg).write(layers / f"{style}-{part}.svg", encoding="utf-8")


def controls(source):
    source = source.replace("import org.kde.kirigami as Kirigami", NATIVE)
    source = source.replace("import org.kde.plasma.components as", "import QtQuick.Controls as")
    source = source.replace("import org.kde.plasma.extras as PlasmaExtras\n", "")
    source = source.replace("PlasmaExtras.", "Kirigami.")
    source = re.sub(r"^import QtCore.*$", "" if BRIDGE in source else BRIDGE, source, flags=re.M)
    source = re.sub(
        r"(?:QtCore\.)?StandardPaths\.writableLocation\(\s*"
        r"(?:QtCore\.)?StandardPaths\.(\w+)Location\)",
        lambda m: "Bridge.Locations." + LOCATIONS[m[1]], source,
    )
    source = source.replace("Kirigami.FormData.label:", "property string formLabel:")
    source = re.sub(r"^ +Kirigami\.(FormData\.labelAlignment|Theme\.colorSet):.*\n", "", source, flags=re.M)
    source = source.replace("Qt.alpha(", "Kirigami.Theme.alpha(")
    source = source.replace("themeOwner?.Kirigami?.Theme?.highlightColor ?? ", "")
    # Plasma can use attached theme properties where Qt controls use a palette.
    source = re.sub(
        r"Binding \{\s*target: plate.control.contentItem\?.*?\n        \}",
        'Binding { target: plate.control; property: "palette.highlightedText"; '
        'value: Kirigami.Theme.textColor; when: !plate.nativeLook }', source, flags=re.S,
    )
    source = source.replace('target: busy.Kirigami.Theme; property: "textColor"',
                            'target: busy; property: "palette.highlight"')
    source = re.sub(r"(plate\.control|parent|Look|button)\.Kirigami\.Theme", "Kirigami.Theme", source)
    if "Kirigami." in source and NATIVE not in source:
        source = source.replace("import QtQuick\n", f"import QtQuick\n{NATIVE}\n", 1)
    source = source.replace("import org.kde.ksvg as KSvg\n", "")
    source = re.sub(r"        KSvg.Svg \{.*?\n        \}\n", "", source, flags=re.S)
    source = re.sub(
        r'KSvg.SvgItem \{\s*anchors.fill: parent\s*svg: artworkLayers\s*elementId: "(\w+)"',
        r'''Image {
            anchors.fill: parent
            sourceSize: Qt.size(width, height)
            source: Qt.resolvedUrl("Native/layers/" + robot.design.id + "-\1.svg")''',
        source,
    )
    if re.search(r"^import org\.kde\.", source, flags=re.M) or "KSvg." in source:
        raise ValueError("a desktop dependency escaped the portable build")
    return source


def stage(output):
    ui = CONTENTS / "ui"
    output.mkdir(exist_ok=True)
    for stale in output.glob("*.qml"):
        stale.unlink()
    shutil.copytree(ROOT / "native", output / "Native", dirs_exist_ok=True)
    shutil.copytree(ui / "HappyBot", output / "HappyBot", dirs_exist_ok=True)
    for path in [ui / "qmldir", *ui.glob("*.js")]:
        shutil.copy2(path, output)
    artwork(output)
    for path in ui.glob("*.qml"):
        if path.name not in PLASMA_ONLY:
            source = PORTABLE.get(path.name, path)
            (output / path.name).write_text(controls(source.read_text()))


if __name__ == "__main__":
    stage(Path(sys.argv[1]))
