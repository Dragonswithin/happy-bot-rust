#!/usr/bin/env python3
"""List reference entry points without a corresponding Rust dispatch case.

Source coverage is a starting point for the next review. It cannot establish
event ordering, correct side effects, integration quality or release readiness.
The script reads tracked source and does not contact the running daemon.
"""
from pathlib import Path
import json
import re
import sys

ROOT = Path(__file__).resolve().parents[1]
DAEMON = ROOT / "crates/daemon/src/session"
DOC = (ROOT / "docs/PORTING-INVENTORY.md").read_text()
# Tools this rewrite added; the original never had them.
ADDED = {"app_commands", "run_app_command"}
CATALOG = json.loads((DAEMON / "tools/catalog.json").read_text())
assert ADDED <= set(CATALOG)
for name in ADDED:
    del CATALOG[name]


def references():
    http = DOC.split("## HTTP contract\n")[1].split("## Command line\n")[0]
    routes = {("PUT", "/settings")}
    for row in http.splitlines():
        if not row.startswith("| ") or "| Count |" in row:
            continue
        # Each method has its own column. PUT is recorded in the family name.
        fields = row.split("|")
        for col, method in ((3, "GET"), (4, "POST")):
            routes.update((method, path) for path in re.findall(r"\x60(/[a-z0-9/-]+)\x60", fields[col]))
    direct = DOC.split("| Use | Top-level commands |")[1].split("## Operations")[0]
    cli = set(re.findall(r"\x60([a-z0-9-]+)\x60", direct))
    assert (len(routes), len(cli), len(CATALOG)) == (179, 29, 216), "Check the reference inventory"
    return routes, cli


def supported():
    matches = {("GET", "/health"), ("GET", "/settings")}
    routes = DAEMON.with_suffix(".rs").read_text() + (DAEMON / "api.rs").read_text()
    for methods, paths in re.findall(
            r'\(\s*((?:"(?:GET|POST|PUT)"[\s|]*)+),\s*((?:"/[a-z0-9/-]+"[\s|]*)+),?\s*\)', routes):
        for method in re.findall('"([A-Z]+)"', methods):
            matches.update((method, path) for path in re.findall('"(/[a-z0-9/-]+)"', paths))
    source = (ROOT / "crates/cli/src/main.rs").read_text()
    cli = set(re.findall('"([a-z][a-z0-9-]+)"', source.split("fn run()")[1].split("const USAGE")[0]))
    registry = (DAEMON / "tools.rs").read_text().split("fn registry(")[1].split("fn search_args")[0]
    names = set(re.findall('"([a-z][a-z0-9_]+)"', registry))
    names.update(("list_app_tools", "use_app_tool"))
    for path in DAEMON.rglob("*.rs"):
        for table in re.findall(r'const NAMES:\s*&\[&str\]\s*=\s*&\[(.*?)\];', path.read_text(), re.S):
            names.update(re.findall('"([a-z][a-z0-9_]+)"', table))
    return matches, cli, names


def main():
    routes, cli = references()
    implemented, commands, tools = supported()
    aliases = {name for name in CATALOG if "__" in name}
    rows = [("HTTP routes", routes, implemented), ("CLI groups", cli, commands),
            ("Static tool names", set(CATALOG) - aliases, tools)]
    for name, target, present in rows:
        print(f"{name}   {len(target & present)} of {len(target)}")
        if "--brief" in sys.argv:
            continue
        for item in sorted(target - present):
            print("   ", " ".join(item) if isinstance(item, tuple) else item)
    print(f"Added since the original   {len(ADDED)} ({', '.join(sorted(ADDED))})")
    print(f"Configured tool aliases   {len(aliases)} ({', '.join(sorted(aliases))})")
    print("Counts describe source mappings only. See docs/CAPABILITIES.md for tested workflows.")


if __name__ == "__main__":
    main()
