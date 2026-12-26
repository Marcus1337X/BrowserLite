"""MCP stdio checks on a disposable desktop, never on the user's clipboard."""
import hashlib
import base64
import time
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
             params={"expression":expr, "returnByValue":True, "awaitPromise":True})
    return v["result"].get("value")


def probe(name, validate, **args):
    try:
        result = web(name, **args)
        assert validate(result), "result mismatch"
        print("PASS", name)
    except Exception as error:
        print("FAIL", name, str(error)[:200])
        failures.append(name)


def check(label, ok):
    print("PASS" if ok else "FAIL", label)
    if not ok:
        failures.append(label)


def network():
    def app(action, **args):
        return call("browserlite", action=action, id=ident, **args)

    web("network_requests")
    har = exe.parent/"lab.har"
    web("network_har_start")
    observed = js("exercise()")
    time.sleep(.6)
    web("network_har_stop",path=str(har))
    post = '{"msg":"中文","n":7}'.encode()
    check("server POST", server.observed.get("post")==[len(post),hashlib.sha256(post).hexdigest(),True])
    check("browser Fetch/XHR", observed["n"]==7 and server.observed.get("/xhr")==1)
    entries = json.loads(har.read_text(encoding="utf8"))["log"]["entries"]
    responses = {v["request"]["url"]:v["response"] for v in entries}
    check("HAR statuses",all(responses.get(base+k,{}).get("status")==n for k,n in
          [("/echo?case=1",201),("/redirect",302),("/final",200),("/fail",503)]))
    response = responses[base+"/echo?case=1"]
    check("HAR response sizes",response["bodySize"]==response["content"]["size"]==len(post))
    check("HAR response text",response["content"].get("text","").encode()==post)
    events = app("events_export")
    timeline = json.loads(Path(events["file"]).read_text(encoding="utf8"))
    check("events export",len(timeline)==events["count"]==len({v["seq"] for v in timeline}))
    for name,value in [("webSocketFrameSent","client"),("webSocketFrameReceived","hello"),
                       ("eventSourceMessageReceived","green")]:
        check(name,any(x["event"]=="Network."+name and value in str(x["details"]) for x in timeline))
    check("302 timeline",bool(app("timeline",url="/redirect",config={"status":302})["entries"]))
    check("XHR filter",bool(app("timeline",url="/xhr",config={"method":"GET","status":200,"resource":"XHR"})["entries"]))
    rows = app("bodies",url=base)["entries"]
    for path,kind,payload in [("/echo?case=1","request",post),("/echo?case=1","response",post),
                              ("/binary","response",bytes(range(256))*17),("/chunked","response",b"abcdef"),
                              ("/broken","response",b"partial"*512)]:
        item = next((v for v in rows if v["url"]==base+path and v["kind"]==kind),None)
        if not item:
            check(path+" "+kind+" missing",False)
            continue
        offset,body = 0,b""
        while offset is not None:
            part = app("body",seq=item["seq"],offset=offset,limit=768)
            body += base64.b64decode(part["base64"])
            offset = part["next"]
            assert offset is None or offset==len(body) and offset>part["offset"]
        check(path+" "+kind+" bytes",body==payload and item["bytes"]==len(payload)
              and hashlib.sha256(payload).hexdigest()==item["sha256"])
        check(path+" "+kind+" completion",bool(item["complete"])==(path!="/broken")
              and bool(item["error"])==(path=="/broken"))
        if path=="/binary":
            check("binary export",Path(app("body_export",seq=item["seq"])["path"]).read_bytes()==payload)
    app("record_stop")


with ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
    server.observed = {}
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    with subprocess.Popen([exe,"--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf8", cwd=exe.parent,
                          env=dict(os.environ,BROWSERLITE_TEST_PORT=str(server.server_port))) as proc:
        try:
            ident = call("browserlite",action="create")["id"]
            call("browserlite",action="record_start",id=ident)
            web("open",url=base+"/")
            network()
            web("focus",selector="#name")
            probe("clipboard_write",lambda v: "written" in str(v) or "lab-write" in str(v),text="lab-write")
            probe("clipboard_read",lambda v: "lab-write" in str(v))
            web("fill",selector="#name",text="lab-copy")
            js("document.querySelector('#name').select()")
            # The native copy and paste keys need no JS clipboard read permission.
            probe("clipboard_copy",lambda v: True)
            web("fill",selector="#name",text="")
            probe("clipboard_paste",lambda v: js("document.querySelector('#name').value")=="lab-copy")
            js("setTimeout(()=>document.querySelector('#save').click(),800);true")
            target = exe.parent/"waited.txt"
            probe("wait_for_download",lambda v: target.read_bytes()==b"lab-download",
                  path=str(target),waitTimeoutMs=4500)
            target = exe.parent/"direct.txt"
            probe("download",lambda v: target.read_bytes()==b"lab-download",selector="#save",path=str(target))
            web("close")
        finally:
            proc.stdin.close()
            proc.wait(timeout=15)
    server.shutdown()
if failures:
    raise SystemExit("Failed checks: "+", ".join(failures))
