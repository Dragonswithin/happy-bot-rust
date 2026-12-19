#!/usr/bin/python3 -IB
"""Deterministic stand-ins for desktop device utilities in the system tool contract tests.

``tests/contract/system_tools.rs`` links this file into a temporary ``bin`` folder under each
utility's name (nmcli, pactl, wpctl, bluetoothctl, kscreen-doctor, kreadconfig6, kwriteconfig6,
plasma-apply-cursortheme, plasma-apply-colorscheme, lpstat, lpoptions, cancel, lsblk, udisksctl,
yt-dlp, wl-copy, wl-paste, qdbus6, xdg-open, kcmshell6). The program name selects the behaviour.
State lives in ``state.json`` beside this file and every call is appended to ``calls.log`` as a
JSON list, so the tests can check readback and the exact arguments. Nothing here touches the real
desktop. Unknown requests exit with status 9. Some state keys make a utility claim success without
changing anything (``wifi_ok`` omits a network, ``stuck``), which exercises the tools' readback.
"""
import json
import os
import sys

ROOT = os.path.dirname(os.path.realpath(__file__))
PROGRAM = os.path.basename(sys.argv[0])
ARGS = sys.argv[1:]
STATE = os.path.join(ROOT, "state.json")
with open(STATE, encoding="utf-8") as handle:
    st = json.load(handle)
LOADED = json.dumps(st)
with open(os.path.join(ROOT, "calls.log"), "a", encoding="utf-8") as handle:
    handle.write(json.dumps([PROGRAM, *ARGS]) + "\n")


def save():
    # A background sound cue can run pactl while a tool's utility writes: read-only calls leave the
    # file alone so they cannot restore stale state, and writes replace it atomically.
    if json.dumps(st) == LOADED:
        return
    with open(f"{STATE}.{os.getpid()}", "w", encoding="utf-8") as handle:
        json.dump(st, handle)
    os.replace(handle.name, STATE)


def done(text="", code=0):
    sys.stdout.write(text)
    save()
    sys.exit(code)


def option(name):
    return ARGS[ARGS.index(name) + 1] if name in ARGS else None


def wpctl():
    if ARGS[:2] == ["get-volume", "@DEFAULT_AUDIO_SOURCE@"]:
        done("Volume: 0.80" + (" [MUTED]" if st["mic_muted"] else "") + "\n")
    if ARGS[:2] == ["set-mute", "@DEFAULT_AUDIO_SOURCE@"]:
        st["mic_muted"] = not st["mic_muted"] if ARGS[2] == "toggle" else ARGS[2] == "1"
        done()


def pactl():
    if ARGS[:2] == ["--format=json", "list"]:
        done(json.dumps(st["pactl"][ARGS[2]]))
    if ARGS[0].startswith("get-default-"):
        done(st["pactl"]["default_" + ARGS[0][12:]] + "\n")
    if ARGS[0].startswith("set-default-"):
        if not st.get("stuck"):
            st["pactl"]["default_" + ARGS[0][12:]] = ARGS[1]
        done()
    if ARGS[0] in ("set-sink-input-volume", "set-sink-input-mute"):
        stream = next(s for s in st["pactl"]["sink-inputs"] if str(s["index"]) == ARGS[1])
        if ARGS[0].endswith("volume"):
            stream["volume"]["front-left"]["value_percent"] = ARGS[2]
        else:
            stream["mute"] = ARGS[2] == "1"
        done()


def nmcli():
    terse = lambda s: s.replace(":", "\\:")
    if ARGS == ["-t", "-f", "WIFI", "radio"]:
        done("enabled\n")
    if ARGS[:6] == ["-t", "-f", "IN-USE,SSID,SIGNAL,SECURITY", "device", "wifi", "list"]:
        done("".join(f"{'*' if n == st['wifi_active'] else ' '}:{terse(n)}:70:WPA2\n" for n in st["wifi"]))
    if ARGS[:3] == ["device", "wifi", "connect"]:
        if ARGS[3] in st["wifi_ok"]:
            st["wifi_active"] = ARGS[3]
        done(f"Device 'wlan0' successfully activated with 'id-{ARGS[3]}'.\n")
    if ARGS == ["-t", "-f", "NAME,TYPE", "connection", "show", "--active"]:
        rows = [f"{terse(st['wifi_active'])}:802-11-wireless"] if st["wifi_active"] else []
        rows += [f"{terse(n)}:vpn" for n, on in st["vpn"].items() if on]
        done("\n".join(rows) + "\n")
    if ARGS == ["-t", "-f", "NAME,TYPE,ACTIVE", "connection", "show"]:
        done("".join(f"{terse(n)}:vpn:{'yes' if on else 'no'}\n" for n, on in st["vpn"].items())
             + "Home:802-11-wireless:yes\n")
    if ARGS[:1] == ["connection"] and ARGS[2] == "id":
        st["vpn"][ARGS[3]] = ARGS[1] == "up"
        done("Connection successfully activated.\n")


