"""Compare the JSON shape of GET routes between the reference and Rust daemons.

Usage: shapes.py PY_URL PY_TOKEN RUST_URL RUST_TOKEN ROUTE...
Prints one line per route: OK, or DIFF with the status codes when they
differ, keys present on one side only and type mismatches (descending into
objects and the first element of lists, ignoring values and nulls).
tests/wire/compare.sh starts both daemons and passes the routes. Exits 0;
the caller decides which differences are expected.
"""
import json, sys, urllib.request

def get(base, token, path):
    req = urllib.request.Request(base + path, headers={"Authorization": "Bearer " + token})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            return r.status, json.loads(r.read())
    except urllib.error.HTTPError as e:
        try:
            return e.code, json.loads(e.read())
        except Exception:
            return e.code, None
    except Exception as e:
        return 0, str(e)

def kind(v):
    return {dict: "object", list: "array", str: "string", bool: "bool", type(None): "null"}.get(type(v), "number")

def walk(a, b, path, out, depth=0):
    if depth > 6:
        return
    ka, kb = kind(a), kind(b)
    if ka != kb:
        if "null" not in (ka, kb):
            out.append(f"{path or '.'}: {ka} vs {kb}")
        return
    if ka == "object":
        for k in sorted(set(a) | set(b)):
            if k not in b:
                out.append(f"{path}.{k}: only python")
            elif k not in a:
                out.append(f"{path}.{k}: only rust")
            else:
                walk(a[k], b[k], f"{path}.{k}", out, depth + 1)
    elif ka == "array" and a and b:
        walk(a[0], b[0], path + "[0]", out, depth + 1)

py, pt, ru, rt = sys.argv[1:5]
for route in sys.argv[5:]:
    sa, a = get(py, pt, route)
    sb, b = get(ru, rt, route)
    out = []
    if sa != sb:
        out.append(f"status {sa} vs {sb}")
    if isinstance(a, (dict, list)) and isinstance(b, (dict, list)):
        walk(a, b, "", out)
    elif a != b:
        out.append(f"body {str(a)[:80]!r} vs {str(b)[:80]!r}")
    print(("OK   " if not out else "DIFF ") + route + ("" if not out else "\n      " + "\n      ".join(out[:12])))
