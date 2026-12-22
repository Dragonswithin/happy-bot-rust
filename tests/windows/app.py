"""Use the built Windows app the way a person does, and check what they would see.

    python tests/windows/app.py APP_FOLDER [--pictures FOLDER]

APP_FOLDER holds `bin`, `libexec` and `share`, with Qt beside the app or on the
PATH. The script starts the app, presses its shortcut, types, and judges the
windows on the screen, the clipboard and the login entry. It needs a desktop
session nobody else is using, because it takes the keyboard and the clipboard.
Only the standard library is used.

Happy Bot keeps its files in a temporary folder here (`LOCALAPPDATA`), and no
model is contacted. Two things belong to the real user account: the login entry
and the light or dark appearance. The script refuses to run where Happy Bot
starts at login already, and puts both back at the end, also after a failure.

`--pictures` keeps a picture of the screen for each stage, for a person to look
at. Prints PASS or FAIL per check and exits with 1 if one failed.
"""

import argparse
import contextlib
import ctypes
from ctypes import wintypes
import json
import os
from pathlib import Path
import struct
import subprocess
import tempfile
import time
import traceback
import urllib.error
import urllib.request
import winreg
import zlib

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32")
kernel32 = ctypes.WinDLL("kernel32")

BUTTON, BAR, SETTINGS = "Happy Bot", "Search with Happy Bot", "Happy Bot Settings"
CONSOLES = {"ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"}
RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"
CHOICE = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
THEME = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
KEYS = {"ctrl": 0x11, "alt": 0x12, "shift": 0x10, "space": 0x20, "enter": 0x0D, "esc": 0x1B, "f9": 0x78}


# --- Windows -----------------------------------------------------------------

