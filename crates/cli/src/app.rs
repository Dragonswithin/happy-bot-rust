//! Launch the Qt host using the same staged package as the panel.
use crate::client::Result;
use std::{
    env::{self, consts::EXE_SUFFIX},
    process::Command,
};

#[cfg(target_os = "linux")]
fn wayland_session() -> bool {
    use std::{os::unix::fs::FileTypeExt, path::PathBuf};
    if env::var("WAYLAND_SOCKET")
        .ok()
        .and_then(|fd| fd.parse::<u32>().ok())
        .is_some()
    {
        return true;
    }
    let mut display =
        PathBuf::from(env::var_os("WAYLAND_DISPLAY").unwrap_or_else(|| "wayland-0".into()));
    if !display.is_absolute() {
        let Some(runtime) = env::var_os("XDG_RUNTIME_DIR")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
        else {
            return false;
        };
        display = runtime.join(display);
    }
    display.metadata().is_ok_and(|m| m.file_type().is_socket())
}

pub fn start(url: Option<&str>, args: &[String]) -> Result<()> {
    let arg = match args {
        [] => "open",
        [action] if action == "show" || action == "--open" => "open",
        [action]
            if action == "start" || action == "window" || happy_bot_core::app_action(action) =>
        {
            action.as_str()
        }
        [signal, action] if signal == "--activate" && happy_bot_core::app_action(action) => {
            let response = crate::client::Client::discover(url)?.request(
                "POST",
                "/app/show",
                &serde_json::json!({"action":action}),
            )?;
            return if response["ok"] == true {
                Ok(())
            } else {
                Err("The app did not respond.".into())
            };
        }
        _ => {
            return Err(
                "Choose open, start, window, settings, setup, talk, fix or chat:ID.".into(),
            );
        }
    };
    #[cfg(target_os = "linux")]
    if !wayland_session() {
        return Err("Happy Bot requires a Wayland session".into());
    }
    let exe = env::current_exe()?;
    let bin = exe.parent().ok_or("unknown application directory")?;
    let host = [bin.join("desktop"), bin.join("..")]
        .into_iter()
        .map(|prefix| prefix.join(format!("libexec/happy-bot-ui{EXE_SUFFIX}")))
        .find(|path| path.is_file())
        .ok_or("desktop UI missing. Run desktop/build.sh after cargo build.")?;
    let mut command = Command::new(host);
    command.arg(arg).env("HAPPY_BOT_CLIENT", exe);
    if let Some(url) = url {
        command.env("HAPPY_BOT_DAEMON_URL", url);
    }
    become_app(command)
}
/// The app takes the place of this process, so the desktop tracks one program.
#[cfg(target_os = "linux")]
fn become_app(mut command: Command) -> Result<()> {
    use std::os::unix::process::CommandExt;
    Err(command.exec().into())
}
/// Windows cannot replace a program. The app goes on by itself.
#[cfg(windows)]
fn become_app(mut command: Command) -> Result<()> {
    happy_bot_platform::process::detach(&mut command).spawn()?;
    Ok(())
}
