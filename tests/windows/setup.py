"""Install, update, take back and remove Happy Bot with its real Setup, and check the results.

    python tests/windows/setup.py PACKAGE [--setup FILE] [--cache FOLDER] [--pictures FOLDER]

PACKAGE is the folder of desktop/windows/package.py. FILE is the Setup that
desktop/windows/installer.py made of it. Without it the script makes one. For the
update it makes two more from changed copies: one that counts as a newer build, and
one whose daemon cannot start.

Everything happens in the real user account, as it does for a person: programs,
Start menu, login entry and Happy Bot's folder. So it refuses to run where Happy Bot
is installed or was used, and at the end, also after a failure, it uninstalls and
deletes what is left. It needs a desktop session and takes the keyboard. The model
is the one of app.py, and nothing leaves the computer except the download of Inno
Setup if the cache lacks it.

Prints PASS or FAIL per check like app.py, and exits with 1 if one failed.
"""

import argparse
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import traceback
import winreg

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parents[1] / "desktop" / "windows")]
import app as desk  # noqa: E402
import installer  # noqa: E402

PROGRAMS = Path(os.environ["LOCALAPPDATA"], "Programs", "Happy Bot")
SETUPS = PROGRAMS / "setups"
ENTRY = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\{0590D4AB-EBC9-485F-A4C6-7F038A342501}_is1"
IDENTITY = r"Software\Classes\AppUserModelId\HappyBot.Assistant"
QUIET = ("/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART")


def about(folder):
    """The version and commit in a package or installation, or nothing."""
    try:
        return dict(line.split("=", 1) for line in (folder / "release.txt").read_text(encoding="utf-8").splitlines())
    except FileNotFoundError:
        return {}


def variant(package, folder, commit, broken=False):
    """A copy of the package that counts as another build, with a file only it has."""
    copy = folder / commit
    shutil.copytree(package, copy)
    release = {**about(package), "commit": commit}
    (copy / "release.txt").write_text("".join(f"{key}={value}\n" for key, value in release.items()), encoding="utf-8")
    (copy / "share" / f"only-{commit}.txt").write_text(commit, encoding="utf-8")
    if broken:
        shutil.copy2(Path(os.environ["SystemRoot"], "System32", "where.exe"), copy / "bin" / "happy-bot-daemon.exe")
    return copy


def key_exists(key):
    try:
        winreg.CloseKey(winreg.OpenKey(winreg.HKEY_CURRENT_USER, key))
        return True
    except FileNotFoundError:
        return False


class Setup:
    """Runs one Setup after another without questions and keeps their logs for a failure."""

    def __init__(self, logs):
        self.logs = logs
        self.count = 0

    def __call__(self, file, *options):
        self.count += 1
        log = self.logs / f"{self.count}.log"
        code = subprocess.run([file, *QUIET, f"/LOG={log}", *options], timeout=400).returncode
        self.last = log
        return code

    def tail(self):
        lines = self.last.read_text(encoding="utf-8", errors="replace").splitlines() if self.last.exists() else []
        return "\n     " + "\n     ".join([line for line in lines if "Dest filename" not in line][-25:])


def uninstall(*options):
    """Uninstall as Windows' settings do. The program goes on in a copy of itself, so this waits for the result."""
    command = desk.registry(ENTRY, "QuietUninstallString")
    if command is None:
        return False
    subprocess.run(command[0] + " /SUPPRESSMSGBOXES " + " ".join(options), timeout=120)
    return desk.until(lambda: not PROGRAMS.exists() and not key_exists(ENTRY), 60)


