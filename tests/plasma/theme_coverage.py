"""Catch stock controls that bypass Happy Bot's appearance in the staged QML package.

Usage: python3 -IB tests/plasma/theme_coverage.py PACKAGE_DIR

PACKAGE_DIR is the staged plasmoid folder from desktop/build.sh (by default
target/debug/desktop/share/plasma/plasmoids), so the generated portable and
Native controls are scanned with the Plasma UI. Every visible Qt Quick Controls,
Kirigami or Plasma control must use a shared themed control (ROOT_CONTROLS,
ThemedControls) or supply its own accent-aware background. Read-only; exits
non-zero and lists file:line for each stock control found.
"""
import re
import sys
import unittest
from pathlib import Path


PACKAGE = Path(sys.argv[1] if len(sys.argv) > 1 else "target/debug/desktop/share/plasma/plasmoids").resolve()
MODULE = re.compile(
    r"^import (?:QtQuick\.(?:Controls|Templates)|org\.kde\.(?:kirigami|plasma\.(?:components|extras)))"
    r"(?:\s+[0-9.]+)?(?: as (\w+))?$", re.MULTILINE
)
CONTROL = (
    r"BusyIndicator|ProgressBar|AbstractButton|Button|ToolButton|RoundButton|LinkButton|TabButton|RadioButton|RadioDelegate|"
    r"CheckDelegate|CheckBox|Switch|SwitchDelegate|SpinBox|Slider|RangeSlider|Dial|"
    r"TextField|SearchField|PasswordField|TextArea|ComboBox|ItemDelegate|MenuItem|Menu|ToolTip"
)
# These components implement their own theme on the underlying control.
ROOT_CONTROLS = {"SetupChoice", "SetupButton", "SetupCheckBox", "AssistantComboBox", "AssistantMenu", "AssistantToolTip", "ContextMeter"}


class ThemeCoverageTests(unittest.TestCase):
    def test_visible_controls_use_the_app_theme(self):
        self.assertTrue(any(PACKAGE.rglob("*.qml")), f"No QML found under {PACKAGE}")
        problems = []
        for path in sorted(PACKAGE.rglob("*.qml")):
            if path.stem == "ThemedControls":
                continue
            source = path.read_text()
            for alias in MODULE.findall(source):
                prefix = re.escape(alias + ".") if alias else ""
                pattern = re.compile(r"(?<![\w.])" + prefix + r"(" + CONTROL + r")\s*\{")
                lines = source.splitlines()
                for i, line in enumerate(lines):
                    match = pattern.search(line.split("//")[0])
                    if not match:
                        continue
                    indent = line[:len(line) - len(line.lstrip())]
                    if not indent and path.stem in ROOT_CONTROLS:
                        continue
                    # Bespoke result rows, appearance tiles, the main search box,
                    # and the read-only selection each supply their own background.
                    end = next((idx for idx in range(i + 1, len(lines)) if lines[idx] == indent + "}"), len(lines))
                    body = "\n".join(lines[i + 1:end])
                    if match[1] in {"ItemDelegate", "RadioDelegate", "SearchField", "TextArea"}:
                        if any(row.startswith(indent + "    background:") for row in lines[i + 1:end]) and ("accent" in body or "background: null" in body):
                            continue
                    if match[1] == "LinkButton" and "normalColor:" in body and "accent" in body:
                        continue
                    problems.append(f"{path.name}:{i + 1} {match[0]}")
                if re.search(r"(?<![\w.])" + prefix + r"ToolTip\.visible\s*:", source):
                    problems.append(f"{path.name} uses an attached stock tooltip")
        self.assertFalse(problems, "Use a shared themed control or supply a themed surface:\n" + "\n".join(problems))


if __name__ == "__main__":
    unittest.main(argv=sys.argv[:1])
