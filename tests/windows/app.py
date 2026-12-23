"""Use the built Windows app the way a person does, and check what they would see.

    python tests/windows/app.py APP_FOLDER [--pictures FOLDER]

APP_FOLDER holds `bin`, `libexec` and `share`, with Qt beside the app or on the
PATH. The script starts the app, presses its shortcut, types, and judges the
windows on the screen, the clipboard and the login entry. It also finds and opens
a document of its own below the user's Documents folder, a program and a settings
page. It needs a desktop session nobody else is using, because it takes the
keyboard and the clipboard. Only the standard library is used.

Happy Bot's model is a small server in this script (`Model`), so nothing leaves
the computer. Everything else is the real user account's: Happy Bot's folder, the
login entry and the light or dark appearance. Windows gives a program with a
folder of its own (`LOCALAPPDATA`) only a part of the Start menu. The script
refuses to run where Happy Bot has files or starts at login. At the end, also
after a failure, it deletes its files and its document and puts the rest back. Windows keeps an entry for it in its list of recent files,
and Happy Bot's name among the programs that may show notifications.

`--pictures` keeps a picture of the screen for each stage, for a person to look
at. Prints PASS or FAIL per check and exits with 1 if one failed. SKIP names what
this Windows does not have, such as a search index that is switched off.
"""

import argparse
import contextlib
import ctypes
from ctypes import wintypes
import http.server
import json
import os
from pathlib import Path
import shutil
import struct
import subprocess
import sys
import tempfile
import threading
import time
import traceback
import urllib.error
import urllib.parse
import urllib.request
import winreg
import zlib

user32 = ctypes.WinDLL("user32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32")
kernel32 = ctypes.WinDLL("kernel32")

BUTTON, BAR, SETTINGS = "Happy Bot", "Search with Happy Bot", "Happy Bot Settings"
CONSOLES = {"ConsoleWindowClass", "CASCADIA_HOSTING_WINDOW_CLASS"}
PANEL = "Windows.UI.Core.CoreWindow"
RUN = r"Software\Microsoft\Windows\CurrentVersion\Run"
CHOICE = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
# Programs that change nothing when they open. Servers lack some of them.
PROGRAMS = ("Notepad", "Paint", "Character Map", "Calculator", "WordPad", "Resource Monitor", "System Information")
STORAGE = Path(os.environ["LOCALAPPDATA"], "Happy Bot")
THEME = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize"
KEYS = {"win": 0x5B, "ctrl": 0x11, "alt": 0x12, "shift": 0x10, "space": 0x20, "t": 0x54, "enter": 0x0D, "esc": 0x1B, "f9": 0x78}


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

class Model(http.server.ThreadingHTTPServer):
    """Answers like a model service. A request with "remind" makes it set a reminder in
    one minute, and one with "patience" waits until `go` is set."""

    def __init__(self):
        super().__init__(("127.0.0.1", 0), ModelAnswer)
        self.asked = []
        self.go = threading.Event()
        threading.Thread(target=self.serve_forever, daemon=True).start()


