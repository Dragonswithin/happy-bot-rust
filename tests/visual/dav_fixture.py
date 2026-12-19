#!/usr/bin/env python3
"""A loopback CalDAV calendar for the visual comparison.

Usage: dav_fixture.py PORT_FILE
Serves one calendar, "Visual calendar", with an all-day event on the day
the fixture starts, at http://127.0.0.1:<port>/ for the user "visual" with
the password "visual-fixture". Discovery (well-known, principal, calendar
home) and REPORT with time-range expansion are answered; nothing else. The
chosen port is written to PORT_FILE. Runs until killed.
"""
import base64
import datetime
import sys
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from xml.sax.saxutils import escape

AUTH = "Basic " + base64.b64encode(b"visual:visual-fixture").decode()
TODAY = datetime.date.today()


class Dav(BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def reply(self, href, prop):
        body = (f'<d:multistatus xmlns:d="DAV:" xmlns:c="urn:ietf:params:xml:ns:caldav">'
                f'<d:response><d:href>{href}</d:href><d:propstat><d:prop>{prop}</d:prop>'
                f'<d:status>HTTP/1.1 200 OK</d:status></d:propstat></d:response></d:multistatus>').encode()
        self.send_response(207)
        self.send_header("Content-Type", "application/xml")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def authorized(self):
        self.rfile.read(int(self.headers.get("Content-Length", "0")))
        if self.headers.get("Authorization") != AUTH:
            self.send_response(401)
            self.send_header("WWW-Authenticate", 'Basic realm="visual"')
            self.send_header("Content-Length", "0")
            self.end_headers()
            return False
        return True

    def do_PROPFIND(self):
        if not self.authorized():
            return
        if self.path.startswith("/.well-known/") or self.path == "/":
            self.reply("/", "<d:current-user-principal><d:href>/me/</d:href></d:current-user-principal>")
        elif self.path == "/me/":
            self.reply("/me/", "<c:calendar-home-set><d:href>/cal/</d:href></c:calendar-home-set>")
        elif self.path in ("/cal/", "/cal/visual/"):
            self.reply("/cal/visual/", "<d:resourcetype><d:collection/><c:calendar/></d:resourcetype>"
                       "<d:displayname>Visual calendar</d:displayname>")
        else:
            self.send_error(404)

    def do_REPORT(self):
        if not self.authorized():
            return
        start, end = TODAY.strftime("%Y%m%d"), (TODAY + datetime.timedelta(days=1)).strftime("%Y%m%d")
        data = ("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:visual-1\r\n"
                f"SUMMARY:Team planning day\r\nDTSTART;VALUE=DATE:{start}\r\nDTEND;VALUE=DATE:{end}\r\n"
                "LOCATION:Room 4\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
        self.reply("/cal/visual/event.ics", "<c:calendar-data>" + escape(data) + "</c:calendar-data>")


with ThreadingHTTPServer(("127.0.0.1", 0), Dav) as server:
    with open(sys.argv[1], "w") as out:
        out.write(str(server.server_port))
    server.serve_forever()
