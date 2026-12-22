// SPDX-License-Identifier: MIT
import QtQuick

/**
 * Happy Bot on Windows: the floating button with its menu and window, as on
 * Plasma, and the search bar that takes the place of the field in Plasma's
 * panel. main.cpp loads it and passes `controls` (tray icon and work area).
 */
FloatingApp {
    id: app
    SearchBar { app: app }
}
