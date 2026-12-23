//! The tools that only work with a desktop: a screen, windows, applications that
//! show something, the session's sound, clipboard and notifications, and the
//! desktop's own settings.
//!
//! A Happy Bot without a desktop (`session::always_on`) does not offer them:
//! `registry` leaves them out, so a model never sees them and `dispatch` knows no
//! tool of that name. The typed commands and the buttons of a paired phone ask
//! `needs_desktop` for the same list (`controls`), so nothing is hidden from a
//! model and still reachable through a button.
//!
//! Everything else stays: files, commands, the web, notes, tasks, reminders,
//! routines, calendar, mail, the home, pictures and what a phone lends. Tools for
//! the network, drives, printers and services ask system services, which answer
//! without a desktop or say in their own words that a login is needed.
use super::CATALOG;

/// Tool groups that are about the screen as a whole.
const GROUPS: &[&str] = &["windows", "gui", "notifications", "browser"];
/// The tools of the other groups that need a desktop.
const NAMES: &[&str] = &[
    // What is on the screen or was copied there.
    "active_window",
    "list_windows",
    "clipboard_text",
    "clipboard_history",
    "selected_text",
    "set_clipboard",
    // Applications and files shown in a window.
    "list_applications",
    "launch_application",
    "open_folder",
    "open_terminal",
    "open_location",
    "open_office_file",
    "open_in_editor",
    "run_in_terminal",
    "verify_app_install",
    "refresh_app_menu",
    "default_applications",
    "set_default_application",
    "list_autostart",
    "add_autostart",
    "remove_autostart",
    // The session's sound and players.
    "get_volume",
    "set_volume",
    "media_control",
    "now_playing",
    "seek_media",
    "play_music",
    "list_audio_devices",
    "set_default_audio_device",
    "set_app_volume",
    "set_microphone_mute",
    // Displays and the desktop's own settings.
    "list_displays",
    "configure_displays",
    "set_display_mode",
    "get_brightness",
    "set_brightness",
    "set_night_light",
    "list_color_schemes",
    "set_color_scheme",
    "set_accent_color",
    "list_themes",
    "set_theme",
    "set_wallpaper",
    "wallpaper_choices",
    "read_kde_setting",
    "write_kde_setting",
    "find_desktop_setting",
    "change_desktop_setting",
    "open_settings_page",
    "input_devices",
    "set_input_device",
    "set_key_repeat",
    "keyboard_layouts",
    "set_keyboard_layout",
    // The session itself and what it shows.
    "send_notification",
    "do_not_disturb",
    "session_action",
    "dbus_call",
];

/// Whether a tool can do nothing without a desktop.
pub(in crate::session) fn needs_desktop(name: &str) -> bool {
    let group = CATALOG[name]["group"].as_str().unwrap_or_default();
    GROUPS.contains(&group) || NAMES.contains(&name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_tool_exists_and_the_rest_stays() {
        for name in NAMES {
            assert!(CATALOG[*name].is_object(), "{name} is not in the catalog");
        }
        for group in GROUPS {
            let used = CATALOG
                .as_object()
                .unwrap()
                .values()
                .any(|tool| tool["group"] == *group);
            assert!(used, "no tool is in the group {group}");
        }
        for name in [
            "ui_press",
            "focus_window",
            "recent_notifications",
            "browser_tabs",
            "set_volume",
            "session_action",
        ] {
            assert!(needs_desktop(name), "{name}");
        }
        // What a phone needs from a computer that nobody sits at.
        for name in [
            "read_text_file",
            "write_text_file",
            "trash_path",
            "run_command",
            "set_reminder",
            "add_note",
            "add_todo",
            "save_routine",
            "agenda",
            "home_control",
            "make_picture",
            "search_documents",
            "take_phone_photo",
            "undo_change",
            "index__search",
            "web__search",
            "system_info",
            "user_services",
        ] {
            assert!(!needs_desktop(name), "{name}");
        }
    }
}
