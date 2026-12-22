//! Systemd user unit files behind scheduled, folder-watching, drive and
//! condition-checking routines, compatible with Happy Bot KDE's `user_timers`.
//!
//! Every file this module writes is named `happy-bot-<kind>-<id>` and carries
//! `X-HappyBot=yes` in its `[Unit]` section, so nothing else in the user's unit
//! directory is ever read back as ours, rewritten or removed. Unit text is
//! byte-for-byte what the reference wrote, so units created by the Python
//! build are recognised as current and not rewritten. Whether systemd has a
//! unit switched on is a separate question, which `super::sync` asks.
//!
//! `ExecStart=` arguments are quoted with systemd's rules (`quote_exec`), so
//! text the user typed reaches the program as one argument. `systemctl` runs
//! synchronously with a 30 second limit on the calling (blocking) thread and is
//! looked up on `PATH`; a missing program or failure is returned as a message,
//! never a panic. Callers serialise changes (see `super::sync`).
use super::super::{platform::files, store};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

pub(super) const PREFIX: &str = "happy-bot-";
const MARKER: &str = "X-HappyBot";

/// The CLI path a unit runs: the `happy-bot` on `PATH`, else `~/.local/bin/happy-bot`,
/// in the reference's order so existing units keep the same `ExecStart=`.
pub(super) fn launcher() -> String {
    files::program("happy-bot")
        .unwrap_or_else(|| happy_bot_platform::home().join(".local/bin/happy-bot"))
        .to_string_lossy()
        .into_owned()
}
pub(super) fn quote_exec(argument: &str) -> String {
    let escaped = argument
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('%', "%%")
        .replace('$', "$$");
    format!("\"{escaped}\"")
}
pub(super) fn unit_name(kind: &str, ident: &str) -> String {
    let clean: String = ident
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '_' | '-') {
                c
            } else {
                '-'
            }
        })
        .collect();
    format!("{PREFIX}{kind}-{clean}")
}
/// systemd's `.device` unit for a device path, as `systemd-escape --path` names it.
pub(super) fn device_unit(path: &str) -> String {
    let parts: Vec<String> = path
        .trim_matches('/')
        .split('/')
        .map(|part| {
            let mut out = String::new();
            for (i, c) in part.chars().enumerate() {
                if c.is_ascii_alphanumeric() || matches!(c, ':' | '_') || (c == '.' && i > 0) {
                    out.push(c);
                } else {
                    let mut buf = [0; 4];
                    for b in c.encode_utf8(&mut buf).bytes() {
                        out.push_str(&format!("\\x{b:02x}"));
                    }
                }
            }
            out
        })
        .collect();
    parts.join("-") + ".device"
}
/// What one routine trigger needs: a service and, except for devices, its trigger file.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Wanted {
    pub description: String,
    pub command: Vec<String>,
    /// `timer`, `path` or `device`.
    pub trigger: &'static str,
    pub value: String,
}
/// File name to exact contents for one unit pair, or an error for an unusable watch path.
pub(super) fn render(name: &str, w: &Wanted) -> Result<BTreeMap<String, String>, String> {
    let mut value = w.value.clone();
    if w.trigger == "path" {
        if !value.starts_with('/')
            || value
                .chars()
                .any(|c| (c as u32) < 32 || (127..=159).contains(&(c as u32)))
        {
            return Err("A watch folder must be an absolute, single-line path".into());
        }
        value = value.replace('%', "%%");
        if value.ends_with(['\\', ' ']) {
            value.push_str("/.");
        }
    }
    let one_line: String = w.description.replace('\n', " ").chars().take(200).collect();
    let one_line = one_line.replace('%', "%%");
    let (after, install) = if w.trigger == "device" {
        (
            format!("After={value}\n"),
            format!("\n[Install]\nWantedBy={value}\n"),
        )
    } else {
        (String::new(), String::new())
    };
    let exec = w
        .command
        .iter()
        .map(|a| quote_exec(a))
        .collect::<Vec<_>>()
        .join(" ");
    let mut out = BTreeMap::new();
    out.insert(
        format!("{name}.service"),
        format!("[Unit]\nDescription={one_line}\n{MARKER}=yes\n{after}\n[Service]\nType=oneshot\nExecStart={exec}\n{install}"),
    );
    let body = match w.trigger {
        "device" => return Ok(out),
        "timer" => format!(
            "[Timer]\nOnCalendar={value}\nPersistent=true\n\n[Install]\nWantedBy=timers.target\n"
        ),
        "path" => format!("[Path]\nPathChanged={value}\n\n[Install]\nWantedBy=paths.target\n"),
        other => return Err(format!("unknown trigger {other}")),
    };
    out.insert(
        format!("{name}.{}", w.trigger),
        format!("[Unit]\nDescription={one_line}\n{MARKER}=yes\n\n{body}"),
    );
    Ok(out)
}
fn read(path: &Path) -> Option<String> {
    let bytes = store::bytes(path, 256 * 1024).ok()??;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}