class ModelAnswer(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_error(404)

    def do_POST(self):
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        last = body["messages"][-1]
        self.server.asked.append(str(last.get("content")))
        if "patience" in str(last.get("content")):
            self.server.go.wait(120)
        if last["role"] == "user" and "remind" in str(last["content"]):
            function = {"name": "set_reminder", "arguments": json.dumps({"text": "Feed the quokka", "in_minutes": 1})}
            choice = {"delta": {"tool_calls": [{"index": 0, "id": "one", "function": function}]},
                      "finish_reason": "tool_calls"}
        else:
            choice = {"delta": {"content": "The quokka is well."}, "finish_reason": "stop"}
        row = json.dumps({"choices": [choice], "usage": {"prompt_tokens": 9, "completion_tokens": 9}})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.wfile.write(f"data: {row}\n\ndata: [DONE]\n\n".encode())

    def log_message(self, *_):
        pass


class App:
    def __init__(self, folder, model):
        self.ui = folder / "libexec" / "happy-bot-ui.exe"
        self.client = folder / "bin" / "happy-bot.exe"
        self.session = STORAGE / "Session"
        self.process = None
        self.log = Path(tempfile.gettempdir(), f"happy-bot-check-{os.getpid()}.txt")
        settings = STORAGE / "Settings"
        settings.mkdir(parents=True)
        (settings / "config.json").write_text(json.dumps({
            "ui": {"first_run_skipped": True, "robot_mascot": False},
            "models": {"test": {"model": "test", "provider": "openai_compatible", "base_url": f"http://127.0.0.1:{model.server_port}/v1"}},
        }), encoding="utf-8")

    def start(self, **extra):
        # What Qt says about the app's pages, which has no other place without a console.
        with open(self.log, "ab") as log:
            self.process = subprocess.Popen([self.ui, "start"], stderr=log,
                                            env={**os.environ, "QT_FORCE_STDERR_LOGGING": "1", **extra})
        return until(lambda: shown(BUTTON), 40)

    def open(self, view):
        return subprocess.run([self.ui, view], timeout=30).returncode

    def quit(self):
        if self.process:
            self.process.kill()
            self.process.wait(10)
            self.process = None
        with contextlib.suppress(OSError):
            self.log.unlink(missing_ok=True)

    def command(self, *words):
        return subprocess.run([self.client, *words], timeout=60, capture_output=True, text=True)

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


def closes():
    """Closes the search bar. Escape clears typed text first, and the shortcut would open a closed bar."""
    return until(lambda: press("esc") or until(lambda: not shown(BAR), 1))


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


def over_start(check):
    """Windows gives the keyboard to no other program while Start is open."""
    def panel():
        # Not among `windows`, because Windows does not list its panels.
        kind = ctypes.create_unicode_buffer(256)
        user32.GetClassNameW(wintypes.HWND(user32.GetForegroundWindow()), kind, 256)
        return kind.value == PANEL
    press("win")
    if until(panel, 5):
        # How soon after opening makes a difference, and so does what had the keyboard before.
        worked = []
        for pause in (0, 0.1, 0.3, 0.8):
            time.sleep(pause)
            worked.append(bool(opens("ctrl+alt+space", 3)))
            closes()
            press("win+t")  # the taskbar
            time.sleep(0.5)
            press("win")
            until(panel, 5)
        check("the shortcut also works while Start is open", all(worked), worked)
        press("esc")
        until(lambda: not panel())
    elif "WINEPREFIX" in os.environ or sys.getwindowsversion().product_type != 1:
        print("SKIP the Start menu does not open here", flush=True)
    else:
        check("Start opens", False)


def opened(check, name, matches, close=True):
    """Whether another program's window came to the front. It is closed again."""
    window = until(lambda: next((w for w in windows() if w.active and not w.kind.startswith("Qt") and matches(w)), None))
    front = [(w.title, w.kind) for w in windows() if w.active]
    check(name, bool(window), front)
    if window and close:
        user32.PostMessageW(window.handle, 0x10, 0, 0)
        until(lambda: all(w.handle != window.handle for w in windows()), 5)


def enter(text, ready):
    """Types into a fresh search bar and presses Enter once the daemon knows the answer."""
    until(lambda: opens("ctrl+alt+space"))
    write(text)
    until(ready)
    time.sleep(1.5)
    press("enter")


def start_menu():
    """The names Windows itself gives for the programs in the Start menu."""
    listing = subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                              "[Console]::OutputEncoding = [Text.Encoding]::UTF8; (Get-StartApps).Name"],
                             capture_output=True, encoding="utf-8", timeout=60,
                             creationflags=subprocess.CREATE_NO_WINDOW)
    return sorted(set(listing.stdout.splitlines()))


