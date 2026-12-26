"""Exercise the packaged desktop in an isolated Windows Actions directory."""
import ctypes
from ctypes import wintypes
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import sqlite3
import subprocess
import sys
import threading
import tempfile
import tomllib
import time

exe = Path(sys.argv[1]).resolve()
db = exe.parent / "data/browser.db"
assert os.environ.get("GITHUB_ACTIONS") == "true" and not db.exists()
user = ctypes.WinDLL("user32", use_last_error=True)
user.SetProcessDPIAware()
enum = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
windows = []
TOP = 40


@enum
def inspect(hwnd, _):
    pid = wintypes.DWORD()
    user.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    if pid.value == gui.pid:
        title = ctypes.create_unicode_buffer(256)
        user.GetWindowTextW(hwnd, title, 256)
        if "就绪" in title.value:
            windows.append(hwnd)
    return True


def ready():
    user.EnumWindows(inspect, 0)
    return windows


def wait(test, seconds=8):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if test():
            return
        assert gui.poll() is None, "Window exited"
        time.sleep(.1)
    raise AssertionError(f"Timeout waiting for {test.__name__} at line {test.__code__.co_firstlineno}")


def click(x, y, right=False, target=None):
    target = target or hwnd
    cursor = wintypes.POINT(round(x * scale), round(y * scale))
    user.ClientToScreen(target, ctypes.byref(cursor))
    user.SetCursorPos(cursor.x, cursor.y)
    point = round(y * scale) << 16 | round(x * scale)
    for message, flags in [(0x200, 0), (0x204 if right else 0x201, 2 if right else 1),
                           (0x205 if right else 0x202, 0)]:
        assert user.PostMessageW(target, message, flags, point)
        # Keep press and release in the same UI update, even if the model refreshes.
        if message == 0x200:
            time.sleep(.08)
    time.sleep(.4)


def preview_window():
    found = []

    @enum
    def collect(handle, _):
        pid = wintypes.DWORD()
        user.GetWindowThreadProcessId(handle, ctypes.byref(pid))
        if pid.value == gui.pid and user.IsWindowVisible(handle):
            title = ctypes.create_unicode_buffer(128)
            user.GetWindowTextW(handle, title, 128)
            if title.value == "BrowserLite · 画面":
                found.append(wintypes.HWND(handle))
        return True

    user.EnumWindows(collect, 0)
    assert len(found) <= 1
    return found[0] if found else None


def window_bounds(handle):
    bounds = wintypes.RECT()
    assert user.GetWindowRect(handle, ctypes.byref(bounds))
    return bounds.left, bounds.top, bounds.right, bounds.bottom


def preview_round_trips():
    click(80, row)
    click(first_tab + 90 + gap, TOP / 2)

    def open_view():
        if not preview_window():
            click(mid, height / 2)
        return preview_window()

    for maximized in (False, True):
        if maximized:
            user.ShowWindow(hwnd, 3)
            wait(lambda: user.IsZoomed(hwnd))
            time.sleep(.5)
        before = window_bounds(hwnd)
        for y in (sh / 2, 12):
            wait(open_view, 15)
            view = preview_window()
            wait(lambda: window_bounds(view) == (0, 0, sw, sh))
            click(sw / scale / 2, y / scale, target=view)
            wait(lambda: not preview_window())
            time.sleep(.5)
            assert bool(user.IsZoomed(hwnd)) == maximized
            assert window_bounds(hwnd) == before
    user.ShowWindow(hwnd, 9)
    wait(lambda: not user.IsZoomed(hwnd))
    click(first_tab, TOP / 2)
    print("Preview closes on single click and preserves normal and maximized bounds")


def envs():
    with sqlite3.connect(db) as conn:
        return [(i, json.loads(c)) for i, c in conn.execute("SELECT id,cfg FROM env WHERE cfg IS NOT NULL")]


