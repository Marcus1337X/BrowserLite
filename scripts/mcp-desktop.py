"""MCP stdio checks on a disposable desktop, never on the user's clipboard."""
import sqlite3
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
network_only = os.environ.get("NETWORK_ONLY") == "true"
if network_only:
    import mcp_network
full = not network_only and os.environ.get("ALL_TOOLS") == "true"
passed, actions = set(), set()


def rpc(method, **params):
    n = next(ids)
    req = dict(jsonrpc="2.0", id=n, method=method, params=params)
    print(json.dumps(req), file=proc.stdin, flush=True)
    reply = json.loads(proc.stdout.readline())
    assert reply["id"] == n
    return reply["result"]


def call(tool_name, **args):
    result = rpc("tools/call", name=tool_name, arguments=args)
    if not result.get("isError"):
        passed.add(tool_name)
        if tool_name == "browserlite":
            actions.add(args["action"])
    if result["content"][0]["type"] == "image":
        return result["content"][0]["mimeType"]
    raw = result["content"][0]["text"]
    if result.get("isError"):
        raise RuntimeError(raw[:180])
    try:
        return json.JSONDecoder().raw_decode(raw.lstrip())[0]
    except ValueError:
        return raw


def web(tool_name, **args):
    return call("agent_browser_"+tool_name, session=str(ident), **args)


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
    if full:
        suite.requests(app, rows, base)
    app("record_stop")


def confirmation():
    for name,expected in [("deny","Run"),("confirm","Done")]:
        parked = web("click",selector="#go")["data"]
        token = parked["confirmation_id"]
        try:
            web(name,id="wrong-token")
        except RuntimeError as error:
            check("reject stale "+name, "mismatch" in str(error).lower() and "environments" not in str(error))
        else:
            check("reject stale "+name,False)
        web(name,id=token)
        check(name,js("document.querySelector('#go').textContent")==expected)


def react():
    assert js("typeof window.__REACT_DEVTOOLS_GLOBAL_HOOK__")=="object"
    for lib in ("react","react-dom"):
        assert js("""new Promise(resolve=>{
            const s=document.createElement('script');
            s.onload=()=>resolve(true);s.onerror=()=>resolve(false);
            s.src='/LIB.js';document.head.appendChild(s)
        })""".replace("LIB",lib))
    js("""window.labRoot=ReactDOM.createRoot(document.body.appendChild(document.createElement('div')));
          window.Probe=function Probe({n}){return React.createElement('p',null,'lab '+n)};
          labRoot.render(React.createElement(Probe,{n:1}));true""")
    web("wait_for_text",text="lab 1",waitTimeoutMs=3000)
    data = web("react_tree",json=True)["data"]
    node = next(n for n in data["nodes"] if n["name"]=="Probe")
    check("react_tree",node["id"]>=0)
    check("react_inspect","Probe" in str(web("react_inspect",id=node["id"],json=True)))
    web("react_suspense",json=True)
    web("react_renders",action="start",json=True)
    js("labRoot.render(React.createElement(Probe,{n:2}));true")
    web("wait_for_text",text="lab 2",waitTimeoutMs=3000)
    stats = web("react_renders",action="stop",json=True)["data"]
    check("react_renders",stats["totalRenders"]>0)


def removal():
    call("browserlite",action="delete",id=ident)
    data = exe.parent/"data"
    with sqlite3.connect((data/"browser.db").as_uri()+"?mode=ro",uri=True) as db:
        tables = ["flows","bodies","recording","events","log","tasks","debugging","exit_info"]
        if db.execute("SELECT 1 FROM sqlite_master WHERE name='recording_changes'").fetchone():
            tables.append("recording_changes")
        for table in tables:
            key = "id" if table=="log" else "env"
            check("remove "+table,not db.execute(f"SELECT 1 FROM {table} WHERE {key}=?",(ident,)).fetchone())
    check("released session",not list((data/"sessions").glob(str(ident)+".*")))
    check("removed profile",not (data/"profiles"/str(ident)).exists())


def desktop():
    web("focus",selector="#name")
    probe("clipboard_write",lambda v: "written" in str(v) or "lab-write" in str(v),text="lab-write")
    probe("clipboard_read",lambda v: "lab-write" in str(v))
    web("fill",selector="#name",text="lab-copy")
    js("document.querySelector('#name').select()")
    # Verify the selected text through paste, independently of read permission.
    probe("clipboard_copy",lambda v: True)
    web("fill",selector="#name",text="")
    probe("clipboard_paste",lambda v: js("document.querySelector('#name').value")=="lab-copy")
    js("setTimeout(()=>document.querySelector('#save').click(),800);true")
    target = exe.parent/"waited.txt"
    probe("wait_for_download",lambda v: target.read_bytes()==b"lab-download",
          path=str(target),waitTimeoutMs=4500)
    target = exe.parent/"direct.txt"
    probe("download",lambda v: target.read_bytes()==b"lab-download",selector="#save",path=str(target))
    for test in (confirmation,react):
        try:
            test()
        except Exception as exc:
            print("FAIL",test.__name__,str(exc)[:180])
            failures.append(test.__name__)
    web("close")
    web("open",url=base+"/")
    check("clipboard reset", "lab-copy" not in str(web("clipboard_read")))
    if full:
        suite.exercise(web, js, call, check, ident, other, base, exe.parent, server)
    web("close")
    if full:
        suite.isolation(web, js, call, check, ident, other, base)


handler = mcp_network.NetworkFixture if network_only else Fixture
with ThreadingHTTPServer(("127.0.0.1",0),handler) as server:
    server.observed = {}
    server.libraries = {} if network_only else {"/"+lib+".js":(exe.parent/"node_modules"/lib/"umd"/(lib+".production.min.js")).read_bytes()
                        for lib in ("react","react-dom")}
    threading.Thread(target=server.serve_forever, daemon=True).start()
    base = f"http://127.0.0.1:{server.server_port}"
    with subprocess.Popen([exe,"--mcp"], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                          encoding="utf8", cwd=exe.parent,
                          env=dict(os.environ,BROWSERLITE_TEST_PORT=str(server.server_port),
                                   AGENT_BROWSER_CONFIRM_ACTIONS="click")) as proc:
        try:
            if full:
                import mcp_suite as suite
                catalog = suite.catalog(rpc)
            ident = call("browserlite",action="create")["id"]
            if full:
                other = suite.setup(call, ident)
            call("browserlite",action="record_start",id=ident)
            web("open",url=base+"/")
            network()
            if network_only:
                mcp_network.run(web, js, call, check, ident, base, exe.parent)
            else:
                desktop()
            removal()
            if full:
                suite.coverage(catalog, passed, actions, check)
        finally:
            proc.stdin.close()
            proc.wait(timeout=15)
            if full and os.environ.get("MCP_ROUND_FILE") and "catalog" in globals():
                Path(os.environ["MCP_ROUND_FILE"]).write_text(json.dumps({
                    "tools":sorted(catalog), "passed":sorted(passed), "actions":sorted(actions),
                    "failures":failures
                }),encoding="utf8")
    server.shutdown()
if failures:
    raise SystemExit("Failed checks: "+", ".join(failures))
