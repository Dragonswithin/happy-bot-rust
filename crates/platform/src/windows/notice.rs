//! Notifications on the Windows desktop.
//!
//! Windows shows them for a program it knows by an ID. A program without a
//! package names itself below `Software\Classes\AppUserModelId` in the user's
//! own registry (`ID`), which `show` does each time, so a moved installation
//! keeps its picture. `stays` keeps a notification on the screen until the
//! person closes it, as an alarm needs. Sounds are played by the caller, so
//! Windows stays silent. The user can turn notifications off in the settings;
//! `allowed` tells, and `show` fails then instead of losing the text.
use std::io;
use windows::{
    Data::Xml::Dom::XmlDocument,
    UI::Notifications::{NotificationSetting, ToastNotification, ToastNotificationManager},
    Win32::System::Registry::{HKEY_CURRENT_USER, REG_SZ, RegSetKeyValueW},
    core::{HSTRING, PCWSTR, Result, w},
};

const ID: &str = "HappyBot.Assistant";
/// Windows refuses a notification of more than about 5,000 bytes.
const LONGEST: (usize, usize) = (100, 700);

/// Whether the user lets Happy Bot notify them. Windows has no setting before
/// the first notification, which counts as yes.
pub fn allowed() -> bool {
    let setting = ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))
        .and_then(|notifier| notifier.Setting());
    !matches!(
        setting,
        Ok(NotificationSetting::DisabledForApplication
            | NotificationSetting::DisabledForUser
            | NotificationSetting::DisabledByGroupPolicy)
    )
}
/// Show a notification. Blocks for a moment.
pub fn show(title: &str, text: &str, stays: bool) -> io::Result<()> {
    register()?;
    if !allowed() {
        return Err(io::Error::other(
            "Notifications are turned off in the Windows settings.",
        ));
    }
    let shown = || -> Result<()> {
        let document = XmlDocument::new()?;
        document.LoadXml(&HSTRING::from(content(title, text, stays)))?;
        ToastNotificationManager::CreateToastNotifierWithId(&HSTRING::from(ID))?
            .Show(&ToastNotification::CreateToastNotification(&document)?)
    };
    shown().map_err(io::Error::from)
}
fn register() -> io::Result<()> {
    let key = HSTRING::from(format!(r"Software\Classes\AppUserModelId\{ID}"));
    let set = |name: PCWSTR, value: &HSTRING| {
        let bytes = (value.len() + 1) * size_of::<u16>();
        // SAFETY: the pointer and the length in bytes cover the text and its
        // ending zero, which `HSTRING` always has.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                &key,
                name,
                REG_SZ.0,
                Some(value.as_ptr().cast()),
                bytes as u32,
            )
        }
        .ok()
        .map_err(io::Error::from)
    };
    set(w!("DisplayName"), &HSTRING::from("Happy Bot"))?;
    // `desktop/windows/package.py` puts the programs into `bin` beside `share`.
    let program = std::env::current_exe()?;
    let picture = program
        .ancestors()
        .nth(2)
        .map(|folder| folder.join("share").join("happy-bot.png"));
    if let Some(picture) = picture.filter(|picture| picture.is_file()) {
        set(w!("IconUri"), &HSTRING::from(picture.as_path()))?;
    }
    Ok(())
}
fn content(title: &str, text: &str, stays: bool) -> String {
    let (title, text) = (plain(title, LONGEST.0), plain(text, LONGEST.1));
    // Windows keeps a reminder on the screen only when it has a button. This one
    // is Windows' own, with its own label in the user's language.
    let (scenario, actions) = if stays {
        (
            r#" scenario="reminder""#,
            r#"<actions><action activationType="system" arguments="dismiss" content=""/></actions>"#,
        )
    } else {
        ("", "")
    };
    format!(
        r#"<toast{scenario}><visual><binding template="ToastGeneric"><text>{title}</text><text>{text}</text></binding></visual>{actions}<audio silent="true"/></toast>"#
    )
}
/// Text for the document: shortened, and without what XML does not allow.
fn plain(text: &str, most: usize) -> String {
    let mut out = String::new();
    let mut characters = text.trim().chars();
    for c in characters.by_ref().take(most) {
        match c {
            '&' => out += "&amp;",
            '<' => out += "&lt;",
            '>' => out += "&gt;",
            '\n' | '\t' => out.push(c),
            '\u{fffe}' | '\u{ffff}' => (),
            c if c.is_control() => (),
            c => out.push(c),
        }
    }
    if characters.next().is_some() {
        out.push('…');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn any_text_makes_a_valid_document() {
        let odd = "a < b & c > \"d\"\u{0}\u{b}\u{ffff}\nÄ 🦀 </text>".repeat(60);
        for stays in [true, false] {
            let text = content("Tom & Jerry", &odd, stays);
            assert!(text.len() < 5000, "{}", text.len());
            let document = XmlDocument::new().unwrap();
            document.LoadXml(&HSTRING::from(&text)).unwrap();
            let body = document.SelectNodes(&HSTRING::from("//text")).unwrap();
            assert_eq!(body.Size().unwrap(), 2);
            assert_eq!(body.Item(0).unwrap().InnerText().unwrap(), "Tom & Jerry");
        }
    }
    #[test]
    fn a_notification_arrives() {
        // Wine has no notifications.
        if std::env::var_os("WINEPREFIX").is_some() {
            return;
        }
        assert!(allowed());
        show("Happy Bot test", "A & B", false).unwrap();
        let id = HSTRING::from(ID);
        let history = ToastNotificationManager::History().unwrap();
        let waiting = history.GetHistoryWithId(&id).unwrap();
        assert!(waiting.Size().unwrap() > 0);
        history.ClearWithId(&id).unwrap();
    }
}
