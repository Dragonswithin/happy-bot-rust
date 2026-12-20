// SPDX-License-Identifier: MIT
pragma ComponentBehavior: Bound
import QtQuick
import QtQuick.Layouts

// Keep in-progress text separate from the live sample and pending writes.
ThemedControls.TextField {
    id: field
    required property string savedText
    property bool editing: false
    signal submitted(string value)

    Layout.minimumWidth: 0
    selectByMouse: true
    onTextEdited: editing = true
    onEditingFinished: {
        if (!editing) return;
        submitted(text.trim());
        editing = false;
    }
    Binding {
        target: field
        property: "text"
        value: field.savedText
        when: !field.editing
        restoreMode: Binding.RestoreNone
    }
    // A Plasma background created with the row can otherwise
    // paint over the digits until the field is hidden and shown.
    Binding { target: field.background; property: "z"; value: -2 }
}