class Fixture(BaseHTTPRequestHandler):
    good = True
    checks = 0
    collecting = threading.Event()
    resume = threading.Event()

    def do_GET(self):
        if self.path == "/profile":
            self.send_response(200)
            self.send_header("Content-Type", "text/html")
            self.end_headers()
            self.wfile.write(b"<!doctype html><title>GUI session</title>")
            return
        direct = self.path == "/exit-test"
        if not direct and self.path != f"http://127.0.0.1:{self.server.server_port}/exit-test":
            return self.send_error(403)
        if direct and not Fixture.resume.is_set():
            Fixture.collecting.set()
            Fixture.resume.wait(3)
        if not direct:
            Fixture.checks += 1
        self.send_response(200)
        self.end_headers()
        report = dict(ip="198.51.100.10", timezone="Europe/Berlin", country_code="DE") if direct else dict(
            ip="203.0.113.42" if self.good else "invalid", timezone="Asia/Tokyo", country_code="JP")
        self.wfile.write(json.dumps(report).encode())


def call(action, **args):
    return tool("browserlite", action=action, **args)


def tool(name, **args):
    msg = dict(jsonrpc="2.0", id=1, method="tools/call",
               params=dict(name=name, arguments=args))
    mcp.stdin.write(json.dumps(msg) + "\n")
    mcp.stdin.flush()
    return json.loads(mcp.stdout.readline())["result"]


