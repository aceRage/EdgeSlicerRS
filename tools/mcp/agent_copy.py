#!/usr/bin/env python3
"""Starts a test copy of the desktop app for an agent and talks to its MCP
endpoint (`--mcp`). Mac, Windows and Linux; nothing but Python's own library.

    python3 agent_copy.py start --datadir FOLDER [--exe PROGRAM] [--serve] [--arg X]...
    python3 agent_copy.py call  --datadir FOLDER TOOL ['{"json": "arguments"}'] [--file shot.png]
    python3 agent_copy.py tools --datadir FOLDER
    python3 agent_copy.py stop  --datadir FOLDER [--discard]
    python3 agent_copy.py check [--exe PROGRAM] [--out FOLDER]

`start` waits until the copy is ready, says so on one line and then holds it:
run it in the background. The copy ends with it. `check` starts a copy on an
empty folder of its own, drives it through a round (a printer, a cube, a
setting, paint, a slice, its G-code, pictures, a click, a dialog, a pretend
printer), ends it and says what held.

The folder is the copy's own profile and must be a scratch one: the app itself
refuses a real profile's. The copy's window is made but never shown, takes no
focus, and it reaches no printer, network, cloud, keychain, browser or other
program (src/test_mode.rs). Only the process started here is ever ended.

`call`, `tools` and `stop` end with 0, with 1 when the tool refused, and with
3 when no copy answers for the folder."""

import argparse
import base64
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]


class Refused(Exception):
    """A tool's refusal: its message, and its data with the `code`."""

    def __init__(self, text, data):
        super().__init__(text)
        self.data = data
        self.code = data.get("code") if isinstance(data, dict) else None


class Client:
    def __init__(self, datadir):
        told = json.loads((Path(datadir) / "mcp" / "server.json").read_text("utf-8"))
        self.url, self.token, self.number = told["url"], told["token"], 0
        if not self.url.startswith("http://127.0.0.1:"):
            raise ValueError("server.json names another computer")
        # No proxy stands between a program and this computer.
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))

    def ask(self, method, params=None, timeout=70):
        self.number += 1
        body = {"jsonrpc": "2.0", "id": self.number, "method": method, "params": params or {}}
        headers = {
            "Authorization": f"Bearer {self.token}",
            "Content-Type": "application/json",
            "Accept": "application/json, text/event-stream",
        }
        request = urllib.request.Request(self.url, json.dumps(body).encode(), headers)
        with self.opener.open(request, timeout=timeout) as answer:
            answer = json.loads(answer.read())
        if "error" in answer:
            raise Refused(answer["error"]["message"], answer["error"].get("data"))
        return answer["result"]

    def content(self, tool, arguments=None, timeout=70):
        result = self.ask("tools/call", {"name": tool, "arguments": arguments or {}}, timeout)
        if result.get("isError"):
            text, _, data = result["content"][0]["text"].rpartition("\n")
            try:
                data = json.loads(data)
            except ValueError:
                text, data = result["content"][0]["text"], {}
            raise Refused(text, data)
        return result["content"]

    def call(self, tool, arguments=None, timeout=70):
        answer = json.loads(self.content(tool, arguments, timeout)[0]["text"])
        # A long one goes on as a job: waited for.
        while isinstance(answer, dict) and answer.get("status") == "running" and "job" in answer:
            answer = json.loads(self.content("app_wait", {"for": "job", "job": answer["job"], "timeout_s": 45})[0]["text"])
        return answer

    def picture(self, arguments=None):
        """window_screenshot's facts and its PNG."""
        content = self.content("window_screenshot", arguments)
        return json.loads(content[0]["text"]), base64.b64decode(content[1]["data"])


def program(given):
    if given:
        path = Path(given)
        inner = path / "Contents" / "MacOS"
        return next(inner.iterdir()) if inner.is_dir() else path
    name = "edge-desktop.exe" if os.name == "nt" else "edge-desktop"
    built = [ROOT / "apps" / "desktop" / "target" / kind / name for kind in ("release", "debug")]
    there = sorted((path for path in built if path.is_file()), key=lambda path: path.stat().st_mtime)
    if not there:
        sys.exit("No built app: cargo build in apps/desktop, or give --exe")
    return there[-1]


