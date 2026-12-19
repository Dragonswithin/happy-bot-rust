#!/usr/bin/python3
"""A stand-in for the openzim-mcp offline library reader in the assistant smoke.

smoke.sh copies this file to the isolated PATH as ``openzim-mcp``. The daemon
starts it inside its MCP sandbox for one call at a time and speaks
newline-delimited JSON-RPC on stdin and stdout. It answers ``initialize``,
``tools/list`` and ``tools/call`` for ``zim_search`` (an exact "Earth" title,
used by setup to prove the reader works) and refuses any archive path it
cannot open, so a passing setup shows the sandbox shared the library folder.
It reads nothing else and writes nothing.
"""
import json
import os
import sys


def tool(data, error=False):
    return {"content": [{"type": "text", "text": json.dumps(data)}], "isError": error}


for line in sys.stdin:
    message = json.loads(line)
    if "id" not in message:
        continue
    if message["method"] == "initialize":
        result = {"protocolVersion": "2025-06-18", "capabilities": {"tools": {}},
                  "serverInfo": {"name": "fake-openzim", "version": "1"}}
    elif message["method"] == "tools/list":
        result = {"tools": [{"name": name, "inputSchema": {"type": "object"}}
                            for name in ("zim_query", "zim_search", "zim_get")]}
    else:
        path = message["params"]["arguments"].get("zim_file_path", "")
        if os.path.isfile(path):
            result = tool({"results": [{"path": "Earth", "title": "Earth"}]})
        else:
            result = tool({"error": "not_found", "message": "The reader cannot open " + path}, True)
    print(json.dumps({"jsonrpc": "2.0", "id": message["id"], "result": result}), flush=True)