def bluetoothctl():
    known = st["bluetooth"]
    if ARGS == ["devices"]:
        done("".join(f"Device {a} {d['name']}\n" for a, d in known.items()))
    if ARGS == ["devices", "Connected"]:
        done("".join(f"Device {a} {d['name']}\n" for a, d in known.items() if d["connected"]))
    if ARGS[0] == "info":
        done("\tPaired: yes\n\tBattery Percentage: 0x50 (80)\n")
    if ARGS[0] in ("connect", "disconnect"):
        known[ARGS[1]]["connected"] = ARGS[0] == "connect"
        done("Connection successful\n" if ARGS[0] == "connect" else "Successful disconnected\n")


def kscreen():
    outputs = st["outputs"]
    if ARGS == ["-j"]:
        done(json.dumps({"outputs": outputs}))
    for step in ARGS:
        _, name, rest = step.split(".", 2)
        output = next(o for o in outputs if o["name"] == name)
        if rest in ("enable", "disable"):
            output["enabled"] = rest == "enable"
        elif rest.startswith("scale."):
            output["scale"] = float(rest[6:])
        elif rest.startswith("mode."):
            output["currentModeId"] = rest[5:]
        elif rest.startswith("rotation."):
            output["rotation"] = {"normal": 1, "left": 2, "inverted": 4, "right": 8}[rest[9:]]
    done()


def kde_key():
    return f"{option('--file')}|{option('--group')}|{option('--key')}"


def kreadconfig():
    done(st["kde"].get(kde_key(), option("--default") or "") + "\n")


def kwriteconfig():
    if "--delete" in ARGS:
        st["kde"].pop(kde_key(), None)
    else:
        st["kde"][kde_key()] = ARGS[-1]
    done()


def cursors():
    if ARGS == ["--list-themes"]:
        done("You have the following cursor themes on your system:\n" + "".join(
            f" * {label} [{ident}]{' (current theme for this Plasma session)' if ident == st['cursor'] else ''}\n"
            for label, ident in st["cursors"]))
    st["cursor"] = ARGS[0]
    done(f"Successfully applied the mouse cursor theme {ARGS[0]}\n")


def colorscheme():
    if ARGS[0] == "--accent-color" and ARGS[1].startswith("#"):
        n = int(ARGS[1][1:], 16)
        st["kde"]["kdeglobals|General|AccentColor"] = f"{n >> 16},{(n >> 8) & 255},{n & 255}"
        done()


def lpstat():
    if ARGS == ["-p", "-d"]:
        done("".join(f"printer {p} is idle.  enabled since Mon\n" for p in st["printers"])
             + f"system default destination: {st['default_printer']}\n")
    if ARGS == ["-d"]:
        done(f"system default destination: {st['default_printer']}\n")
    if ARGS in (["-l", "-o"], ["-o"]):
        done("".join(f"{job}  {owner}  2048  Mon 01 Jan\n" for job, owner in st["jobs"]))


def lpoptions():
    if ARGS[0] == "-d" and ARGS[1] in st["printers"]:
        st["default_printer"] = ARGS[1]
        done()
    done("", 1)


def cancel():
    st["jobs"] = [j for j in st["jobs"] if j[0] != ARGS[0]]
    done()


def walk(devices):
    for device in devices:
        yield device
        yield from walk(device.get("children", []))


def udisksctl():
    device = next(d for d in walk(st["lsblk"]["blockdevices"]) if d["path"] == ARGS[2])
    if ARGS[0] == "mount":
        device["mountpoints"] = [f"/run/media/user/{device.get('label') or 'disk'}"]
        done(f"Mounted {ARGS[2]} at {device['mountpoints'][0]}\n")
    if ARGS[0] == "unmount":
        device["mountpoints"] = [None]
        done(f"Unmounted {ARGS[2]}.\n")
    if ARGS[0] == "power-off":
        st["lsblk"]["blockdevices"] = [d for d in st["lsblk"]["blockdevices"] if d["path"] != ARGS[2]]
        done()


def ytdlp():
    folder = option("-P")
    print("[download]  50.0% of 1.00MiB", flush=True)
    print("[download] 100.0% of 1.00MiB", flush=True)
    path = os.path.join(folder, "Clip.mp3" if "-x" in ARGS else "Clip.webm")
    with open(path, "wb") as handle:
        handle.write(b"media")
    done(path + "\n")


def wlcopy():
    st["clipboard"] = sys.stdin.read()
    done()


HANDLERS = {
    "wpctl": wpctl, "pactl": pactl, "nmcli": nmcli, "bluetoothctl": bluetoothctl, "kscreen-doctor": kscreen,
    "kreadconfig6": kreadconfig, "kwriteconfig6": kwriteconfig, "plasma-apply-cursortheme": cursors,
    "plasma-apply-colorscheme": colorscheme, "lpstat": lpstat, "lpoptions": lpoptions, "cancel": cancel,
    "lsblk": lambda: done(json.dumps(st["lsblk"])), "udisksctl": udisksctl, "yt-dlp": ytdlp,
    "wl-copy": wlcopy, "wl-paste": lambda: done(st["clipboard"]),
    "qdbus6": lambda: done("called " + " ".join(ARGS) + "\n"), "xdg-open": done,
    "kcmshell6": lambda: done("kcm_fonts - Configure user interface fonts\nkcm_mouse - Mouse controls\n"
                              if ARGS == ["--list"] else ""),
}
HANDLERS[PROGRAM]()
sys.exit(9)