class Copy:
    """A copy started here, ended with this script."""

    def __init__(self, exe, datadir, serve=False, more=(), out=None, wait=120):
        self.datadir = Path(datadir).resolve()
        self.datadir.mkdir(parents=True, exist_ok=True)
        said = self.datadir / "mcp" / "server.json"
        if said.exists():
            try:
                Client(self.datadir).ask("tools/list")
                sys.exit(f"A copy already runs on {self.datadir}")
            except (OSError, ValueError, KeyError):
                said.unlink()
        argv = [str(exe), "--mcp", "--datadir", str(self.datadir), *(["--serve"] if serve else []), *more]
        quiet = {"creationflags": 0x08000000} if os.name == "nt" else {"start_new_session": True}
        self.process = subprocess.Popen(argv, stdin=subprocess.DEVNULL, stdout=out or subprocess.DEVNULL, stderr=subprocess.STDOUT, **quiet)
        until = time.monotonic() + wait
        try:
            while not said.exists():
                self.alive(until)
            self.client = Client(self.datadir)
            while not self.client.call("app_wait", {"for": "ready", "timeout_s": 5})["satisfied"]:
                self.alive(until)
        except BaseException:
            self.end()
            raise

    def alive(self, until):
        if self.process.poll() is not None:
            sys.exit(f"The copy ended with {self.process.returncode}")
        if time.monotonic() > until:
            sys.exit("The copy was not ready in time")
        time.sleep(0.1)

    def end(self, asked=True):
        """app_quit, and only if that does not end it in time, its process."""
        if self.process.poll() is None and asked:
            try:
                self.client.call("app_quit", {"discard": True})
                self.process.wait(20)
            except (AttributeError, OSError, ValueError, Refused, subprocess.TimeoutExpired):
                pass
        if self.process.poll() is None:
            self.process.kill()
            self.process.wait()
            return False
        return True


def front():
    """Which app the Mac has in front; None elsewhere. It only reads."""
    if sys.platform != "darwin":
        return None
    try:
        return subprocess.run(["/usr/bin/lsappinfo", "front"], capture_output=True, text=True, timeout=5).stdout.strip()
    except (OSError, subprocess.TimeoutExpired):
        return None


def check(args):
    """The self-check: a round through a copy of its own."""
    out = Path(args.out) if args.out else Path(tempfile.mkdtemp(prefix="edge-check-"))
    out.mkdir(parents=True, exist_ok=True)
    folder = tempfile.mkdtemp(prefix="edge-copy-")
    failed, before = [], front()
    with open(out / "app.log", "wb") as log:
        copy = Copy(program(args.exe), folder, out=log)
        call = copy.client.call

        def held(what, test):
            begun = time.monotonic()
            try:
                good = test()
            except Refused as why:
                good = False
                what = f"{what}: {why} {why.data}"
            print(f"{'ok    ' if good else 'FAILED'} {time.monotonic() - begun:5.1f} s  {what}", flush=True)
            if not good:
                failed.append(what)

        def refused(tool, arguments, code):
            try:
                call(tool, arguments)
            except Refused as why:
                return why.code == code
            return False

        def png(arguments, name):
            facts, picture = copy.client.picture(arguments)
            (out / f"{name}.png").write_bytes(picture)
            return picture.startswith(b"\x89PNG") and len(picture) > 5000 and facts["width"] > 100

        def a_dialog():
            call("widget_click", {"ref": "m:app.preferences"})
            shown = call("app_wait", {"for": "dialog", "timeout_s": 10})["satisfied"]
            read = "Preferences" in call("widget_list", {"target": "dialog"})["tree"]
            call("dialog_answer", {"button": "cancel"})
            return shown and read and not call("app_state")["dialogs"]

        try:
            names = {tool["name"] for tool in copy.client.ask("tools/list")["tools"]}
            held(f"{len(names)} tools are listed", lambda: len(names) >= 60)
            held("the copy is in test mode, on its own folder", lambda: call("app_state")["agent_test_mode"]["on"])
            held("a printer is added", lambda: call("preset_add_system", {"vendor": "BBL", "model": "Bambu Lab X1 Carbon", "nozzle": "0.4"}))
            held("a cube is added", lambda: call("add_shape", {"shape": "cube"}) and len(call("object_list")["objects"]) == 1)
            held("a setting is changed and read back", lambda: call("settings_set", {"values": {"wall_loops": "4"}})
                 and "4" in json.dumps(call("settings_get", {"keys": ["wall_loops"]})))
            held("its row on the page says so too", lambda: call("settings_page_select", {"page": "Strength"})
                 and '= "4"' in call("widget_list", {"query": "wall_loops"})["tree"])
            held("the cube is selected", lambda: call("object_select", {"objects": [0]}))
            held("supports are painted on it", lambda: call("paint_facets", {"object": 0, "kind": "supports", "select": "normal_direction", "direction": [0, 0, 1], "max_angle": 10, "state": "enforcer"}))
            held("the 3D view is pictured", lambda: png({"target": "canvas"}, "prepare"))
            held("the preview is refused before a slice", lambda: refused("view_set", {"tab": "preview"}, "not_sliced"))
            held("the plate is sliced", lambda: call("plate_slice", timeout=120))
            held("its G-code is read", lambda: call("get_gcode_text", {"max_lines": 5}))
            held("the preview shows five layers", lambda: call("view_set", {"tab": "preview", "layer_range": [1, 5]})["layers"][:2] == [1, 5])
            held("the window is pictured", lambda: png({}, "preview"))
            held("a print is pictured standing still", lambda: copy.client.picture({"target": "canvas"})[0]["view_averaged_of"] >= 4)
            held("a dialog is opened, read and closed", a_dialog)
            held("a menu's entry is found", lambda: "menu_item" in call("widget_list", {"query": "New Project"})["tree"])
            held("a pretend printer reports", lambda: call("pretend_printer_load", {"sample": "x1c"})["printer"]["ams"])
            held("it is taken away", lambda: call("pretend_printer_remove")["loaded"] is False)
            held("the page noted no error", lambda: not call("app_log", {"level": "error"})["lines"])
            held("nothing came to the front", lambda: front() == before)
        finally:
            held("the copy ends when asked", copy.end)
    print(f"{len(failed)} failed; pictures and the log are in {out}")
    return 1 if failed else 0