/// This project's unit files of one kind, grouped by unit name without suffix.
/// Files without the marker, links and directories are never included.
pub(super) fn owned(dir: &Path, kind: &str) -> BTreeMap<String, Vec<PathBuf>> {
    let mut found: BTreeMap<String, Vec<PathBuf>> = BTreeMap::new();
    let prefix = format!("{PREFIX}{kind}-");
    let Ok(entries) = fs::read_dir(dir) else {
        return found;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        let Some(file) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if !file.starts_with(&prefix) || path.is_symlink() || !path.is_file() {
            continue;
        }
        if !read(&path).is_some_and(|t| t.lines().any(|line| line == "X-HappyBot=yes")) {
            continue;
        }
        let name = file.rsplit_once('.').map_or(file, |(n, _)| n).to_owned();
        found.entry(name).or_default().push(path);
    }
    found
}
/// Write the files whose contents differ; whether anything changed.
pub(super) fn write(dir: &Path, files: &BTreeMap<String, String>) -> Result<bool, String> {
    let mut changed = false;
    for (file, text) in files {
        let path = dir.join(file);
        // An identical adopted KDE pair stays untouched. Attribute a file
        // only when this installation actually creates or changes it.
        let attributed = text.replacen(
            "X-HappyBot=yes\n",
            "X-HappyBot=yes\nX-HappyBotRust=yes\n",
            1,
        );
        if path.symlink_metadata().is_ok() {
            let old = read(&path).ok_or_else(|| format!("cannot read {file}"))?;
            if &old == text || old == attributed {
                continue;
            }
            if !old.lines().any(|line| line == "X-HappyBot=yes") {
                return Err(format!("{file} belongs to another application"));
            }
        }
        store::replace(&path, attributed.as_bytes()).map_err(|e| e.message)?;
        changed = true;
    }
    Ok(changed)
}
pub(super) fn remove(paths: &[PathBuf]) -> Result<(), String> {
    for p in paths {
        fs::remove_file(p).map_err(|e| format!("Could not remove {}. {e}", p.display()))?;
    }
    Ok(())
}
pub(super) fn matches(dir: &Path, files: &BTreeMap<String, String>) -> bool {
    files.iter().all(|(file, text)| {
        read(&dir.join(file))
            .is_some_and(|old| old == *text || old.replacen("X-HappyBotRust=yes\n", "", 1) == *text)
    })
}
/// Run `systemctl --user ARGS`; `(ok, message)`.
pub(super) fn systemctl(args: &[&str]) -> (bool, String) {
    let Some(program) = files::program("systemctl") else {
        return (false, "systemctl is not installed".into());
    };
    let child = Command::new(program)
        .arg("--user")
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn();
    let mut child = match child {
        Ok(c) => c,
        Err(e) => return (false, e.to_string()),
    };
    let deadline = Instant::now() + Duration::from_secs(30);
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return (false, "systemctl did not finish in 30 seconds".into());
            }
        }
    };
    let mut message = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.by_ref().take(64 * 1024).read_to_string(&mut message);
    }
    (status.success(), message.trim().to_owned())
}

