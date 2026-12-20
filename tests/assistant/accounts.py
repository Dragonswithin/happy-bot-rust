"""Exercise account setup through the real stdio bridge and a loopback DAV fixture."""
import base64
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
from pathlib import Path
import subprocess
import threading
from xml.sax.saxutils import escape

assert Path.home() == Path.cwd() / "home"
password = "fixture-dav-password"
auth = "Basic " + base64.b64encode(("demo:" + password).encode()).decode()


def call(path, **body):
    request = dict(operation="request", method="POST" if body else "GET", path=path, body=body)
    result = subprocess.run(["happy-bot", "ui-request"], input=json.dumps(request), text=True,
                            capture_output=True, timeout=8, check=True)
    assert password not in result.stdout + result.stderr
    return json.loads(result.stdout)


class Dav(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def input(self):
        assert self.headers.get("Authorization") == auth
        return self.rfile.read(int(self.headers.get("Content-Length", "0"))).decode()

    def response(self, url, data):
        body = (f'<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav" '
                f'xmlns:a="urn:ietf:params:xml:ns:carddav"><d:response><d:href>{url}</d:href>'
                f'<d:propstat><d:prop>{data}</d:prop><d:status>HTTP/1.1 200 OK</d:status>'
                f'</d:propstat></d:response></d:multistatus>').encode()
        self.send_response(207)
        self.send_header("Content-Type", "application/xml")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_PROPFIND(self):
        query = self.input()
        if self.path.startswith("/.well-known/"):
            if self.server.foreign:
                self.send_response(307)
                self.send_header("Location", "https://elsewhere.invalid/principal/")
                self.end_headers()
                return
            self.response("/", "<d:current-user-principal><d:href>/me/</d:href></d:current-user-principal>")
        elif self.path == "/me/":
            if "calendar-home-set" in query:
                self.response("/me/", "<c:calendar-home-set><d:href>/cal/</d:href></c:calendar-home-set>")
            else:
                self.response("/me/", "<a:addressbook-home-set><d:href>/book/</d:href></a:addressbook-home-set>")
        elif self.path == "/cal/":
            self.response("/cal/demo/", "<d:resourcetype><c:calendar/></d:resourcetype>"
                          "<d:displayname>Demo &amp; company</d:displayname>")
        elif self.path == "/book/":
            self.response("/book/demo/", "<d:resourcetype><a:addressbook/></d:resourcetype>"
                          "<d:displayname>Team</d:displayname>")
        else:
            self.send_error(404)

    def do_REPORT(self):
        query = self.input()
        assert self.path == "/cal/demo/" and 'c:expand start="' in query
        data = ("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:weekly\r\nSUMMARY:Cancelled occurrence\r\n"
                "RECURRENCE-ID;VALUE=DATE:20260711\r\nDTSTART;VALUE=DATE:20260711\r\n"
                "STATUS:CANCELLED\r\nEND:VEVENT\r\n"
                "BEGIN:VEVENT\r\nUID:weekly\r\nSUMMARY:All hands & planning\r\nSTATUS:CONFIRMED\r\n"
                "DTSTART;VALUE=DATE:20260712\r\nDTEND;VALUE=DATE:20260714\r\n"
                "LOCATION:Meeting room\r\nEND:VEVENT\r\nEND:VCALENDAR")
        self.response("/cal/demo/event.ics", "<c:calendar-data>" + escape(data) + "</c:calendar-data>")


with ThreadingHTTPServer(("127.0.0.1", 0), Dav) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = "http://127.0.0.1:" + str(server.server_port)
    account = dict(url=base + "/", user="demo", password=password)
    server.foreign = True
    assert not call("/pim/dav/discover", **account)["ok"]
    server.foreign = False
    assert call("/pim")["dav"]["ready"] is False
    data = call("/pim/dav/discover", **account)
    assert data["calendars"][0]["name"] == "Demo & company", data
    assert data["address_books"][0]["name"] == "Team"
    assert not call("/pim/dav", **account, calendars=[base + "/absent/"])["ok"]
    account.update(calendars=[base + "/cal/demo/"], default_calendar=base + "/cal/demo/",
                   address_books=[base + "/book/demo/"])
    data = call("/pim/dav", **account)
    assert data["dav"]["ready"] and data["dav"]["has_password"] and "password" not in data["dav"]
    data = call("/calendar/events?start=2026-07-11&days=8")
    assert data["events"] == [dict(id="/cal/demo/event.ics", title="All hands & planning",
                                    all_day=True, start="2026-07-12", end="2026-07-14",
                                    location="Meeting room")], data
    assert not call("/calendar/events?days=63")["ok"]
    account["password"] = ""
    assert call("/pim/dav/discover", **account)["ok"]
    assert not call("/pim/dav/discover", **(account | dict(user="different")))["ok"]
    assert not call("/pim/dav/remove", remove=True)["dav"]["has_password"]
    assert password not in Path("config/happy-bot/config.json").read_text()
    assert call("/calendar/events")["set_up"] is False
    server.shutdown()
print("PASS private DAV discovery, selected calendars, event dates, password binding and account removal")

# Reuse only the network-isolated model fixture's search endpoint.
before = json.loads(Path("config/happy-bot/config.json").read_text())
address = before["tool_servers"]["web"]["args"][2]
choices = call("/search/choices", role="web_search")["choices"]
assert any(item["id"] == "suggested:searxng" for item in choices)
for invalid in [address + "/absent", address + "?key=private", address.replace("://", "://demo:password@")]:
    assert not call("/search/use", role="web_search", choice="suggested:searxng",
                    inputs={"SEARXNG_URL": invalid})["ok"]
    assert json.loads(Path("config/happy-bot/config.json").read_text()) == before
chosen = call("/search/use", role="web_search", choice="suggested:searxng",
              inputs={"SEARXNG_URL": address + "/"})
assert chosen["ok"], chosen.get("error")
assert chosen["settings"]["roles"]["web_search"]["server"] == chosen["server"]
assert call("/search/web?q=test")["hits"][0]["location"] == "https://example.invalid/result"
print("PASS SearXNG probe, failed source preserves prior settings and successful search")
