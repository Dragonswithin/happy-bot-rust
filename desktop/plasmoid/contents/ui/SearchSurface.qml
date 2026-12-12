// Matches the shared AssistantSurface in the KDE application.
import QtQuick

Rectangle {
    id: surface
    required property var theme
    radius: theme.corner * 3
    color: theme.surface
    border.color: theme.nativeLook ? theme.transparent(theme.text, 0.22)
                                   : theme.transparent(theme.accent, 0.23)
    gradient: theme.nativeLook ? null : tint
    Gradient {
        id: tint
        orientation: Gradient.Horizontal
        GradientStop { position: 0; color: surface.theme.leftEdge }
        GradientStop { position: 1; color: surface.theme.rightEdge }
    }
    clip: true
}
