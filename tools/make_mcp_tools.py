#!/usr/bin/env python3
"""Writes apps/desktop/src/mcp/reference_tools.json: the MCP tools of the
reference slicer (name, title, description, arguments, access labels), as its
own `tools/list` gives them, for the desktop app's MCP endpoint to go by.

    python3 tools/make_mcp_tools.py <EdgeSlicer executable or .app> [--check]

Starts a test copy of the reference with its own launcher
(reference/EdgeSlicer/tools/mcp/edge_mcp.py) on an empty data folder, asks it
for its tools and ends it. The copy stays out of sight and reaches nothing but
this computer. `--check` writes nothing and says whether the file is what the
pin gives."""

import json
import subprocess
import sys
import tempfile
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
LAUNCHER = ROOT / "reference/EdgeSlicer/tools/mcp/edge_mcp.py"
OUT = ROOT / "apps/desktop/src/mcp/reference_tools.json"


def ask(server):
    body = {"jsonrpc": "2.0", "id": 1, "method": "tools/list"}
    request = urllib.request.Request(server["url"], json.dumps(body).encode(), {
        "Content-Type": "application/json", "Authorization": "Bearer " + server["token"]})
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=30) as answer:
        return json.load(answer)["result"]["tools"]


def main():
    args = [arg for arg in sys.argv[1:] if arg != "--check"]
    if len(args) != 1:
        sys.exit(__doc__)
    with tempfile.TemporaryDirectory(prefix="edge-mcp-tools-") as folder:
        data, out = Path(folder, "data"), Path(folder, "out")
        out.mkdir()
        launcher = [sys.executable, str(LAUNCHER)]
        holder = subprocess.Popen([*launcher, "start", "--exe", args[0], "--datadir", str(data), "--out", str(out)],
                                  stdout=subprocess.DEVNULL)
        try:
            subprocess.run([*launcher, "ready", "--datadir", str(data), "--timeout", "120"], check=True,
                           stdout=subprocess.DEVNULL)
            tools = ask(json.loads(Path(data, "mcp/server.json").read_text()))
        finally:
            subprocess.run([*launcher, "stop", "--discard", "--datadir", str(data)], stdout=subprocess.DEVNULL)
            holder.terminate()
            holder.wait(60)
    text = json.dumps(tools, indent=1, ensure_ascii=False, sort_keys=True) + "\n"
    if "--check" in sys.argv[1:]:
        if OUT.read_text(encoding="utf-8") != text:
            sys.exit(f"{OUT.name} is not what this reference gives")
        print(f"{OUT.name}: {len(tools)} tools, up to date")
        return
    OUT.parent.mkdir(exist_ok=True)
    OUT.write_bytes(text.encode())
    print(f"{OUT.name}: {len(tools)} tools")


if __name__ == "__main__":
    main()
