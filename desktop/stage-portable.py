"""Build the shared window against Qt controls on systems without Plasma.

`stage-portable.py OUTPUT [--windows]`. The Windows package also gets the floating
button and the search bar. Their placement and shortcut come from desktop/windows.
"""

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
# On Windows the floating button places its own window, and the panel's field lives in a window too.
WINDOWS = {path.name: path for path in (ROOT / "windows").glob("*.qml")}
WINDOWS_SHARED = {"FloatingApp.qml", "FloatingButton.qml", "PanelBar.qml", "PanelIcon.qml"}
# The shared text names programs of a KDE desktop. A sentence that changes there must change here too.
WINDOWS_WORDS = {
    "or use Native to match your KDE desktop.": "or use Native to match Windows.",
    "Your browser and Plasma keep their own history.": "Your browser and Windows keep their own history.",
    "Use Kate to edit files": "Use Notepad to edit files",
    "Create, move, write and trash files": "Create, move and write files, and move them to the Recycle Bin",
    '"moves it to the trash"': '"moves it to the Recycle Bin"',
    "Happy Bot reads the text, Markdown, PDF, Word and LibreOffice files in the folders you choose, and the text in "
    "pictures and scans (such as a photo of a driver's licence), and indexes them on this computer. Hidden folders, "
    "program files and anything KDE's File Search excludes are skipped automatically.":
        "Happy Bot reads the text, Markdown, Word and LibreOffice files in the folders you choose, and indexes them on "
        "this computer. Hidden folders and program files are skipped automatically.",
    "Open Kate and Konsole side by side": "Open my shopping list and the calculator",
    "No file index was found. Install KDE’s Baloo file search from your software manager if it’s missing, then check again.":
        "No file index was found. Check that Windows Search is switched on, then check again.",
}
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


def icons(source):
    """Let the shared controls ink only icons of one color (Bridge.Icons), in Native mode with the text.

    The judgment is a property of its own: `icon.color` may not read `icon`, whose parts
    share one change signal.
    """
    plain = "readonly property bool plainIcon: Bridge.Icons.plain(icon.name, icon.width)\n        "
    text = "highlighted ? Kirigami.Theme.highlightedTextColor : Kirigami.Theme.textColor"
    source, count = re.subn(
        r'icon\.color: (\w+)\.nativeLook \? "transparent" : (.+)',
        lambda found: f'{plain}icon.color: !plainIcon ? "transparent" : {found[1]}.nativeLook ? ({text}) : {found[2]}',
        source)
    row = "component ItemDelegate: QQC2.ItemDelegate {\n        id: row\n"
    if not count or row not in source:
        raise ValueError("the shared controls no longer color their icons as expected")
    source = source.replace(row, f'{row}        {plain}icon.color: !plainIcon ? "transparent" : {text}\n')
    return source.replace("import QtQuick\n", f"import QtQuick\n{BRIDGE}\n", 1)


def floating(source):
    """Replace Plasma's layer-shell settings. PositionedWindow.qml has the counterpart."""
    source = source.replace("import org.kde.layershell as LayerShell\n", "")
    source = re.sub(r"^ +LayerShell\.Window\.scope:.*\n", "", source, flags=re.M)
    return re.sub(
        r"LayerShell\.Window\.keyboardInteractivity: (\w+) \? LayerShell\.Window\.KeyboardInteractivityOnDemand\s*"
        r": LayerShell\.Window\.KeyboardInteractivityNone", r"takesKeyboard: \1", source)


def stage(output, windows=False):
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
            source = PORTABLE.get(path.name, path).read_text(encoding="utf-8")
            if path.name == "ThemedControls.qml":
                source = icons(source)
            if path.name == "SettingsWindow.qml":
                # Qt's list item reads one & as "underline the next letter".
                source = source.replace("text: modelData.label\n", 'text: modelData.label.replace("&", "&&")\n')
                # Qt paints each row of a list. The rest of the list gets the same color.
                source = source.replace("id: navigation\n", "id: navigation\n            Rectangle {"
                    " parent: navigation; z: -1; anchors.fill: parent; color: navigation.palette.base }\n")
            (output / path.name).write_text(controls(source), encoding="utf-8")
    if windows:
        text = {path: path.read_text(encoding="utf-8") for path in output.glob("*.qml")}
        for linux, own in WINDOWS_WORDS.items():
            path = next((path for path in text if linux in text[path]), None)
            if path is None:
                raise ValueError(f"no page says {linux!r} any more")
            text[path] = text[path].replace(linux, own)
            path.write_text(text[path], encoding="utf-8")
        for name in ("App.qml", "SettingsWindow.qml"):
            # Windows adds the title bar to this height and does not shrink the window to fit.
            source = (output / name).read_text(encoding="utf-8")
            (output / name).write_text(source.replace("Screen.desktopAvailableHeight",
                "Screen.desktopAvailableHeight - Kirigami.Units.gridUnit * 2"), encoding="utf-8")
        for path in [*(ui / name for name in WINDOWS_SHARED), *WINDOWS.values()]:
            source = floating(path.read_text(encoding="utf-8"))
            (output / path.name).write_text(controls(source), encoding="utf-8")


if __name__ == "__main__":
    stage(Path(sys.argv[1]), windows="--windows" in sys.argv[2:])
