"""Run only on the hosted Windows runner with the staged BrowserLite.exe."""
import http.server
import json
import os
from pathlib import Path
import subprocess
import socketserver
import sqlite3
import sys
import threading

from webgl_probe import PIXEL_TEST, verify_pixel

exe = Path(sys.argv[1])
version = "159.0.8154.58"


class Page(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        self.send_response(200)
        if self.path.endswith("/exit-test"):
            self.send_header("Content-Type", "application/json")
            self.end_headers()
            self.wfile.write(b'{"ip":"203.0.113.42","country_code":"JP","timezone":"Asia/Tokyo"}')
            return
        self.send_header("Content-Type", "text/html")
        self.end_headers()
        self.wfile.write(b"<title>BrowserLiteFixture</title><button>Ready</button>")


def check_har(path):
    entries = json.loads(path.read_text(encoding="utf-8"))["log"]["entries"]
    assert any(e["request"]["url"] == url for e in entries), entries


class AuthProxy(socketserver.StreamRequestHandler):
    """Synthetic SOCKS endpoint: never connects to any external destination."""
    def handle(self):
        self.connection.settimeout(6)
        try:
            self.exchange()
        except (OSError, EOFError):
            return

    def take(self, size):
        data = self.rfile.read(size)
        if len(data) != size:
            raise EOFError()
        return data

    def field(self):
        return self.take(self.take(1)[0])

    def exchange(self):
        if self.take(1) != b"\x05" or 2 not in self.field():
            self.wfile.write(b"\x05\xff")
            return
        self.wfile.write(b"\x05\x02")
        if (self.take(1), self.field(), self.field()) != (b"\x01", b"fixture", b"p@ss"):
            self.wfile.write(b"\x01\x01")
            return
        self.wfile.write(b"\x01\x00")
        if self.take(3) != b"\x05\x01\x00":
            return
        atype = self.take(1)[0]
        if atype == 3:
            host = self.field()
        elif atype in (1, 4):
            host = self.take(4 if atype == 1 else 16)
        else:
            return
        port = int.from_bytes(self.take(2), "big")
        if host == b"relay-proof.test" and port == 80:
            data = b"<title>AuthenticatedRelay</title><p>RelayPassed</p>"
        elif host in (b"\x7f\x00\x00\x01", b"127.0.0.1") and port == self.server.exit_port:
            data = b'{"ip":"203.0.113.42","country_code":"JP","timezone":"Asia/Tokyo"}'
        else:
            self.wfile.write(b"\x05\x02\x00\x01" + bytes(6))
            return
        self.wfile.write(b"\x05\x00\x00\x01" + bytes(6))
        if not self.rfile.readline(8192).startswith(b"GET "):
            return
        while self.rfile.readline(8192) not in (b"\r\n", b""):
            pass
        self.wfile.write(b"HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: "
                         + str(len(data)).encode() + b"\r\n\r\n" + data)


def check_socks(exit_port):
    with socketserver.ThreadingTCPServer(("127.0.0.1", 0), AuthProxy) as proxy:
        proxy.daemon_threads = True
        proxy.exit_port = exit_port
        threading.Thread(target=proxy.serve_forever, daemon=True).start()
        endpoint = f"socks5://fixture:p%40ss@127.0.0.1:{proxy.server_address[1]}"
        calls = [
            ("browserlite", dict(action="proxy_test", config={"proxy": endpoint.replace("p%40ss", "wrong")})),
            ("browserlite", dict(action="edit", config={"proxy": endpoint})),
            ("agent_browser_open", dict(url="http://relay-proof.test/")),
            ("agent_browser_get_text", dict(selector="body")),
            ("agent_browser_close", {}),
            ("browserlite", dict(action="edit", config={"proxy": None})),
        ]
        lines = [json.dumps(dict(jsonrpc="2.0", id=i, method="tools/call",
                                 params=dict(name=n, arguments=a))) for i, (n, a) in enumerate(calls)]
        try:
            result = subprocess.run([exe, "--mcp"], input="\n".join(lines)+"\n",
                                    env=dict(os.environ, BROWSERLITE_TEST_PORT=str(exit_port)),
                                    capture_output=True, encoding="utf-8", timeout=90, check=True)
            responses = [json.loads(line) for line in result.stdout.splitlines()]
            assert len(responses) == len(calls)
            for i, reply in enumerate(responses):
                assert reply["id"] == i and "result" in reply, reply
                assert bool(reply["result"].get("isError")) == (i == 0), reply
            assert "RelayPassed" in str(responses[3]), responses[3]
            def edited_profile(i):
                result = json.loads(responses[i]["result"]["content"][0]["text"])
                return next(e for e in result["state"]["environments"] if e["id"] == result["id"])
            proxied, direct = edited_profile(1), edited_profile(5)
            assert proxied["config"]["seed"] == direct["config"]["seed"]
            for key in ("cores", "memory", "userAgent", "screen", "platform"):
                assert proxied["network"]["observed"][key] == direct["network"]["observed"][key], key
            print("Proxy save and removal return measured fields with the original seed")
        finally:
            proxy.shutdown()
    print("Authenticated SOCKS5 browser navigation, remote DNS and password rejection passed")


with http.server.ThreadingHTTPServer(("127.0.0.1", 0), Page) as server:
    threading.Thread(target=server.serve_forever, daemon=True).start()
    url = f"http://127.0.0.1:{server.server_port}/"
    har = exe.parent / "data" / "mcp.har"
    commands = [
        ("browserlite", dict(action="list")),
        ("agent_browser_state_list", {}),
        ("agent_browser_open", dict(url="about:blank")),
        ("agent_browser_network_har_start", {}),
        ("agent_browser_open", dict(url=url)),
        ("agent_browser_snapshot", {}),
        ("agent_browser_network_har_stop", dict(path=str(har))),
        ("browserlite_debug", dict(method="Runtime.evaluate",
                                   params=dict(expression=PIXEL_TEST, returnByValue=True))),
        ("browserlite", dict(action="status")),
        ("browserlite", dict(action="network_refresh")),
        ("browserlite", dict(action="fingerprint_refresh")),
        ("agent_browser_element", dict(action="text", selector="body")),
        ("agent_browser_get_text", dict(selector="body")),
        ("agent_browser_navigation", dict(action="invalid")),
        ("agent_browser_close", {}),
        ("browserlite", dict(action="proxy_parse", config={"proxy":"localhost:3128"})),
        ("browserlite", dict(action="proxy_test", config={"proxy":url})),
        ("browserlite", dict(action="network_refresh")),
        ("browserlite", dict(action="regenerate")),
        ("browserlite", dict(action="list")),
    ]
    lines = [json.dumps(dict(jsonrpc="2.0", id=i, method="tools/call",
                             params=dict(name=name, arguments=args)))
             for i, (name, args) in enumerate(commands, 1)]
    result = subprocess.run([exe, "--mcp"], input="\n".join(lines)+"\n",
                            env=dict(os.environ, BROWSERLITE_TEST_PORT=str(server.server_port)),
                            capture_output=True, encoding="utf-8", timeout=180, check=True)
    replies = [json.loads(line) for line in result.stdout.splitlines()]
    assert len(replies) == len(commands), result.stderr
    for i, reply in enumerate(replies, 1):
        assert reply["id"] == i and "result" in reply, reply
        assert bool(reply["result"].get("isError")) == (i in (2, 14)), reply
    def selected(state):
        return next(e["config"] for e in state["environments"] if e["default"])
    initial = selected(json.loads(replies[0]["result"]["content"][0]["text"]))
    assert initial["kernel"] == version and initial["seed"] > 0
    assert "Ready" in str(replies[5])
    def payload(index):
        return json.loads(replies[index]["result"]["content"][0]["text"])
    assert payload(8)["running"]["id"] and payload(8)["maxSessions"] == 1
    assert all(payload(8)[k] for k in ("cpu", "memory", "disk"))
    assert payload(9)["network"]["ip"] == "203.0.113.42"
    assert payload(10)["network"]["observed"]["cores"] > 0
    assert all("Ready" in str(replies[i]["result"]) for i in (11, 12))
    assert payload(15)["protocol"] == "socks5"
    assert payload(16)["ip"] == "203.0.113.42"
    assert payload(17)["network"]["observed"]["cores"] > 0
    updated = selected(payload(19))
    assert updated["seed"] != initial["seed"] and selected(payload(18)["state"]) == updated
    print("MCP status, network, fingerprint, proxy and seed operations passed")
    pixel = payload(7)["result"]["value"]
    verify_pixel(pixel)
    print("MCP WebGL pixel readback passed", pixel)
    check_har(har)
    print("MCP navigation, snapshot, HAR and close passed")
    check_socks(server.server_port)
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