class Keyboard(ctypes.Structure):
    _fields_ = [("key", wintypes.WORD), ("scan", wintypes.WORD), ("flags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("extra", ctypes.c_size_t)]


class Input(ctypes.Structure):
    # The union's largest member is the mouse's, 32 bytes on 64-bit Windows.
    class Kind(ctypes.Union):
        _fields_ = [("keyboard", Keyboard), ("size", ctypes.c_byte * 32)]
    _fields_ = [("type", wintypes.DWORD), ("kind", Kind)]


def send(key, scan, flags):
    event = Input(type=1)
    event.kind.keyboard = Keyboard(key, scan, flags, 0, 0)
    if user32.SendInput(1, ctypes.byref(event), ctypes.sizeof(event)) != 1:
        raise OSError("Windows did not accept a key press")


def press(combination):
    keys = [KEYS[name] for name in combination.split("+")]
    for key in keys:
        send(key, user32.MapVirtualKeyW(key, 0), 0)
    for key in reversed(keys):
        send(key, user32.MapVirtualKeyW(key, 0), 2)


def write(text):
    for letter in text:
        send(0, ord(letter), 4)
        send(0, ord(letter), 4 | 2)


class Window:
    def __init__(self, handle):
        self.handle = handle
        text = ctypes.create_unicode_buffer(256)
        user32.GetWindowTextW(handle, text, 256)
        self.title = text.value
        user32.GetClassNameW(handle, text, 256)
        self.kind = text.value
        area = wintypes.RECT()
        user32.GetWindowRect(handle, ctypes.byref(area))
        self.left, self.top, self.right, self.bottom = area.left, area.top, area.right, area.bottom
        self.width, self.height = self.right - self.left, self.bottom - self.top

    @property
    def active(self):
        return user32.GetForegroundWindow() == self.handle


def windows():
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def visit(handle, _):
        if user32.IsWindowVisible(handle):
            found.append(Window(handle))
        return True
    user32.EnumWindows(visit, 0)
    return found


def shown(title):
    """The app's visible window with this title. Windows adds the app's name to some titles."""
    return next((w for w in windows() if w.kind.startswith("Qt") and w.title in (title, f"{title} - Happy Bot")), None)


def until(look, seconds=15):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if value := look():
            return value
        time.sleep(0.05)
    return look()


def desk():
    """The screen without its taskbar."""
    area = wintypes.RECT()
    user32.SystemParametersInfoW(0x30, 0, ctypes.byref(area), 0)
    return area


def pixels(left, top, width, height):
    """A part of the screen as rows of blue, green, red and an unused byte."""
    user32.GetDC.restype = gdi32.CreateCompatibleDC.restype = gdi32.CreateCompatibleBitmap.restype = ctypes.c_void_p
    screen = ctypes.c_void_p(user32.GetDC(None))
    memory = ctypes.c_void_p(gdi32.CreateCompatibleDC(screen))
    bitmap = ctypes.c_void_p(gdi32.CreateCompatibleBitmap(screen, width, height))
    gdi32.SelectObject(memory, bitmap)
    gdi32.BitBlt(memory, 0, 0, width, height, screen, left, top, 0x40CC0020)  # with layered windows
    header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    data = ctypes.create_string_buffer(width * height * 4)
    gdi32.GetDIBits(memory, bitmap, 0, height, data, ctypes.create_string_buffer(header), 0)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(memory)
    user32.ReleaseDC(None, screen)
    return data.raw


def picture(folder, name):
    if folder is None:
        return
    width, height = user32.GetSystemMetrics(0), user32.GetSystemMetrics(1)
    raw = pixels(0, 0, width, height)
    colors = bytearray(width * height * 3)
    colors[0::3], colors[1::3], colors[2::3] = raw[2::4], raw[1::4], raw[0::4]
    row = width * 3
    lines = b"".join(b"\0" + colors[y * row:(y + 1) * row] for y in range(height))

    def chunk(kind, body):
        return struct.pack(">I", len(body)) + kind + body + struct.pack(">I", zlib.crc32(kind + body))
    (folder / f"{name}.png").write_bytes(
        b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
        + chunk(b"IDAT", zlib.compress(lines)) + chunk(b"IEND", b""))


def brightness(window):
    """The mean lightness of the middle of a window, from 0 to 255."""
    raw = pixels(window.left + window.width // 4, window.top + window.height // 4, window.width // 2, window.height // 2)
    count = len(raw) // 4
    return (sum(raw[0::4]) + sum(raw[1::4]) + sum(raw[2::4])) / (3 * count)


def clipboard():
    kernel32.GlobalLock.restype = user32.GetClipboardData.restype = ctypes.c_void_p
    kernel32.GlobalLock.argtypes = kernel32.GlobalUnlock.argtypes = [ctypes.c_void_p]
    if not user32.OpenClipboard(None):
        return None
    try:
        data = user32.GetClipboardData(13)
        if not data:
            return None
        text = ctypes.wstring_at(kernel32.GlobalLock(data))
        kernel32.GlobalUnlock(data)
        return text
    finally:
        user32.CloseClipboard()


def registry(key, name):
    try:
        with winreg.OpenKey(winreg.HKEY_CURRENT_USER, key) as opened:
            return winreg.QueryValueEx(opened, name)
    except FileNotFoundError:
        return None


def change(key, name, value):
    """Writes (value, type) as `registry` returns it, or removes the entry for None."""
    with winreg.CreateKeyEx(winreg.HKEY_CURRENT_USER, key, access=winreg.KEY_SET_VALUE) as opened:
        if value is not None:
            winreg.SetValueEx(opened, name, 0, value[1], value[0])
        else:
            with contextlib.suppress(FileNotFoundError):
                winreg.DeleteValue(opened, name)


def appearance(value):
    change(THEME, "AppsUseLightTheme", value)
    # Settings tells every window the same way.
    user32.SendMessageTimeoutW(0xFFFF, 0x1A, 0, ctypes.c_wchar_p("ImmersiveColorSet"), 2, 1000, None)


# --- Happy Bot ---------------------------------------------------------------

class App:
    def __init__(self, folder, storage):
        self.ui = folder / "libexec" / "happy-bot-ui.exe"
        self.client = folder / "bin" / "happy-bot.exe"
        self.session = storage / "Happy Bot" / "Session"
        self.environment = {**os.environ, "LOCALAPPDATA": str(storage)}
        self.process = None
        settings = storage / "Happy Bot" / "Settings"
        settings.mkdir(parents=True)
        (settings / "config.json").write_text(json.dumps({
            "ui": {"first_run_skipped": True, "robot_mascot": False},
            "models": {"none": {"model": "none", "provider": "openai_compatible", "base_url": "http://127.0.0.1:9/v1"}},
        }), encoding="utf-8")

    def start(self, **extra):
        self.process = subprocess.Popen([self.ui, "start"], env={**self.environment, **extra})
        return until(lambda: shown(BUTTON), 40)

    def open(self, view):
        return subprocess.run([self.ui, view], env=self.environment, timeout=30).returncode

    def quit(self):
        if self.process:
            self.process.kill()
            self.process.wait(10)
            self.process = None

    def command(self, *words):
        return subprocess.run([self.client, *words], env=self.environment, timeout=60,
                              capture_output=True, text=True)

    def ask(self, method, path, body=None):
        about = json.loads((self.session / "daemon.json").read_text(encoding="utf-8"))
        token = (self.session / "token").read_text(encoding="utf-8").strip()
        request = urllib.request.Request(
            about["base_url"] + path, method=method, data=None if body is None else json.dumps(body).encode(),
            headers={"Authorization": f"Bearer {token}", "Content-Type": "application/json"})
        try:
            with urllib.request.urlopen(request, timeout=20) as answer:
                return json.load(answer)
        except urllib.error.HTTPError as refused:
            return json.load(refused)


class Checks:
    def __init__(self, pictures):
        self.pictures = pictures
        self.failed = 0

    def __call__(self, name, passed, detail=""):
        print(f"{'PASS' if passed else 'FAIL'} {name}{'' if passed else f': {detail}'}", flush=True)
        if not passed:
            self.failed += 1
            picture(self.pictures, "failed-" + "".join(c if c.isalnum() else "-" for c in name))
        return passed


def opens(combination, seconds=1.0):
    """Presses the shortcut once and gives the bar time to come up with the keyboard."""
    press(combination)
    return until(lambda: (w := shown(BAR)) and w.active and w, seconds)


def search_bar(app, check, scale=1.0):
    # The app knows its shortcut only after the first answer from the daemon.
    bar = until(lambda: opens("ctrl+alt+space"))
    if not check("the shortcut opens the search bar, ready to type", bool(bar), [w.title for w in windows()]):
        return
    area = desk()
    check("the bar is centred above the taskbar",
          abs((bar.left + bar.right) - (area.left + area.right)) <= 4 and 0 <= area.bottom - bar.bottom <= 40 * scale,
          (bar.left, bar.right, bar.bottom, area.right, area.bottom))
    write("1200*3")
    check("results grow above the field", until(lambda: (w := shown(BAR)) and w.height >= bar.height + 40 * scale),
          bar.height)
    time.sleep(0.5)
    picture(check.pictures, f"results-{scale}")
    return bar


def scenario(app, check):
    before = {w.handle for w in windows() if w.kind in CONSOLES}
    button = app.start()
    if not check("starting shows the floating button", bool(button), [w.title for w in windows()]):
        return
    check("the button leaves the keyboard where it was", not button.active)
    check("the daemon runs", app.ask("GET", "/app").get("running") is True, app.ask("GET", "/app"))

    bar = search_bar(app, check)
    if bar:
        press("enter")
        check("Enter copies the answer", until(lambda: clipboard() in ("3600", "3,600")), clipboard())
        check("and closes the bar", until(lambda: not shown(BAR)))
        opens("ctrl+alt+space", 5)
        press("esc")
        check("Escape closes the bar", until(lambda: not shown(BAR)))
        opens("ctrl+alt+space", 5)

    check("a second start hands over to the first", app.open("settings") == 0)
    page = until(lambda: shown(SETTINGS))
    check("and shows Settings", bool(page), [w.title for w in windows()])
    check("a click elsewhere closes the bar", until(lambda: not shown(BAR)))
    if page:
        time.sleep(2)
        light = until(lambda: (value := brightness(shown(SETTINGS))) > 180 and value, 5)
        check("Settings are light on a light desktop", bool(light), brightness(shown(SETTINGS)))
        picture(check.pictures, "settings-light")
        appearance((0, winreg.REG_DWORD))
        dark = until(lambda: brightness(shown(SETTINGS)) < 90, 10)
        check("they turn dark together with Windows", dark, brightness(shown(SETTINGS)))
        picture(check.pictures, "settings-dark")
        appearance((1, winreg.REG_DWORD))
        check("and light again", until(lambda: brightness(shown(SETTINGS)) > 180, 10), brightness(shown(SETTINGS)))
        user32.PostMessageW(page.handle, 0x10, 0, 0)
        check("closing Settings leaves the app running",
              until(lambda: not shown(SETTINGS)) and app.process.poll() is None and bool(shown(BUTTON)))

    app.ask("POST", "/ui", {"changes": {"search_shortcut": "Ctrl+Shift+F9"}})
    check("a changed shortcut works", until(lambda: opens("ctrl+shift+f9"), 20))
    press("esc")
    until(lambda: not shown(BAR))
    check("and the old one no longer does", not opens("ctrl+alt+space", 1.5))

    app.ask("POST", "/app", {"autostart": True})
    entry = registry(RUN, "Happy Bot")
    check("the login entry starts this app", entry is not None and entry[0].lower() == f'"{app.ui}" start'.lower(), entry)
    change(CHOICE, "Happy Bot", (b"\x03" + bytes(11), winreg.REG_BINARY))
    check("a program turned off in Windows' settings counts as off", app.ask("GET", "/app")["autostart"] is False)
    refused = app.ask("POST", "/app", {"autostart": True})
    check("and the app says where to turn it on", "Startup" in refused.get("error", ""), refused)
    change(CHOICE, "Happy Bot", None)
    app.ask("POST", "/app", {"autostart": False})
    check("the login entry can be removed", registry(RUN, "Happy Bot") is None, registry(RUN, "Happy Bot"))

    app.quit()
    check("the app starts at 150 %", bool(app.start(QT_SCALE_FACTOR="1.5")))
    app.ask("POST", "/ui", {"changes": {"search_shortcut": "Ctrl+Alt+Space", "robot_mascot": True}})
    large = search_bar(app, check, 1.5)
    if bar and large:
        # The unit of every size follows the height of the font, which is rounded.
        check("the bar grows with the scale", 1.25 <= large.width / bar.width <= 1.75, (bar.width, large.width))

    consoles = [w.title for w in windows() if w.kind in CONSOLES and w.handle not in before]
    check("no console window opened", not consoles, consoles)
    app.quit()
    stopped = app.command("stop")
    check("`happy-bot stop` ends the daemon", stopped.returncode == 0 and app.command("status").returncode != 0,
          stopped.stderr)
    check("and is content when none runs", app.command("stop").returncode == 0)


def main():
    arguments = argparse.ArgumentParser(description="Use the built Windows app and check what it shows.")
    arguments.add_argument("app", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("--pictures", type=Path)
    options = arguments.parse_args()
    if registry(RUN, "Happy Bot") or registry(CHOICE, "Happy Bot"):
        raise SystemExit("Happy Bot starts at login for this account. Run this on a test account.")
    if options.pictures:
        options.pictures.mkdir(parents=True, exist_ok=True)
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    check = Checks(options.pictures)
    theme = registry(THEME, "AppsUseLightTheme")
    appearance((1, winreg.REG_DWORD))
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as storage:
        app = App(options.app, Path(storage).resolve())
        try:
            scenario(app, check)
        except Exception:
            check("the scenario ran to its end", False, traceback.format_exc())
        finally:
            app.quit()
            app.command("stop")
            change(CHOICE, "Happy Bot", None)
            change(RUN, "Happy Bot", None)
            appearance(theme)
    raise SystemExit(1 if check.failed else 0)


if __name__ == "__main__":
    main()
