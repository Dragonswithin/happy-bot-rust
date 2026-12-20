"""Fail closed on recovery mode, unexpected GET responses or fixture regressions."""
import json
from pathlib import Path
import sys
import urllib.error
import urllib.request


# The staged daemons have no desktop bus, external network or search index.
# Every other route must succeed. The desktop entry may exist on a KDE host.
STATUS = {
    "/library/article": {409}, "/library/page": {409}, "/library/search": {409},
    "/models/local-engine": {400}, "/models/thinking": {404}, "/panel": {503},
    "/pictures/session": {400}, "/quick/app": {200, 404}, "/search": {409},
    "/search/web": {409}, "/speech/catalog": {502}, "/tools/catalog": {403},
}
# These are additions on the Rust side only. A moved field or an omission
# from the reference response must still be reviewed.
ADDITIONS = {
    "/context/usage": {".context_usage.type"},
    "/export": {f".data.conversations[].{key}" for key in ("context_usage", "model", "workspace")},
    "/health": {".services", ".settings_source", ".active_turns", ".pending_work"},
    "/home": {".own.job.ok"},
    "/icon/activity": {".ok"},
    "/models/installed": {".ok"},
    "/settings": {".settings._revision"},
    "/setup/options": {".everyday", ".local_setup.ok", ".ok"},
    "/storage": {".move.ok"},
    "/system/overview": {".cpu.sensor"},
    "/system/programs": {".programs[].started"},
}
# Device identifiers, processes, samples and available diagnostic checks
# vary between processes. Compare common rows and keys within those lists.
DYNAMIC = {("/check", ".checks"), ("/system/programs", ".programs")}


def get(base, token, path):
    req = urllib.request.Request(base + path, headers={"Authorization": "Bearer " + token})
    try:
        response = urllib.request.urlopen(req, timeout=20)
    except urllib.error.HTTPError as error:
        response = error
    with response:
        return response.status, json.load(response)


def kind(value):
    if type(value) in (int, float):
        return "number"
    return type(value).__name__


def compare(route, left, right, path=""):
    if route in ("/context/usage", "/conversation") and path == ".context_usage":
        if left == {} and right is None:
            return
    if route == "/system/overview" and path == ".cpu.percent" and None in (left, right):
        return
    if kind(left) != kind(right):
        yield f"{path}: {kind(left)} vs {kind(right)}"
    elif isinstance(left, dict):
        if (route, path) != ("/system/overview", ".history.disk_by_device"):
            for key in sorted(left.keys() - right.keys()):
                yield f"{path}.{key}: only python"
            for key in sorted(right.keys() - left.keys()):
                if f"{path}.{key}" not in ADDITIONS.get(route, ()):
                    yield f"{path}.{key}: only rust"
        for key in sorted(left.keys() & right.keys()):
            yield from compare(route, left[key], right[key], f"{path}.{key}")
    elif isinstance(left, list):
        if (len(left) != len(right) and (route, path) not in DYNAMIC
                and route != "/system/overview"):
            yield f"{path}: lengths {len(left)} vs {len(right)}"
        for a, b in zip(left, right):
            yield from compare(route, a, b, path + "[]")


def health(status, body):
    return (status == 200 and isinstance(body, dict) and body.get("status") == "idle"
            and body.get("schema") == "happy_bot_daemon.v1" and body.get("settings_error") == "")


def behavior(route, left, right, calendar):
    if route == "/settings":
        # The revision is a write guard specific to the Rust daemon.
        settings = right["settings"].copy()
        if not settings.pop("_revision", None) or settings != left["settings"]:
            yield "settings values or revision"
    if route == "/calendar/events" and calendar:
        if not right.get("set_up") or [e["id"] for e in right["events"]] != ["/cal/visual/event.ics"]:
            yield "fixture calendar was not read"
    if route == "/quick" and right["results"][0]["action"] != {"type": "copy", "target": "4"}:
        yield "2+2 action"
    for field in {
        "/health": ("setup", "models", "ui"),
        "/settings": ("ranked_models",),
        "/memory": ("facts",),
        "/tasks": ("tasks",),
        "/conversation": ("id", "title", "events"),
        "/conversations": ("conversations",),
        "/calendar/events": ("set_up", "events"),
        "/quick": ("query", "results"),
    }.get(route, ()):
        if left[field] != right[field]:
            yield f"{field} values"


def check(route, py, rust, calendar, conversation):
    sa, a = py
    sb, b = rust
    # With no calendar, the pinned reference constructs a relative DAV URL.
    if route == "/calendar/events" and not calendar and (sa, sb) == (500, 200):
        if a.get("code") != "internal" or b != {"ok": True, "set_up": False, "events": []}:
            yield "unexpected calendar response with no account"
        return
    expected = STATUS.get(route, {200})
    if route == "/conversation" and not conversation:
        expected = {404}
    if sa != sb or sb not in expected:
        yield f"status {sa} vs {sb}, expected {sorted(expected)}"
        return
    if not isinstance(a, dict) or not isinstance(b, dict):
        yield "expected JSON objects"
        return
    yield from compare(route, a, b)
    if "ok" in a and a["ok"] != b.get("ok"):
        yield "success flag"
    if sa == 200:
        try:
            yield from behavior(route, a, b, calendar)
        except (IndexError, KeyError, TypeError, AttributeError) as error:
            yield f"malformed result for value comparison ({error})"


def main(profile, py, pt, ru, rt, *routes):
    root = Path(profile)
    calendar = "@DAV@" in root.read_text()
    conversation = (root.with_suffix(".data") / "conversations/visual-chat-0001.json").exists()
    failed = 0
    if "/health" not in routes or len(set(routes)) != 62:
        raise SystemExit("Expected all 62 non-polling GET routes")
    for path in sorted(routes, key=lambda p: p != "/health"):
        left = get(py, pt, path)
        right = get(ru, rt, path)
        if path == "/health":
            for side, response in (("python", left), ("rust", right)):
                if not health(*response):
                    raise SystemExit(f"{side} daemon failed the health or settings check")
        errors = sorted(set(check(path.partition("?")[0], left, right, calendar, conversation)))
        print(("DIFF " if errors else "OK   ") + path, *errors, sep="\n      ")
        failed += bool(errors)
    if failed:
        raise SystemExit(f"Unexpected responses on {failed} route(s)")


if __name__ == "__main__":
    main(*sys.argv[1:])
