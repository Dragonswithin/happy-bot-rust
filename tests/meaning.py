"""Offline document search tests with scores from the reference Model2Vec 0.11 encoder."""
from pathlib import Path
import json
import os
import shutil
import subprocess
import time
import zipfile

assert Path.cwd() == Path("/work") and Path.home() == Path("/work/home")
os.umask(0o077)
config = Path("config/happy-bot/config.json")
config.parent.mkdir(parents=True)
config.write_text(json.dumps({"agent": {"local_only": True}, "tool_servers": {
    "folders": {"command": "happy-bot", "args": ["file-index-serve", "--index", "folders"], "read_only": True}},
    "roles": {"file_search": {"server": "folders", "tool": "find_files"}}}))
Path("run").mkdir()
root = Path.home() / "Documents"
root.mkdir(parents=True)
letter = root / "Letter.txt"
original = "Hospital expenses for medical treatment and surgery."
letter.write_text(original)
(root / "Café.md").write_text("The vacation flight to Paris leaves Monday.")
for name, part, content in [
    ("Proposal", "word/document.xml", "The price quote for replacing the garden fence and gate is 300 dollars."),
    ("Report", "content.xml", "Income tax forms for filing annual returns.")]:
    with zipfile.ZipFile(root / (name + (".docx" if name == "Proposal" else ".odt")), "w",
                         compression=zipfile.ZIP_DEFLATED) as file:
        file.writestr(part, f"<doc><p><t>{content}</t></p></doc>")
for directory in ["node_modules", ".hidden", "Excluded", "Other"]:
    folder = root / directory
    folder.mkdir()
    (folder / "Secret.txt").write_text(original)
Path("config/baloofilerc").write_text("exclude folders=$HOME/Documents/Excluded/\nexclude filters=Other\n")
(root / "Symlink.txt").symlink_to(letter)
(root / "Multi.txt").write_text(original)
(root / "Hardlink.txt").hardlink_to(root / "Multi.txt")
(root / "Link").symlink_to(root)
index = "/search/meaning/setup"
db = Path("data/happy-bot/file-index/rust.sqlite")


def call(path=index, **body):
    request = {"operation": "request", "method": "POST" if body else "GET", "path": path, "body": body}
    output = subprocess.check_output(["happy-bot", "ui-request"], text=True, input=json.dumps(request), timeout=12)
    return json.loads(output)


def progress():
    for _ in range(300):
        result = call()
        if result["phase"] not in ("preparing", "indexing"):
            return result
        time.sleep(.04)
    raise AssertionError("Indexing did not complete")


def pdf_fixture():
    # One page of synthetic text. Render it a second time to exercise OCR.
    stream = b"BT /F1 23 Tf 32 65 Td (Cherry orchard summer harvest) Tj ET"
    objects = [b"<< /Type /Catalog /Pages 2 0 R >>",
               b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
               b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 480 135] /Contents 4 0 R "
               b"/Resources << /Font << /F1 5 0 R >> >> >>",
               b"<< /Length %d >>\nstream\n" % len(stream) + stream + b"\nendstream",
               b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>"]
    data, positions = b"%PDF-1.4\n", []
    for i, obj in enumerate(objects, 1):
        positions.append(len(data))
        data += b"%d 0 obj\n" % i + obj + b"\nendobj\n"
    end = len(data)
    data += b"xref\n0 6\n0000000000 65535 f \n"
    data += b"".join(b"%010d 00000 n \n" % pos for pos in positions)
    data += b"trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % end
    return data


def exercise():
    for _ in range(150):
        if Path("run/happy-bot/daemon.json").is_file():
            break
        time.sleep(.03)
    state = call()
    assert state["runtime_ready"] and state["local_only"] and len(state["choices"]) == 2
    assert not call("/search/documents?q=tax")["available"]
    preview = call("/attachments/preview", paths=[str(root / "Proposal.docx"), str(root / "Report.odt")])
    assert preview["items"][0]["kind"] == "DOCX" and "garden" in preview["items"][0]["preview"]
    assert preview["items"][1]["kind"] == "ODT" and "annual" in preview["items"][1]["preview"]
    small = "potion-base-2M"
    for bad in ["/", str(root / ".hidden"), str(root / "Link")]:
        assert not call(action="index", model=small, folders=[bad])["ok"]
    assert call(action="index", folders=[str(root)], model=small)["ok"]
    assert progress()["phase"] == "failed"
    assert not db.exists()
    fallback = call("/search/meaning", query="Letter")
    assert not fallback["semantic_used"] and fallback["hits"][0]["location"] == str(letter)
    print("PASS document search setup, no download in Local Only, excluded roots, filename fallback")
    if not Path("/weights").exists():
        return
    for model, expected in [(small, [.592, .680, .728]), ("potion-base-8M", [.555, .676, .648])]:
        source = Path("/weights") / model
        dest = Path("data/happy-bot/features/file-embeddings") / model
        shutil.copytree(source, dest)
        assert call(action="index", folders=[str(root)], model=model, ocr=False)["ok"]
        result = progress()
        assert result["phase"] == "ready" and result["total"] == 4 and not result["skipped"], result
        assert db.stat().st_mode & 0o777 == 0o600
        for phrase, score, name in zip(["medical bills", "fence costs", "tax return"], expected,
                                       ["Letter.txt", "Proposal.docx", "Report.odt"]):
            rows = call("/search/documents?q=" + phrase.replace(" ", "+"))["hits"]
            assert len(rows) == 1 and rows[0]["title"] == name, rows
            assert abs(rows[0]["score"] - score) < .0005, rows
        letter.write_text("Changed")
        assert not call("/search/documents?q=medical+bills")["hits"]
        letter.write_text(original)
        assert call(action="restart")["ok"]
        assert progress()["phase"] == "ready"
        assert call("/search/meaning", query="medical bills")["semantic_used"]
        print("PASS", model, "reference scores, exclusions, DOCX, ODT, private storage, stale hit and restart")
    if all(shutil.which(name) for name in ("pdftotext", "pdftoppm", "tesseract")):
        (root / "Orchard.pdf").write_bytes(pdf_fixture())
        png = subprocess.check_output(["pdftoppm", "-singlefile", "-r", "200", "-png", "-"], input=pdf_fixture())
        (root / "Produce.png").write_bytes(png)
        assert call(action="index", folders=[str(root)], model=small, ocr=True)["ok"]
        state = progress()
        assert state["phase"] == "ready" and state["skipped"] == 0, state
        rows = call("/search/documents?q=cherry+orchard+summer+harvest")["hits"]
        assert {"Orchard.pdf", "Produce.png"} <= {row["title"] for row in rows}, rows
        print("PASS PDF text extraction and real Tesseract OCR")
    for i in range(400):
        (root / f"Temporary {i}.txt").write_text("Reminder of an upcoming meeting. " * 15)
    assert call(action="index", folders=[str(root)], model=small, ocr=False)["ok"]
    assert call(action="pause")["ok"]
    assert progress()["phase"] == "paused"
    assert call(action="clear")["folders"] == []
    assert not db.exists()
    print("PASS stop and clear the private document index")


daemon = subprocess.Popen(["happy-bot-daemon", "--foreground", "--port", "0"])
try:
    exercise()
finally:
    daemon.terminate()
    daemon.wait(timeout=4)