with ThreadingHTTPServer(("127.0.0.1", 0), Fixture) as server, tempfile.TemporaryDirectory() as sandbox:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    os.environ["BROWSERLITE_TEST_PORT"] = str(server.server_port)
    codex_home = Path(sandbox) / "测试 Codex"
    codex_home.mkdir()
    config = codex_home / "config.toml"
    original = '[mcp_servers.other]\ncommand = "other"\n'
    config.write_text(original, encoding="utf8")
    gui = subprocess.Popen([exe, "--gui"], env=dict(os.environ, CODEX_HOME=str(codex_home)))
    try:
        wait(ready, 70)
        assert not envs()
        hwnd = wintypes.HWND(windows[0])
        # Windows runners can start with the bottom/right edges off screen.
        sw, sh = user.GetSystemMetrics(0), user.GetSystemMetrics(1)
        assert user.SetWindowPos(hwnd, 0, 0, 0, min(sw, 1000), min(sh - 48, 760), 4)
        time.sleep(.5)
        rect = wintypes.RECT()
        assert user.GetClientRect(hwnd, ctypes.byref(rect))
        scale = user.GetDpiForWindow(hwnd)/96
        width, height = rect.right/scale, rect.bottom/scale
        bar = max(48, min(67, height*.0854))
        row = TOP + bar + 30
        mid = width/2
        print("Ready", width, height, scale)
        gap = max(8, min(26, (width - 788) / 4))
        first_tab = max(184, min(218, width * .2094)) + 45
        click(first_tab + 3 * (90 + gap), TOP / 2)
        command_y = TOP + bar + (height - TOP - 2 * bar) / 6 + 21.5
        previous = user.GetClipboardSequenceNumber()
        click(260, command_y)
        wait(lambda: user.GetClipboardSequenceNumber() != previous)
        assert config.read_text(encoding="utf8") == original
        clipboard = user.GetClipboardSequenceNumber()
        time.sleep(.6)
        click(width - 89, command_y)
        time.sleep(.6)
        wait(lambda: "BrowserLite" in config.read_text(encoding="utf8"))
        servers = tomllib.loads(config.read_text(encoding="utf8"))["mcp_servers"]
        assert servers["other"] == {"command":"other"}
        assert servers["BrowserLite"] == {"command":str(exe),"args":["--mcp"]}
        assert user.GetClipboardSequenceNumber() == clipboard
        print("Copy and one-click setup use separate controls")
        click(first_tab, TOP / 2)
        click(90, height - bar * 1.5)
        assert Fixture.collecting.wait(40), "Browser never reached exit detection"
        try:
            assert not envs(), "New environment published before collection"
            with sqlite3.connect(db) as conn:
                assert conn.execute("SELECT owner FROM env WHERE owner IS NOT NULL").fetchall() == [(gui.pid,)]
        finally:
            Fixture.resume.set()
        wait(lambda: len(envs()) == 1, 35)
        ident, env = envs()[0]
        with sqlite3.connect(db) as conn:
            assert not conn.execute("SELECT 1 FROM log WHERE id=?", (ident,)).fetchone(), "Initial probe logged"
            assert not conn.execute("SELECT 1 FROM env WHERE owner IS NOT NULL").fetchone()
            report = json.loads(conn.execute("SELECT report FROM exit_info WHERE env=?", (ident,)).fetchone()[0])
            fields = report["observed"]
            for key in ("cores", "memory", "vendor", "renderer", "screen", "available", "userAgent", "platform"):
                assert fields.get(key), key
            assert fields["timezone"] == "Europe/Berlin" and fields["language"] == "de-DE", fields
        assert not (exe.parent / "data/profiles" / str(ident)).exists()
        print("Hidden while collecting, visible with hardware, graphics, system, screen and locale; slot released")
        time.sleep(.4)
        assert env["name"] == "环境 01" and env["seed"] and "region" not in env
        print("Empty start and create passed")
        click(80, row, True)
        click(122, row + 22)
        click(mid + 176, height/2 + 25)
        click(mid + 165, height/2 + 119)
        wait(lambda: envs()[0][1]["seed"] != env["seed"])
        assert envs()[0][0] == ident
        with sqlite3.connect(db) as conn:
            assert conn.execute(
                "SELECT tool,json_extract(args,'$.action') FROM log WHERE id=?", (ident,)
            ).fetchall() == [("browserlite", "edit")]
        print("Right-click edit, seed refresh and stable ID passed")
        with subprocess.Popen([exe, "--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                              encoding="utf8") as mcp:
            direct = json.loads(call("network_test", id=ident)["content"][0]["text"])["network"]
            assert direct["ip"] == "198.51.100.10" and direct["region"] == "DE"
            proxy = f"http://127.0.0.1:{server.server_port}"
            result = call("edit", id=ident, config={"proxy": proxy})
            assert not result.get("isError"), result
            assert envs()[0][1]["proxy"] == proxy
            after_edit = json.loads(result["content"][0]["text"])["state"]["environments"][0]
            measured = after_edit["network"]["observed"]
            assert measured["cores"] and measured["memory"] and measured["screen"]
            assert measured["timezone"] == "Asia/Tokyo" and measured["language"] == "ja-JP"
            saved_seed = after_edit["config"]["seed"]
            def gui_saved():
                with sqlite3.connect(db) as conn:
                    return conn.execute(
                        "SELECT count(*) FROM log WHERE id=? AND json_extract(args,'$.source')='GUI'",
                        (ident,)
                    ).fetchone()[0] == 2
            # Re-open the saved proxy, then force a failed save. The modal must
            # stay open to allow retry without retyping or overwriting the DB.
            click(80, row, True)
            click(122, row + 60)
            time.sleep(.65)
            Fixture.good = False
            previous = Fixture.checks
            click(mid + 166, height/2 + 194)
            wait(lambda: Fixture.checks > previous)
            time.sleep(1)
            assert envs()[0][1]["proxy"] == proxy
            Fixture.good = True
            previous = Fixture.checks
            click(mid + 166, height/2 + 194)
            wait(lambda: Fixture.checks > previous)
            wait(gui_saved, 40)
            assert envs()[0][1]["seed"] == saved_seed
            print("GUI requires a fresh proxy check on every save, retry passed")
            Fixture.good = False
            result = call("edit", id=ident, config={"proxy": proxy, "name": "invalid"})
            assert result.get("isError") and envs()[0][1]["name"] == env["name"]
            result = call("edit", id=ident, config={"proxy": "http://127.0.0.1:1"})
            assert result.get("isError") and envs()[0][1]["proxy"] == proxy
            report = json.loads(call("network_test", id=ident)["content"][0]["text"])["network"]
            assert report["ip"] == "203.0.113.42" and report["language"] == "ja-JP"
            assert report["timezone"] == "Asia/Tokyo" and report["region"] == "JP"
            assert report["observed"]["timezone"] == "Asia/Tokyo"
            assert report["observed"]["memory"] == measured["memory"]
            print("Verified proxy exit and rollback on invalid IP or unavailable proxy")
            assert not call("edit", id=ident, config={"proxy": None}).get("isError")
            restored = json.loads(call("network_test", id=ident)["content"][0]["text"])["network"]
            assert restored["region"] == "DE" and restored["ip"] == direct["ip"]
            assert restored["observed"]["timezone"] == "Europe/Berlin"
            assert restored["observed"]["language"] == "de-DE"
            assert envs()[0][1]["seed"] == saved_seed
            for key in ("cores", "memory", "screen", "platform", "userAgent"):
                assert restored["observed"][key] == measured[key], key
            print("Direct exit on creation and after clearing proxy passed")
            for i in range(9):
                assert not call("copy", id=ident, config={"name":str(i)}).get("isError")
            assert call("copy", id=ident).get("isError") and len(envs()) == 10
            for current, _ in envs():
                if current != ident:
                    assert not call("delete", id=current).get("isError")
            print("Ten-environment limit passed")
            opened = tool("agent_browser_open", session=str(ident), url="about:blank")
            assert not opened.get("isError"), opened

            def running():
                with sqlite3.connect(db) as conn:
                    return conn.execute(
                        "SELECT owner IS NOT NULL FROM env WHERE id=?", (ident,)
                    ).fetchone()[0]

            time.sleep(4.5)  # Let the GUI see the MCP-owned environment.
            before_stop = envs()
            assert running()
            click(80, row, True)
            click(122, row + 96)
            click(mid - 65, height/2 + 41)
            assert running()
            click(80, row, True)
            click(122, row + 96)
            click(mid + 65, height/2 + 41)
            wait(lambda: not running(), 15)
            assert envs() == before_stop
            assert not call("list").get("isError")
            print("Cancel and confirm stop preserve the environment and MCP connection")
            # The same row now starts the profile without a confirmation.
            def gui_running():
                with sqlite3.connect(db) as conn:
                    return conn.execute(
                        "SELECT 1 FROM gui_session JOIN env USING(id) WHERE id=? AND owner=?",
                        (ident, gui.pid)
                    ).fetchone()

            time.sleep(.6)
            click(80, row, True)
            click(122, row + 96)
            wait(gui_running, 45)
            attached = tool("agent_browser_snapshot", session=str(ident))
            assert not attached.get("isError"), attached
            assert gui_running()
            # about:blank can omit deviceMemory. An incomplete observation must
            # leave the saved measurements intact until a secure page is open.
            blank = call("fingerprint_refresh", id=ident)
            if blank.get("isError"):
                print("Blank page:", blank["content"][0]["text"])
                assert "未取得完整系统和硬件信息" in blank["content"][0]["text"], blank
                with sqlite3.connect(db) as conn:
                    saved = conn.execute("SELECT report FROM exit_info WHERE env=?", (ident,)).fetchone()
                assert json.loads(saved[0])["observed"]["memory"] == measured["memory"]
            opened = tool("agent_browser_open", session=str(ident),
                          url=f"http://127.0.0.1:{server.server_port}/profile")
            assert not opened.get("isError"), opened
            refreshed = call("fingerprint_refresh", id=ident)
            assert not refreshed.get("isError"), refreshed
            actual = json.loads(refreshed["content"][0]["text"])["network"]["observed"]
            assert actual["memory"] == measured["memory"] and actual["cores"] == measured["cores"]
            print("GUI session measurements on loopback passed")
            preview_round_trips()
            mcp.stdin.close()
            mcp.wait(timeout=12)
            assert gui_running()
            click(80, row, True)
            click(122, row + 96)
            click(mid + 65, height/2 + 41)
            wait(lambda: not running(), 15)
            assert not gui_running() and envs() == before_stop
            print("GUI start, MCP attach, disconnect and stop passed")
        time.sleep(4.5)  # Wait for the next background environment snapshot.
        click(80, row, True)
        click(122, row + 134)
        click(mid + 65, height/2 + 41)
        wait(lambda: not envs())
        print("Confirm removal and empty list passed")

        def caption_button(from_right):
            assert user.GetClientRect(hwnd, ctypes.byref(rect))
            click(rect.right / scale - (from_right + .5) * 46, TOP / 2)

        caption_button(1)
        wait(lambda: user.IsZoomed(hwnd))
        caption_button(1)
        wait(lambda: not user.IsZoomed(hwnd))
        caption_button(2)
        wait(lambda: user.IsIconic(hwnd))
        user.ShowWindow(hwnd, 9)  # SW_RESTORE
        wait(lambda: not user.IsIconic(hwnd))
        caption_button(0)
        assert gui.wait(timeout=10) == 0
        print("Maximize, restore, minimize and close passed")
    finally:
        if gui.poll() is None:
            if windows:
                user.PostMessageW(wintypes.HWND(windows[0]), 0x10, 0, 0)
            else:
                gui.terminate()
        gui.wait(timeout=10)
        server.shutdown()
    assert gui.returncode == 0