def finding(app, check):
    def files(text):
        return [hit["location"] for hit in app.ask("GET", "/search?q=" + urllib.parse.quote(text)).get("hits", [])]

    def quick(text):
        return app.ask("GET", "/quick?q=" + urllib.parse.quote(text)).get("results", [])

    documents = Path.home() / "Documents"
    documents.mkdir(exist_ok=True)
    with tempfile.TemporaryDirectory(dir=documents, prefix="Happy Bot check ", ignore_cleanup_errors=True) as folder:
        word = f"Quokka{os.getpid()}"
        document, second = Path(folder, f"{word} notes.txt"), Path(folder, "Second.txt")
        document.write_text("A test file of Happy Bot.", encoding="utf-8")
        second.write_text(f"It mentions {word}x.", encoding="utf-8")
        concealed = Path(folder, f"{word} hidden.txt")
        concealed.write_text("Windows' own lists leave it out.", encoding="utf-8")
        kernel32.SetFileAttributesW(str(concealed), 2)
        choices = app.ask("POST", "/search/choices", {"role": "file_search"}).get("choices", [])
        offered = [choice["id"] for choice in choices]
        check("a search through the folders is offered", "builtin:folders" in offered, offered)
        used = app.ask("POST", "/search/use", {"role": "file_search", "choice": "builtin:folders"})
        check("and can be chosen", used.get("ok") is True, used)
        enter(word, lambda: files(word))
        opened(check, "Enter opens the found document in front", lambda w: word in w.title)
        check("a hidden file is not offered", str(concealed) not in files(word), files(word))
        if "builtin:windows" in offered:
            used = app.ask("POST", "/search/use", {"role": "file_search", "choice": "builtin:windows"})
            check("Windows Search can be chosen", used.get("ok") is True, used)
            check("it finds a new document by its name", until(lambda: files(word)[:1] == [str(document)], 90), files(word))
            check("but no hidden one", str(concealed) not in files(word), files(word))
            check("and another by a word in it", until(lambda: str(second) in files(f"{word}x"), 60), files(f"{word}x"))
        else:
            print("SKIP Windows Search does not run here", flush=True)

        app.ask("POST", "/quick/activate", {"action": {"type": "reveal", "target": str(document)}})
        opened(check, "a document can be shown in its folder", lambda w: Path(folder).name in w.title)
        if "WINEPREFIX" in os.environ:
            print("SKIP Wine has no Start menu, no Settings and no usable list of recent files", flush=True)
            return
        ctypes.WinDLL("shell32").SHAddToRecentDocs(3, ctypes.c_wchar_p(str(second)))

        def recent():
            return [row.get("location") for row in app.ask("GET", "/quick/recent").get("results", [])]
        check("what other programs opened is offered too", until(lambda: str(second) in recent()), recent())

    listed = start_menu()
    program = next((name for name in PROGRAMS if name in listed), None)
    if not check("the Start menu has a program to try", bool(program), listed):
        return
    word = program.lower()

    def found():
        return any(row["title"] == program for row in quick(word))

    def programs():
        """What Happy Bot finds, by the names Windows gives, for a failure."""
        return [name for name in listed
                if any(row["title"] == name and row["subtitle"] == "Application" for row in quick(name.lower()))]
    if not check("programs of the Start menu are found", found(), (program, len(listed))):
        print(f"     found: {programs()}", flush=True)
    enter(word, lambda: quick(word))
    opened(check, "Enter starts the program in front", lambda w: program in w.title)
    until(lambda: opens("ctrl+alt+space"))
    write(word[:2])
    time.sleep(3)
    picture(check.pictures, "programs")
    missing = [line for line in app.log.read_text(encoding="utf-8", errors="replace").splitlines()
               if "Failed to get image" in line]
    check("programs show their own icons", not missing, missing[:3])
    closes()
    enter("bluetooth", lambda: quick("bluetooth"))
    opened(check, "a settings page opens in front", lambda w: w.kind == "ApplicationFrameWindow")


def notifications():
    """The texts of Happy Bot's notifications that Windows still lists."""
    listing = subprocess.run(["powershell.exe", "-NoProfile", "-Command",
                              "[Console]::OutputEncoding = [Text.Encoding]::UTF8;"
                              "$null = [Windows.UI.Notifications.ToastNotificationManager, Windows.UI.Notifications,"
                              " ContentType = WindowsRuntime];"
                              "[Windows.UI.Notifications.ToastNotificationManager]::History"
                              ".GetHistory('HappyBot.Assistant') | ForEach-Object { $_.Content.GetXml() }"],
                             capture_output=True, encoding="utf-8", timeout=60,
                             creationflags=subprocess.CREATE_NO_WINDOW)
    return listing.stdout


