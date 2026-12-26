"""Run only on the hosted Windows runner with the staged BrowserLite.exe."""
import http.server
import json
import os
from pathlib import Path
import subprocess
import sqlite3
import sys
import threading

from webgl_probe import PIXEL_TEST, verify_pixel

exe = Path(sys.argv[1])
version = "159.0.8154.58"


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b"<title>BrowserLiteFixture</title><button>Ready</button>")


def check_har(path):
    entries = json.loads(path.read_text(encoding="utf-8"))["log"]["entries"]
    assert any(e["request"]["url"] == url for e in entries), entries


with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Page) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    har = exe.parent / "data" / "mcp.har"
    commands = [
        ("browserlite", dict(action="list")),
        ("browserlite", dict(action="export")),
        ("agent_browser_open", dict(url="about:blank")),
        ("agent_browser_network_har_start", {}),
        ("agent_browser_open", dict(url=url)),
        ("agent_browser_snapshot", {}),
        ("agent_browser_network_har_stop", dict(path=str(har))),
        ("browserlite_debug", dict(method="Runtime.evaluate",
                                   params=dict(expression=PIXEL_TEST, returnByValue=True))),
        ("agent_browser_close", {}),
    ]
    lines = [json.dumps(dict(jsonrpc="2.0", id=i, method="tools/call",
                             params=dict(name=name, arguments=args)))
             for i, (name, args) in enumerate(commands, 1)]
    result = subprocess.run([exe, "--mcp"], input="\n".join(lines)+"\n",
                            capture_output=True, encoding="utf-8", timeout=180, check=True)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    assert len(replies) == len(commands), result.stderr
    for i, reply in enumerate(replies, 1):
        assert reply["id"] == i and "result" in reply and not reply["result"].get("isError"), reply
    initial = json.loads(replies[1]["result"]["content"][0]["text"])
    assert initial["kernel"] == version and initial["seed"] > 0
    assert "Ready" in str(replies[5])
    pixel = json.loads(replies[-2]["result"]["content"][0]["text"])["result"]["value"]
    verify_pixel(pixel)
    print("MCP WebGL pixel readback passed", pixel)
    check_har(har)
    print("MCP navigation, snapshot, HAR and close passed")
    chrome, = (exe.parent / "data" / "kernels").rglob("chrome.exe")
    env = dict(os.environ, AGENT_BROWSER_EXECUTABLE_PATH=str(chrome),
               AGENT_BROWSER_SOCKET_DIR=str(exe.parent / "data" / "sessions"))
    def cli(*args):
        return subprocess.check_output([exe, "--session", "fixture", *args], env=env, timeout=60)
    har = har.with_name("cli.har")
    try:
        cli("open", "about:blank")
        cli("network", "har", "start")
        cli("open", url)
        assert b"Ready" in cli("snapshot")
        cli("network", "har", "stop", str(har))
        check_har(har)
    finally:
        cli("close")
    print("CLI navigation, snapshot, HAR and close passed")
    db = exe.parent / "data" / "browser.db"
    with sqlite3.connect(db) as conn:
        conn.execute("DELETE FROM migrations WHERE name='chromix-159'")
        ident, original = conn.execute("SELECT id,cfg FROM env WHERE selected=1").fetchone()
        conf = json.loads(original)
        conf["kernel"]="150.0.7871.186"
        conn.execute("UPDATE env SET cfg=? WHERE id=?",(json.dumps(conf),ident))
        conn.execute("INSERT OR REPLACE INTO exit_info VALUES(?,?)",(ident,'{"observed":{"cores":99}}'))
    subprocess.run([exe,"--prepare"],timeout=60,check=True)
    with sqlite3.connect(db) as conn:
        assert json.loads(conn.execute("SELECT cfg FROM env WHERE id=?",(ident,)).fetchone()[0])==json.loads(original)
        assert not conn.execute("SELECT 1 FROM exit_info WHERE env=?",(ident,)).fetchone()
    print("Legacy environment migrated, seed and ID retained")
    server.shutdown()