def scenario(app, model, setup, first, second, broken, check):
    def build():
        return about(PROGRAMS).get("commit")

    def chats():
        return len(app.ask("GET", "/conversations").get("conversations", []))

    def open_again():
        return desk.until(lambda: desk.shown(desk.BUTTON), 40)

    path = desk.registry("Environment", "Path")
    names = [about(package)["commit"] for package in (first[0], second[0])]
    if not check("Setup installs without questions", setup(first[1]) == 0 and build() == names[0], setup.tail()):
        return
    check("the daemon runs afterwards", app.command("status").returncode == 0, app.command("status").stderr)
    check("Setup opens no window by itself", not desk.shown(desk.BUTTON))
    check("Windows lists it among the installed programs", desk.registry(ENTRY, "DisplayName") == ("Happy Bot", 1),
          desk.registry(ENTRY, "DisplayName"))
    link = Path(os.environ["APPDATA"], "Microsoft", "Windows", "Start Menu", "Programs", "Happy Bot.lnk")
    check("the Start menu has it", link.is_file())
    found = desk.registry("Environment", "Path")
    check("a terminal finds the command line", found is not None and found[0].split(";")[-1] == str(PROGRAMS / "bin")
          and (path is None or found[0].startswith(path[0].rstrip(";"))), found)
    needed = b"vcruntime140"
    check("the programs bring their C runtime along",
          all(needed not in (PROGRAMS / "bin" / name).read_bytes().lower() for name in ("happy-bot.exe", "happy-bot-daemon.exe")))
    check("and the app has Microsoft's beside it",
          "WINEPREFIX" in os.environ or (PROGRAMS / "libexec" / "vcruntime140.dll").is_file())
    check("licences are included", (PROGRAMS / "licenses" / "README.txt").is_file())

    check("the installed app starts", bool(app.start()))
    app.process = None  # Setup ends and starts it from now on.
    app.ask("POST", "/app", {"autostart": True})
    entry = desk.registry(desk.RUN, "Happy Bot")
    check("it can start at login", entry is not None and str(PROGRAMS).lower() in entry[0].lower(), entry)
    answer = app.command("ask", "Good morning")
    check("the assistant answers", "The quokka is well." in answer.stdout, (answer.stdout, answer.stderr))
    check("and keeps the conversation", chats() == 1, chats())

    talk = subprocess.Popen([app.client, "ask", "A little patience please"], stdout=subprocess.PIPE, text=True)
    desk.until(lambda: any("patience" in text for text in model.asked))
    code = setup(second[1])
    check("an update waits for a running answer", code != 0 and build() == names[0] and bool(desk.shown(desk.BUTTON)),
          (code, build(), setup.tail()))
    model.go.set()
    check("which arrives complete", "The quokka is well." in talk.communicate(timeout=60)[0])

    code = desk.until(lambda: setup(second[1]) == 0, 60)
    check("then the update installs", code and build() == names[1], (build(), setup.tail()))
    check("the app is open again", bool(open_again()))
    check("the conversations are still there", chats() == 2, chats())
    check("and the login entry", desk.registry(desk.RUN, "Happy Bot") == entry, desk.registry(desk.RUN, "Happy Bot"))
    check("both Setups are kept", len(list(SETUPS.glob("*.exe"))) == 2, os.listdir(SETUPS))
    desk.picture(check.pictures, "updated")

    kept = SETUPS / first[1].name
    check("the kept Setup returns to the build before", setup(kept) == 0 and build() == names[0], (build(), setup.tail()))
    check("without a file of the other build", not list((PROGRAMS / "share").glob("only-*")))
    check("and opens the app", bool(open_again()))

    code = setup(broken[1])
    check("a build that does not start says so", code == 10, (code, setup.tail()))
    check("the build before it is back", desk.until(lambda: build() == names[0] and app.command("status").returncode == 0),
          (build(), app.command("status").stderr))
    check("with its app", bool(open_again()))
    check("the conversations survived that too", chats() == 2, chats())
    check("the broken Setup is not kept", sorted(file.name for file in SETUPS.glob("*.exe"))
          == sorted((first[1].name, second[1].name)), os.listdir(SETUPS))

    check("uninstalling removes the programs", uninstall(), (PROGRAMS.exists(), key_exists(ENTRY)))
    check("the app has ended", desk.until(lambda: not desk.shown(desk.BUTTON)))
    check("nothing is left in the Start menu", not link.exists())
    check("nor at login", desk.registry(desk.RUN, "Happy Bot") is None, desk.registry(desk.RUN, "Happy Bot"))
    left = desk.registry("Environment", "Path")
    check("nor in the PATH, which is as before", (left and left[0].rstrip(";")) == (path and path[0].rstrip(";")),
          (path, left))
    check("nor among the senders of notifications", not key_exists(IDENTITY))
    check("the conversations stay", (desk.STORAGE / "Data").is_dir())
    check("a new installation finds them", setup(first[1]) == 0 and chats() == 2, setup.tail())
    check("they go only when asked for", uninstall("/PURGE") and desk.until(lambda: not desk.STORAGE.exists()),
          desk.STORAGE.exists())


def main():
    arguments = argparse.ArgumentParser(description="Install, update and remove Happy Bot, and check the results.")
    arguments.add_argument("package", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("--setup", type=lambda text: Path(text).resolve(strict=True))
    arguments.add_argument("--cache", type=lambda text: Path(text).resolve(), required=True)
    arguments.add_argument("--pictures", type=Path)
    options = arguments.parse_args()
    if PROGRAMS.exists() or key_exists(ENTRY):
        raise SystemExit("Happy Bot is installed for this account. Run this on a test account.")
    check = desk.begin(options.pictures)
    model = desk.Model()
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as folder:
        work = Path(folder).resolve()
        extra = ["/DFast", *(["/DOldest=10.0.17763"] if "WINEPREFIX" in os.environ else [])]
        first = options.package, options.setup or installer.installer(options.package, work, options.cache, *extra)
        others = [(copy, installer.installer(copy, work, options.cache, *extra))
                  for copy in (variant(options.package, work, "second"), variant(options.package, work, "broken", True))]
        app = desk.App(PROGRAMS, model)
        try:
            scenario(app, model, Setup(work), first, *others, check)
        except Exception:
            check("the scenario ran to its end", False, traceback.format_exc())
        finally:
            model.go.set()
            if PROGRAMS.exists():
                app.command("quit")
                app.command("stop")
                uninstall()
            desk.change(desk.CHOICE, "Happy Bot", None)
            desk.change(desk.RUN, "Happy Bot", None)
            # `begin` made sure that this folder is the script's own.
            shutil.rmtree(desk.STORAGE, ignore_errors=True)
    raise SystemExit(1 if check.failed else 0)


if __name__ == "__main__":
    main()
