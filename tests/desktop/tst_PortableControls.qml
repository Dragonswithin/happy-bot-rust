// SPDX-License-Identifier: MIT
import QtQuick
import QtQuick.Controls as Controls
import QtTest
import "../ui" as Happy
import "../ui/Native" as Native

Column {
    id: page
    width: 530
    height: 670
    property bool nativeLook: false
    readonly property color accent: nativeLook ? Native.Theme.highlightColor : Happy.Look.robotDesign("rivet").accent
    // Native mode must restore the Qt style's own selection and highlight.
    Controls.TextField { id: nativeField; visible: false }
    Controls.ToolButton { id: nativeButton; visible: false }
    Loader {
        id: connection
        width: parent.width
        sourceComponent: Happy.ModelConnectionForm {
            nativeLook: page.nativeLook
            accent: page.accent
            busy: false
            manualOrder: true
            localOnly: true
        }
    }
    Happy.ThemedControls.SearchField { id: search; width: parent.width }
    Native.LinkButton { id: link; text: "Reference"; normalColor: page.accent }
    Happy.ClosableMessage { id: notice; width: parent.width; message: "Saved" }
    TestCase {
        name: "PortableControls"
        when: windowShown

        function test_liveAppearanceAndKeyboard() {
            const field = findChild(connection, "modelServerKey")
            const reveal = findChild(field, "portableRevealPassword")
            const clear = findChild(search, "portableClearSearch")
            const dismiss = findChild(notice, "portableDismissMessage")
            verify(field && reveal && clear && dismiss)
            field.text = "synthetic"
            search.text = "sample"
            for (const useNative of [false, true, false]) {
                page.nativeLook = useNative
                tryCompare(field.fieldTheme, "nativeLook", useNative)
                compare(search.fieldTheme.nativeLook, useNative)
                compare(reveal.buttonTheme.nativeLook, useNative)
                compare(clear.buttonTheme.nativeLook, useNative)
                compare(notice.ink, page.accent)
                for (const button of [reveal, clear, dismiss, link]) {
                    tryVerify(() => button.width >= Happy.Look.touchTarget && button.height >= Happy.Look.touchTarget,
                              2000, button.objectName + " " + button.width + "x" + button.height)
                }
                compare(field.selectionColor, useNative ? nativeField.selectionColor : page.accent)
                compare(search.selectionColor, useNative ? nativeField.selectionColor : page.accent)
                compare(reveal.palette.highlight, useNative ? nativeButton.palette.highlight : page.accent)
                verify(Happy.Look.contrast(link.contentItem.color, Native.Theme.backgroundColor) >= 4.5)
                field.forceActiveFocus()
                keyClick(Qt.Key_Tab)
                tryCompare(reveal, "visualFocus", true)
                keyClick(Qt.Key_Space)
                verify(reveal.checked)
                compare(field.echoMode, TextInput.Normal)
                connection.visible = false
                compare(field.echoMode, TextInput.Password)
                connection.visible = true
                field.enabled = false
                verify(!reveal.enabled)
                compare(reveal.icon.color, Native.Theme.disabledTextColor)
                field.enabled = true
            }
            search.forceActiveFocus()
            keyClick(Qt.Key_Tab)
            verify(clear.visualFocus)
            keyClick(Qt.Key_Space)
            compare(search.text, "")
            verify(search.activeFocus)
            link.forceActiveFocus()
            keyClick(Qt.Key_Tab)
            verify(dismiss.visualFocus)
            keyClick(Qt.Key_Space)
            tryCompare(notice, "visible", false)
        }
    }
}