def start(args):
    copy = Copy(program(args.exe), args.datadir, args.serve, args.arg or [])
    print(json.dumps({"ready": True, "pid": copy.process.pid, "datadir": str(copy.datadir)}), flush=True)
    try:
        return copy.process.wait()
    except KeyboardInterrupt:
        copy.end()
        return 0


def on_running(args):
    try:
        client = Client(args.datadir)
        if args.command == "tools":
            for tool in client.ask("tools/list")["tools"]:
                needs = tool["inputSchema"].get("required", [])
                names = [name if name in needs else f"{name}?" for name in tool["inputSchema"].get("properties", {})]
                print(f"{tool['name']}({', '.join(names)})")
            return 0
        if args.command == "stop":
            print(json.dumps(client.call("app_quit", {"discard": args.discard})))
            return 0
        arguments = json.loads(args.json or "{}")
        content = client.content(args.tool, arguments)
        for part in content:
            if part["type"] == "image":
                if not args.file:
                    sys.exit("--file says where the picture goes")
                Path(args.file).write_bytes(base64.b64decode(part["data"]))
            else:
                print(part["text"])
        return 0
    except Refused as why:
        print(json.dumps({"refused": str(why), "data": why.data}))
        return 1
    except (OSError, KeyError, urllib.error.URLError) as why:
        print(f"No copy answers for {args.datadir} ({why})", file=sys.stderr)
        return 3


def main():
    for stream in (sys.stdout, sys.stderr):
        stream.reconfigure(encoding="utf-8")
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    commands = parser.add_subparsers(dest="command", required=True)
    one = commands.add_parser("start")
    one.add_argument("--exe")
    one.add_argument("--serve", action="store_true", help="no window: the page is served to a browser of yours")
    one.add_argument("--arg", action="append", help="another argument for the app")
    call = commands.add_parser("call")
    call.add_argument("tool")
    call.add_argument("json", nargs="?")
    call.add_argument("--file", help="where the picture of window_screenshot goes")
    stop = commands.add_parser("stop")
    stop.add_argument("--discard", action="store_true", help="drop unsaved changes")
    for each in (one, call, stop, commands.add_parser("tools")):
        each.add_argument("--datadir", required=True)
    own = commands.add_parser("check")
    own.add_argument("--exe")
    own.add_argument("--out", help="where its pictures and log go")
    args = parser.parse_args()
    return {"start": start, "check": check}.get(args.command, on_running)(args)


if __name__ == "__main__":
    sys.exit(main())