/// SHA-1 (FIPS 180-4). Used only to reproduce the reference's routine unit
/// identifiers, never for security.
pub(super) fn sha1(data: &[u8]) -> [u8; 20] {
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];
    let mut msg = data.to_vec();
    let bits = (data.len() as u64).wrapping_mul(8);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bits.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 80];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..80 {
            w[i] = (w[i - 3] ^ w[i - 8] ^ w[i - 14] ^ w[i - 16]).rotate_left(1);
        }
        let [mut a, mut b, mut c, mut d, mut e] = h;
        for (i, wi) in w.iter().enumerate() {
            let (f, k) = match i {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC),
                _ => (b ^ c ^ d, 0xCA62C1D6),
            };
            let t = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(*wi);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = t;
        }
        for (x, y) in h.iter_mut().zip([a, b, c, d, e]) {
            *x = x.wrapping_add(y);
        }
    }
    let mut out = [0u8; 20];
    for (i, v) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&v.to_be_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sha1_vectors() {
        assert_eq!(
            store::hex(&sha1(b"abc")),
            "a9993e364706816aba3e25717850c26c9cd0d89d"
        );
        assert_eq!(
            store::hex(&sha1(&[b'a'; 1000])),
            "291e9a6c66994949b57ba5e650361e98fc36b1ba"
        );
        assert_eq!(&store::hex(&sha1(b"Theresa gift reminder"))[..6], "4f4d78");
    }
    #[test]
    fn quoting_and_names() {
        assert_eq!(
            quote_exec("50% of $HOME \"x\"\\\n"),
            r#""50%% of $$HOME \"x\"\\\n""#
        );
        assert_eq!(unit_name("routine", "a b.c"), "happy-bot-routine-a-b-c");
        assert_eq!(
            device_unit("/dev/disk/by-label/My Disk.x"),
            "dev-disk-by\\x2dlabel-My\\x20Disk.x.device"
        );
        assert_eq!(device_unit("/dev/.hidden"), "dev-\\x2ehidden.device");
    }
    #[test]
    fn device_and_path_units() {
        let w = Wanted {
            description: "A 100% routine".into(),
            command: vec!["/bin/hb".into(), "ask".into()],
            trigger: "device",
            value: "dev-sdb1.device".into(),
        };
        let files = render("happy-bot-routine-x", &w).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(
            files["happy-bot-routine-x.service"],
            "[Unit]\nDescription=A 100%% routine\nX-HappyBot=yes\nAfter=dev-sdb1.device\n\n[Service]\nType=oneshot\nExecStart=\"/bin/hb\" \"ask\"\n\n[Install]\nWantedBy=dev-sdb1.device\n"
        );
        let mut p = w.clone();
        p.trigger = "path";
        p.value = "/home/a b\\".into();
        assert!(render("n", &p).unwrap()["n.path"].contains("PathChanged=/home/a b\\/.\n"));
        p.value = "relative".into();
        assert!(render("n", &p).is_err());
    }
    #[test]
    fn owned_needs_marker_and_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        fs::write(p.join("happy-bot-routine-a.timer"), "X-HappyBot=yes\n").unwrap();
        fs::write(p.join("happy-bot-routine-a.service"), "X-HappyBot=yes\n").unwrap();
        fs::write(p.join("happy-bot-routine-b.timer"), "[Unit]\n").unwrap();
        fs::write(p.join("happy-bot-reminder-c.timer"), "X-HappyBot=yes\n").unwrap();
        fs::create_dir(p.join("happy-bot-routine-a.service.d")).unwrap();
        let found = owned(p, "routine");
        assert_eq!(found.keys().collect::<Vec<_>>(), ["happy-bot-routine-a"]);
        assert_eq!(found["happy-bot-routine-a"].len(), 2);
    }
}
