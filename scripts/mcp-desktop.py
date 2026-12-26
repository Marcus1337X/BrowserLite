"""MCP stdio checks on a disposable desktop, never on the user's clipboard."""
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
from mcp_fixture import Fixture, ThreadingHTTPServer

exe = Path(sys.argv[1]).resolve()
if os.environ.get("GITHUB_ACTIONS") != "true" or (exe.parent/"data").exists():
    raise SystemExit("Requires a fresh hosted package")
ids = itertools.count(1)
failures = []


def call(name, **args):
    n = next(ids)
    req = dict(jsonrpc="2.0", id=n, method="tools/call", params=dict(name=name, arguments=args))
    print(json.dumps(req), file=proc.stdin, flush=True)
    reply = json.loads(proc.stdout.readline())
    assert reply["id"] == n
    result = reply["result"]
    raw = result["content"][0]["text"]
    if result.get("isError"):
        raise RuntimeError(raw[:180])
    try:
        return json.loads(raw)
    except ValueError:
        return raw


def web(name, **args):
    return call("agent_browser_"+name, session=str(ident), **args)


def js(expr):
    v = call("browserlite_debug", session=str(ident), method="Runtime.evaluate",
             params={"expression":expr, "returnByValue":True})
    return v["result"].get("value")


def probe(name, validate, **args):
    try:
        result = web(name, **args)
        assert validate(result), "result mismatch"
        print("PASS", name)
    except Exception as error:
        print("FAIL", name, str(error)[:200])
        failures.append(name)


with ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
    server.observed = {}
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    with subprocess.Popen([exe,"--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf8", cwd=exe.parent,
                          env=dict(os.environ,BROWSERLITE_TEST_PORT=str(server.server_port))) as proc:
        try:
            ident = call("browserlite",action="create")["id"]
            web("open",url=base+"/")
            web("focus",selector="#name")
            probe("clipboard_write",lambda v: "written" in str(v) or "lab-write" in str(v),text="lab-write")
            probe("clipboard_read",lambda v: "lab-write" in str(v))
            web("fill",selector="#name",text="lab-copy")
            js("document.querySelector('#name').select()")
            probe("clipboard_copy",lambda v: "lab-copy" in str(web("clipboard_read")))
            web("fill",selector="#name",text="")
            probe("clipboard_paste",lambda v: js("document.querySelector('#name').value")=="lab-copy")
            target = exe.parent/"direct.txt"
            probe("download",lambda v: target.read_bytes()==b"lab-download",selector="#save",path=str(target))
            js("setTimeout(()=>document.querySelector('#save').click(),800)")
            target = exe.parent/"waited.txt"
            probe("wait_for_download",lambda v: target.read_bytes()==b"lab-download",
                  path=str(target),waitTimeoutMs=4500)
            web("close")
        finally:
            proc.stdin.close()
            proc.wait(timeout=15)
    server.shutdown()
if failures:
    raise SystemExit("Failed checks: "+", ".join(failures))