def alone(app, model, check):
    """What Happy Bot does by itself: reminders, and routines by time and by folder."""
    check("no search asked the model", not model.asked, model.asked)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        settings = app.ask("GET", "/settings")["settings"]
        settings["routines"] = {
            "By time": {"request": "Look after it on time", "schedule": "*:*:0/20"},
            "By folder": {"request": "Look after the folder", "watch_folder": str(Path(folder).resolve())}}
        saved = app.ask("PUT", "/settings", {"settings": settings})
        check("routines can be saved", saved.get("ok") is True and not saved.get("warning"), saved)
        done = app.command("ask", "Please remind me of the quokka")
        check("the assistant answers in a terminal", "The quokka is well." in done.stdout, (done.stdout, done.stderr))
        check("a reminder waits", len(app.ask("GET", "/reminders").get("reminders", [])) == 1, app.ask("GET", "/reminders"))
        check("a routine starts on time", until(lambda: any("on time" in text for text in model.asked), 60), model.asked)
        time.sleep(6)
        check("a folder without a change starts nothing", not any("the folder" in t for t in model.asked), model.asked)
        Path(folder, "new.txt").write_text("new", encoding="utf-8")
        check("a changed one starts its routine", until(lambda: any("the folder" in t for t in model.asked), 30), model.asked)
        if "WINEPREFIX" in os.environ:
            print("SKIP Wine has no notifications", flush=True)
        else:
            check("the result comes as a notification", until(lambda: "The quokka is well." in notifications(), 20),
                  notifications())
            check("the reminder arrives", until(lambda: "Feed the quokka" in notifications(), 90), notifications())
            picture(check.pictures, "reminder")
            check("and is done", until(lambda: app.ask("GET", "/reminders").get("reminders") == []), app.ask("GET", "/reminders"))
        settings["routines"] = {}
        app.ask("PUT", "/settings", {"settings": settings})


def scenario(app, model, check):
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
        over_start(check)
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

    finding(app, check)
    alone(app, model, check)

    app.ask("POST", "/ui", {"changes": {"search_shortcut": "Ctrl+Shift+F9"}})
    check("a changed shortcut works", until(lambda: opens("ctrl+shift+f9"), 20))
    closes()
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
    # What Setup does before it replaces the programs.
    closes()
    until(lambda: opens("ctrl+alt+space"))
    refused = app.command("quit")
    check("an open search bar keeps an update away", refused.returncode != 0 and "unfinished" in refused.stderr
          and app.process.poll() is None, (refused.stdout, refused.stderr))
    closes()
    ended = until(lambda: (done := app.command("quit")).returncode == 0 and done, 10)
    check("`happy-bot quit` ends app and daemon", ended and json.loads(ended.stdout).get("app") is True
          and app.process.wait(1) == 0 and app.command("status").returncode != 0, ended)
    check("and is content when nothing runs", app.command("quit").returncode == 0)
    app.command("start")
    stopped = app.command("stop")
    check("`happy-bot stop` ends the daemon", stopped.returncode == 0 and app.command("status").returncode != 0,
          stopped.stderr)
    check("and is content when none runs", app.command("stop").returncode == 0)


def begin(pictures):
    """Only where Happy Bot has nothing to lose. Returns the checks."""
    if STORAGE.exists() or registry(RUN, "Happy Bot") or registry(CHOICE, "Happy Bot"):
        raise SystemExit("This account uses Happy Bot. Run this on a test account.")
    if pictures:
        pictures.mkdir(parents=True, exist_ok=True)
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
    return Checks(pictures)


def main():
    arguments = argparse.ArgumentParser(description="Use the built Windows app and check what it shows.")
    arguments.add_argument("app", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("--pictures", type=Path)
    options = arguments.parse_args()
    check = begin(options.pictures)
    theme = registry(THEME, "AppsUseLightTheme")
    appearance((1, winreg.REG_DWORD))
    model = Model()
    app = App(options.app, model)
    try:
        scenario(app, model, check)
    except Exception:
        check("the scenario ran to its end", False, traceback.format_exc())
    finally:
        app.quit()
        app.command("stop")
        change(CHOICE, "Happy Bot", None)
        change(RUN, "Happy Bot", None)
        appearance(theme)
        # `begin` made sure that this folder is the script's own.
        shutil.rmtree(STORAGE, ignore_errors=True)
    raise SystemExit(1 if check.failed else 0)


if __name__ == "__main__":
    main()
