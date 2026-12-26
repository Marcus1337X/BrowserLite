"""Hosted Windows only. Exercise a packaged EXE against a loopback fixture."""
import base64
import hashlib
import http.server
import itertools
import json
import os
from pathlib import Path
import subprocess
import sys
import threading
import time
import traceback

import psutil

exe = Path(sys.argv[1]).resolve()
suite = sys.argv[2]
reports = Path("results")
reports.mkdir(exist_ok=True)
tests = []
calls = itertools.count(1)
MiB = 1024 * 1024
upload_hash = {}
release_response = threading.Event()
sample = bytes(range(256)) * 256


def block(n):
    return b"a" * 65536 if n == 8 else sample


class Fixture(http.server.BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def do_GET(self):
        if self.path == "/ws":
            self.protocol_version = "HTTP/1.1"
            self.close_connection = True
            key = self.headers["Sec-WebSocket-Key"] + "258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            self.send_response_only(101)
            self.send_header("Upgrade", "websocket")
            self.send_header("Connection", "Upgrade")
            self.send_header("Sec-WebSocket-Accept", base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
            self.end_headers()
            self.wfile.write(b"\x81\x05hello")
            time.sleep(0.5)
            return
        if self.path == "/redirect":
            self.send_response(302)
            self.send_header("Location", "/page")
            self.end_headers()
            return
        self.protocol_version = "HTTP/1.1"
        self.close_connection = True
        self.send_response(200)
        self.send_header("Connection","close")
        if self.path=="/accepted-language":
            self.end_headers()
            self.wfile.write(self.headers.get("Accept-Language","").encode())
            return
        if self.path=="/exit-test":
            self.send_header("Content-Type","application/json")
            self.end_headers()
            self.wfile.write(b'{"ip":"203.0.113.8","country_code":"JP","city":"Tokyo","timezone":{"id":"Asia/Tokyo"}}')
            return
        if self.path in ("/tiny-text","/tiny-binary"):
            binary=self.path=="/tiny-binary"
            data=bytes(range(256)) if binary else "BrowserLite 快速响应".encode()
            self.send_header("Content-Type","application/octet-stream" if binary else "text/plain; charset=utf-8")
            self.send_header("Content-Length",str(len(data)))
            self.end_headers()
            self.wfile.write(data)
            return
        if self.path=="/crash":
            self.send_header("Content-Length",str(MiB))
            self.end_headers()
            for _ in range(4):
                self.wfile.write(sample)
                time.sleep(.03)
            release_response.wait(45)
            return
        if self.path=="/broken":
            self.send_header("Content-Length",str(MiB))
            self.end_headers()
            for _ in range(4):
                self.wfile.write(sample)
                time.sleep(.025)
            return
        if self.path.startswith("/body/"):
            n = int(self.path.split("/")[-1])
            self.send_header("Content-Type", "application/octet-stream")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()
            packet = b"10000\r\n" + block(n) + b"\r\n"
            for _ in range(n * 16):
                self.wfile.write(packet)
                time.sleep(0.002)
            self.wfile.write(b"0\r\n\r\n")
            return
        if self.path == "/error.js":
            self.send_header("Content-Type","application/javascript")
            self.end_headers()
            self.wfile.write(b"function failFixture(){throw new Error('fixture exception')} failFixture();")
            return
        if self.path == "/sse":
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.wfile.write(b"id: 1\ndata: green\n\n")
            return
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.end_headers()
        self.wfile.write(b"""<!doctype html><title>BrowserLite</title>
<button id="dialog" onclick="alert('fixture');document.title='accepted'">Dialog</button>
<div draggable="true" id="source" ondragstart="event.dataTransfer.setData('text/plain','fixture')">Drag me</div>
<div id="drop" ondragover="event.preventDefault()" ondrop="event.preventDefault();this.textContent='dropped'">Drop here</div>
<input type="file" id="file">
<script>
setTimeout(()=>document.body.insertAdjacentHTML('beforeend','<input id="dynamic">'),350)
window.runProbe=function(){
  window.probe=17;
  window.probe++;
}
</script>""")

    def do_POST(self):
        n = int(self.path.split("/")[-1])
        remaining = int(self.headers["Content-Length"])
        h = hashlib.sha256()
        while remaining:
            b = self.rfile.read(min(65536,remaining))
            if not b:
                break
            h.update(b)
            remaining -= len(b)
        upload_hash[n] = h.hexdigest()
        self.send_response(200)
        self.end_headers()
        self.wfile.write(b"posted")


def check(label, fn):
    print("RUN", label)
    start = time.monotonic()
    row = {"name":label}
    try:
        row["data"] = fn()
        row["passed"] = True
    except Exception:
        row["passed"] = False
        row["error"] = traceback.format_exc()[-3000:]
        print(row["error"])
    row["seconds"] = round(time.monotonic()-start, 3)
    tests.append(row)
    (reports / (suite+".json")).write_text(json.dumps(tests, ensure_ascii=False, indent=2), encoding="utf8")
    print("PASS" if row["passed"] else "FAIL", label, row["seconds"])


def rpc(method, params):
    i=next(calls)
    proc.stdin.write(json.dumps(dict(id=i,jsonrpc="2.0",method=method,params=params))+"\n")
    proc.stdin.flush()
    r=json.loads(proc.stdout.readline())
    assert r["id"]==i and "result" in r, str(r)[:300]
    return r["result"]


def tool(tool_name, **args):
    result=rpc("tools/call",dict(name=tool_name,arguments=args))
    if result.get("isError"):
        raise RuntimeError(str(result)[:500])
    t=result["content"][0]["text"]
    try:
        return json.loads(t)
    except ValueError:
        return t


def app(action, **args):
    return tool("browserlite",action=action,**args)


def environment_config(env_id=None):
    return next(e["config"] for e in app("list")["environments"]
                if (e["default"] if env_id is None else e["id"]==env_id))


def web(name, **args):
    return tool("agent_browser_"+name,**args)


def debug(method, **params):
    return tool("browserlite_debug",method=method,params=params)


def js(expression):
    r=debug("Runtime.evaluate",expression=expression,returnByValue=True,awaitPromise=True)
    assert "exceptionDetails" not in r, str(r)[:400]
    return r["result"].get("value")


def eventually(fn, timeout=12):
    deadline=time.monotonic()+timeout
    while time.monotonic()<deadline:
        r=fn()
        if r:
            return r
        time.sleep(.15)
    raise AssertionError("condition timed out")


def event(method):
    return eventually(lambda:app("timeline",config={"event":method})["entries"])


def memory(label, window=None):
    # Include GUI PowerShell descendants as well as detached browser processes.
    samples=[]
    for _ in range(6):
        time.sleep(.5)
        groups={"monitor":{}, "service":{}}
        if window:
            root=psutil.Process(window.pid)
            groups["monitor"]={p.pid:p for p in [root]+root.children(recursive=True)}
        groups["service"]={p.pid:p for p in tracked() if p.pid not in groups["monitor"]}
        groups["combined"]=groups["monitor"] | groups["service"]
        groups["rust"]={}
        groups["chromium"]={}
        for pid,p in groups["service"].items():
            try:
                kind="rust" if Path(p.exe())==exe else "chromium"
                groups[kind][pid]=p
            except psutil.NoSuchProcess:
                continue
        metrics={}
        for pid,p in groups["combined"].items():
            try:
                rss=p.memory_info().rss
                try:
                    private=(p.memory_footprint() if hasattr(p,"memory_footprint") else p.memory_full_info()).uss
                except (AttributeError,psutil.AccessDenied,NotImplementedError):
                    private=None
                metrics[pid]=(rss,private)
            except psutil.NoSuchProcess:
                continue
        row={}
        for name,processes in groups.items():
            values=[metrics[pid] for pid in processes if pid in metrics]
            if values:
                row[name]={"count":len(values),"rssMiB":round(sum(v[0] for v in values)/MiB,2),
                    "ussMiB":round(sum(v[1] for v in values)/MiB,2) if all(v[1] is not None for v in values) else None}
        samples.append(row)
    print("Memory",label,json.dumps(samples[-1]))
    return samples


def browser():
    def tool_surface():
        params={}
        names=set()
        while True:
            page=rpc("tools/list",params)
            for entry in page["tools"]:
                assert entry["name"] not in names
                names.add(entry["name"])
                if entry["name"].startswith("agent_browser_"):
                    keys=entry["inputSchema"].get("properties",{})
                    assert not {"restore","capture","namespace","extraArgs"}.intersection(keys)
            if "nextCursor" not in page:
                break
            params={"cursor":page["nextCursor"]}
        assert {"browserlite","browserlite_debug","agent_browser_set_headers",
                "agent_browser_react_tree","agent_browser_webmcp_list","agent_browser_session_info"} <= names
        assert not any(n.startswith(("agent_browser_auth_","agent_browser_record_",
                                     "agent_browser_flow_","agent_browser_state_")) for n in names)
        for suffix in ("set_geo","set_device","device","set_viewport",
                       "plugin_add","plugin_list","plugin_show","plugin_run",
                       "dashboard_start","dashboard_stop","skills_list","skills_get","skills_path",
                       "stream_enable","stream_disable","stream_status","pip","pip_stop",
                       "chat","install","upgrade","doctor","profiles","connect",
                       "tools_profiles","session_id","session","session_list","inspect",
                       "remove_init_script","get_cdp_url"):
            assert "agent_browser_"+suffix not in names
        assert {"agent_browser_"+suffix for suffix in (
            "navigation","page_info","element","checkbox","key_event","keyboard_input",
            "mouse_button","react_renders","page_logs","get_attr","dialog_accept",
            "dialog_dismiss","network_har_start","network_har_stop")} <= names
        assert not {"agent_browser_get_text","agent_browser_get_title","agent_browser_back"} & names
        print("BrowserLite MCP tool count",len(names))
    check("MCP tool scope and pagination",tool_surface)

    def provision():
        s=app("list")
        assert len(s["environments"])==1 and s["kernels"]==["159.0.8154.58"],s
        e=s["environments"][0]
        assert e["default"] and e["config"]["seed"]
        return e
    check("single EXE first managed environment",provision)
    def settings():
        initial=app("list")
        assert initial["settings"]==dict(maxSessions=1,idleMs=300000,pageSize=50,previewBytes=65536,warningBytes=256*MiB)
        original=initial["environments"][0]["id"]
        custom=dict(mode="custom",seed=42,name="环境 A",group="测试",cores=2,width=960,height=640)
        a=app("create",config=custom)["id"]
        cfg=environment_config(a)
        assert all(cfg[k]==v for k,v in custom.items())
        b=app("copy",id=a)["id"]
        app("delete",id=a)
        assert 100000<=b<=999999 and b not in (a,original)
        assert environment_config(b)==cfg
        app("default",id=b)
        try:
            assert environment_config()==cfg
            assert app("edit",config={"name":"改名"})["id"]==b
            app("regenerate")
            fresh=environment_config()
            assert fresh["mode"]=="random" and fresh["seed"] and fresh["name"]=="改名"
            assert fresh["group"]=="测试" and fresh["cores"]==2
        finally:
            app("default",id=original)
            app("delete",id=b)
        for action in ("import","export","kernel_import","kernel_remove","seed_generate"):
            assert rpc("tools/call",dict(name="browserlite",arguments={"action":action})).get("isError"),action
        for action in ("edit","copy","create"):
            args=dict(action=action,config={"kernel":"159.0.8154.58.1"})
            assert rpc("tools/call",dict(name="browserlite",arguments=args)).get("isError"),action
        assert environment_config()["kernel"]=="159.0.8154.58"
    check("environment lifecycle, default settings and kernel protection",settings)

    check("memory MCP idle",lambda:memory("idle"))
    app("task_start",name="browser")
    app("record_start")
    web("open",url=base+"/redirect")

    def regional():
        result=app("network_test")
        assert result["network"]["ip"]=="203.0.113.8",result
        facts=result["network"]["observed"]
        assert facts["system"] and facts["cores"] and facts["viewport"] and facts["scale"],facts
        assert result["network"]["headless"] and result["network"]["startedAt"],result
        assert facts["userAgent"]==js("navigator.userAgent")
        assert facts["screen"] and facts["available"]
        assert facts["sampleRate"]>0 and facts["channels"]>0
        assert result["observed"]=={"language":"ja-JP","timezone":"Asia/Tokyo"},result
        actual=js("fetch('/accepted-language').then(r=>r.text())")
        assert actual.split(",")[0]=="ja-JP",actual
        for key,value in (("language","fr"),("timezone","Europe/Paris"),("locale","fr-FR"),("region","FR")):
            try:
                app("edit",config={key:value})
            except RuntimeError as error:
                assert "不支持手动指定" in str(error)
            else:
                raise AssertionError("manual override was accepted")
        return result
    check("automatic browser locale, time zone and network API",regional)

    def webgl():
        from webgl_probe import PIXEL_TEST, verify_pixel
        result=js(PIXEL_TEST)
        verify_pixel(result)
        summary=debug("BrowserLite.summary")["result"]["value"]
        assert summary.get("vendor") and summary.get("renderer") and summary.get("webgl"),summary
        assert debug("BrowserLite.fingerprint")["result"]["value"].get("gpu")
        return result
    check("WebGL clear, pixel readback and monitor graphics fields",webgl)

    def optional_fields():
        # The fixture can deny graphics even when the host supports it.
        js("window.originalContext=HTMLCanvasElement.prototype.getContext; HTMLCanvasElement.prototype.getContext=function(kind,...args){return kind.startsWith('webgl')?null:window.originalContext.call(this,kind,...args)};true")
        try:
            for _ in range(2):
                summary=debug("BrowserLite.summary")["result"]["value"]
                assert not {"webgl","renderer","vendor"}.intersection(summary)
                assert summary["cores"] and summary["userAgent"]
                assert all(v is not None and v!="" for v in summary.values())
                detailed=debug("BrowserLite.fingerprint")["result"]["value"]
                assert "gpu" not in detailed and detailed["canvas"].startswith("data:image/")
            assert js("document.title")=="BrowserLite"
        finally:
            js("HTMLCanvasElement.prototype.getContext=window.originalContext;delete window.originalContext")
    check("missing WebGL omits graphics fields and keeps page responsive",optional_fields)

    def gui():
        import ctypes
        from ctypes import wintypes
        user=ctypes.WinDLL("user32",use_last_error=True)
        enum=ctypes.WINFUNCTYPE(wintypes.BOOL,wintypes.HWND,wintypes.LPARAM)
        handles=[]
        @enum
        def inspect(hwnd,_):
            title=ctypes.create_unicode_buffer(256)
            user.GetWindowTextW(hwnd,title,256)
            pid=wintypes.DWORD()
            user.GetWindowThreadProcessId(hwnd,ctypes.byref(pid))
            if "BrowserLite" in title.value and "就绪" in title.value and pid.value == window.pid:
                handles.append(hwnd)
            return True
        window=subprocess.Popen([exe],creationflags=subprocess.CREATE_NEW_CONSOLE)
        try:
            def visible():
                user.EnumWindows(inspect,0)
                return handles
            eventually(visible,35)
            samples=memory("monitor + MCP + page",window)
            before=environment_config()
            hwnd=wintypes.HWND(handles[0])
            rect=wintypes.RECT()
            assert user.GetClientRect(hwnd,ctypes.byref(rect))
            scale=user.GetDpiForWindow(hwnd)/96
            def click(x,y,right=False):
                point=(round(y*scale)<<16)|round(x*scale)
                for message,flags in ((0x200,0),(0x204 if right else 0x201,2 if right else 1),(0x205 if right else 0x202,0)):
                    assert user.PostMessageW(hwnd,message,flags,point)
                    time.sleep(.12)
            width,height=rect.right/scale,rect.bottom/scale
            row=max(48,min(62,height*.0792))+max(48,min(67,height*.0854))+30
            click(80,row,True)
            click(120,row+22)
            click(width/2+177,height/2+25)
            click(width/2+167,height/2+119)
            eventually(lambda:environment_config()["seed"]!=before["seed"])
            changed=app("list")["environments"][0]
            assert changed["pendingRestart"] and "observed" not in changed["network"]
            user.PostMessageW(wintypes.HWND(handles[0]),0x10,0,0)
            assert window.wait(timeout=15)==0
            assert js("document.title")=="BrowserLite"
            return {"withMonitor":samples,"withoutMonitor":memory("MCP + page")}
        finally:
            if window.poll() is None:
                for child in psutil.Process(window.pid).children(recursive=True):
                    child.terminate()
                window.terminate()
    check("GUI regenerates seed and closes independently from MCP",gui)

    def failed_lookup():
        app("task_stop")
        app("record_stop")
        web("close")
        previous=Fixture.do_GET
        def invalid(handler):
            if handler.path=="/exit-test":
                handler.send_error(503)
                return
            previous(handler)
        Fixture.do_GET=invalid
        try:
            web("open",url=base+"/page")
            report=app("network_test")["network"]
            assert "失败" in report["status"] and "ip" not in report,report
            assert js("document.title")=="BrowserLite"
        finally:
            Fixture.do_GET=previous
            web("close")
        return report


    def forms():
        web("wait_for_selector",selector="#dynamic")
        web("fill",selector="#dynamic",text="你好 BrowserLite")
        assert js("document.querySelector('#dynamic').value")=="你好 BrowserLite"
        assert "你好 BrowserLite" in str(web("element",action="value",selector="#dynamic"))
        assert "你好 BrowserLite" in str(web("get_value",selector="#dynamic"))
        step=[x for x in app("log") if x["tool"]=="agent_browser_fill"][-1]
        app("flow_save",steps=[step["seq"]],name="form")
        js("document.querySelector('#dynamic').value=''")
        app("replay",name="form")
        assert js("document.querySelector('#dynamic').value")=="你好 BrowserLite"
    check("dynamic input and named replay",forms)

    def drag():
        web("drag",source="#source",target="#drop")
        assert js("document.querySelector('#drop').textContent")=="dropped"
    check("drag and drop",drag)

    def dialog():
        js("setTimeout(()=>document.querySelector('#dialog').click(),100);true")
        time.sleep(.5)
        s=web("dialog_status")
        print("Dialog status",s)
        web("dialog_accept")
        assert js("document.title")=="accepted"
    check("dialog",dialog)
    if not tests[-1]["passed"]:
        web("close")
        web("open",url=base+"/page")

    def tabs():
        web("tab_new",url=base+"/second")
        assert len(str(web("tab_list")))>10
        assert app("network_test")["observed"]=={"language":"ja-JP","timezone":"Asia/Tokyo"}
        web("tab_close")
        assert js("location.pathname")=="/page"
    check("tabs",tabs)
    if not tests[-1]["passed"]:
        web("open",url=base+"/page")

    def passive_errors():
        # Exercise without Debugger.enable, a pause, or Runtime.evaluate throwing.
        js("""let script=document.createElement('script');script.src='/error.js';
        document.body.appendChild(script);
        setTimeout(()=>Promise.reject(new Error('fixture rejection')),10);true""")
        def recorded():
            result=app("timeline",config={"task":"browser","event":"BrowserLite.pageException"})
            by_kind={x["details"]["kind"]:x["details"] for x in result["entries"]}
            if not {"error","unhandledrejection"}<=by_kind.keys():
                return None
            assert "fixture exception" in by_kind["error"]["message"]
            assert "failFixture" in by_kind["error"]["stack"]
            assert by_kind["error"]["url"]==base+"/error.js"
            assert "fixture rejection" in by_kind["unhandledrejection"]["stack"]
            assert result["errors"]>=2
            return by_kind
        return eventually(recorded)
    check("passive script errors and promise rejections without debugger",passive_errors)

    def streams():
        debug("Runtime.enable")
        debug("Debugger.enable")
        debug("Log.enable")
        js("""let w=new WebSocket('ws://'+location.host+'/ws');
        w.onopen=()=>w.send('client');
        let es=new EventSource('/sse');es.onmessage=()=>es.close();
        let xhr=new XMLHttpRequest();xhr.open('GET','/xhr');xhr.send();
        true""")
        debug("Debugger.setPauseOnExceptions",state="uncaught")
        try:
            debug("BrowserLite.schedule",script="let external=document.createElement('script');external.src='/error.js';document.body.appendChild(external)")
            paused=(event("Debugger.paused")[-1])["details"]
            print("Exception pause",paused["reason"],str(paused.get("data"))[:320])
            assert paused["reason"]=="exception"
            assert "fixture exception" in paused["data"]["description"]
            assert paused["callFrames"][0]["functionName"]=="failFixture"
        finally:
            debug("Debugger.setPauseOnExceptions",state="none")
            debug("Debugger.resume")
        time.sleep(1)
        snapshot=app("events_export",config={"task":"browser"})
        observed=json.loads(Path(snapshot["file"]).read_text(encoding="utf8"))
        print("Observed events",sorted(set(x["event"] for x in observed)))
        for x in observed:
            if x["event"] in ("Network.webSocketFrameError","Network.loadingFailed","Runtime.exceptionThrown","Network.webSocketHandshakeResponseReceived"):
                print(x["event"],str(x["details"])[:480])
        for method,content in [("Network.webSocketFrameSent","client"),("Network.webSocketFrameReceived","hello"),("Network.eventSourceMessageReceived","green")]:
            print("Checking",method)
            assert content in str(event(method)),method
        assert any(x["event"]=="Debugger.paused" and x["details"]==paused for x in observed)
        errors=[x for x in observed if x["event"]=="Runtime.exceptionThrown"]
        print("Native Runtime.exceptionThrown notifications",len(errors))
        assert any(x["event"]=="BrowserLite.pageException" and "failFixture" in x["details"]["stack"] for x in observed)
        assert app("timeline",config={"regex":"/xhr$","method":"GET","status":200})["entries"]
        debug("Debugger.disable")
        out=app("events_export",config={"task":"browser"})
        assert json.loads(Path(out["file"]).read_text(encoding="utf8"))
        return out
    check("XHR, WS, SSE, exception, task export",streams)

    def inspect_dom():
        debug("DOM.enable")
        debug("CSS.enable")
        root=debug("DOM.getDocument")["root"]["nodeId"]
        node=debug("DOM.querySelector",nodeId=root,selector="#dynamic")["nodeId"]
        debug("DOM.setAttributeValue",nodeId=node,name="style",value="color:rgb(11, 22, 33)")
        styles=debug("CSS.getComputedStyleForNode",nodeId=node)["computedStyle"]
        assert any(s["name"]=="color" and s["value"]=="rgb(11, 22, 33)" for s in styles)
        assert "dynamic" in debug("DOM.getOuterHTML",nodeId=node)["outerHTML"]
        target=exe.parent/"page.png"
        web("screenshot",path=str(target))
        assert target.read_bytes()[:4]==bytes([137,80,78,71])
        observed=debug("BrowserLite.fingerprint")["result"]["value"]
        assert observed["cores"] and observed["canvas"].startswith("data:image/")
        return {k:observed.get(k) for k in ("platform","cores","viewport","timezone","gpu")}
    check("DOM, CSS, screenshot and observed fingerprint",inspect_dom)

    def diagnostics():
        debug("Performance.enable")
        assert debug("Performance.getMetrics")["metrics"]
        debug("Profiler.enable")
        debug("Profiler.startPreciseCoverage",callCount=True,detailed=True)
        js("runProbe()")
        assert debug("Profiler.takePreciseCoverage")["result"]
        debug("Profiler.stopPreciseCoverage")
        debug("Profiler.disable")
        target=exe.parent/"run.json"
        web("trace_start")
        js("document.title")
        web("trace_stop",path=str(target))
        assert target.stat().st_size>0
        snap=debug("HeapProfiler.takeHeapSnapshot")
        with open(snap["path"],encoding="utf8") as f:
            assert "snapshot" in json.load(f)
    check("performance, coverage, trace, heap snapshot",diagnostics)

    def breakpoint():
        debug("Debugger.enable")
        try:
            bp=debug("Debugger.setBreakpointByUrl",url=base+"/page",lineNumber=9)
            assert bp["locations"],bp
            debug("BrowserLite.schedule",script="runProbe()")
            paused=eventually(lambda:next((x for x in reversed(event("Debugger.paused")) if bp["breakpointId"] in x["details"].get("hitBreakpoints",[])),None))
            source=debug("Debugger.getScriptSource",scriptId=paused["details"]["callFrames"][0]["location"]["scriptId"])
            assert "runProbe" in source["scriptSource"]
            debug("Debugger.removeBreakpoint",breakpointId=bp["breakpointId"])
            debug("Debugger.resume")
            assert js("window.probe")==18
        finally:
            debug("Debugger.disable")
    check("breakpoint, source and resume",breakpoint)

    def storage():
        js("localStorage.setItem('fixture','yes');document.cookie='fixture=yes';true")
        cookies=debug("Network.getCookies",urls=[base+"/page"])["cookies"]
        assert any(c["name"]=="fixture" and c["value"]=="yes" for c in cookies)
        assert debug("Storage.getUsageAndQuota",origin=base)["quota"]>0
        debug("Storage.clearDataForOrigin",origin=base,storageTypes="local_storage,cookies")
        eventually(lambda:js("!localStorage.getItem('fixture') && !document.cookie.includes('fixture=')"))
        previous=js("[innerWidth,innerHeight]")
        for name,args in [
            ("agent_browser_navigation",{}),
            ("agent_browser_checkbox",dict(action="toggle",selector="body")),
            ("agent_browser_state_list",{}),
            ("agent_browser_get_cdp_url",{}),
            ("agent_browser_open",dict(restore="shared")),
            ("agent_browser_batch",dict(commands=[["state","list"]])),
            ("agent_browser_batch",dict(commands=[["get","cdp-url"]])),
            ("agent_browser_plugin_list",{}),
            ("agent_browser_skills_list",{}),
            ("agent_browser_batch",dict(commands=[["plugins","list"]])),
            ("agent_browser_batch",dict(commands=[["stream","status"]])),
            ("agent_browser_set_viewport",dict(width=720,height=480)),
            ("agent_browser_batch",dict(commands=[["set","viewport","720","480"]])),
            ("browserlite_debug",dict(method="Emulation.setDeviceMetricsOverride",
                                      params=dict(width=720,height=480,deviceScaleFactor=1,mobile=False))),
        ]:
            assert rpc("tools/call",dict(name=name,arguments=args)).get("isError"),name
        assert js("[innerWidth,innerHeight]")==previous
    check("cookie attributes, storage cleanup and environment-managed viewport",storage)

    def isolation():
        js("localStorage.setItem('test','A');document.cookie='abc=A';true")
        copy=app("copy")["id"]
        try:
            web("open",url=base+"/page",session=str(copy))
        except RuntimeError:
            pass
        else:
            raise AssertionError("concurrency quota not enforced")
        web("close")
        web("open",url=base+"/page",session=str(copy))
        value=tool("browserlite_debug",session=str(copy),method="Runtime.evaluate",params={"expression":"localStorage.getItem('test')||document.cookie||'empty'"})
        assert value["result"]["value"]=="empty"
        web("close",session=str(copy))
        web("open",url=base+"/page")
        assert js("localStorage.getItem('test')")=="A"
        app("delete",id=copy)
    check("concurrency, cookies, storage persistence",isolation)
    app("task_stop")
    app("record_stop")
    web("close")

    def boundaries():
        def rejected(action, **kwargs):
            try:
                app(action,**kwargs)
            except RuntimeError:
                return
            raise AssertionError(action+" crossed environment boundaries")
        rejected("settings",config={"maxSessions":2})
        a=app("create",config={"name":"A","mode":"random"})["id"]
        b=app("copy",id=a,config={"name":"B"})["id"]
        assert environment_config(a)["seed"]!=environment_config(b)["seed"]
        assert app("network_test",id=b)["network"] is None
        endpoint={a:"/tiny-text",b:"/tiny-binary"}
        bodies={}
        for i in (a,b,a,b):
            session=str(i)
            def evaluate(expression):
                result=tool("browserlite_debug",session=session,method="Runtime.evaluate",
                            params={"expression":expression,"returnByValue":True,"awaitPromise":True})
                assert "exceptionDetails" not in result,result
                return result["result"]["value"]
            first=i not in bodies
            if first:
                app("task_start",id=i,name=session)
                app("record_start",id=i)
            web("open",session=session,url=base+"/page")
            try:
                state=evaluate("Promise.all([localStorage.marker||null,document.cookie,caches.keys()])")
                assert state==([None,"",[]] if first else [session,"marker="+session,[session]]),state
                if first:
                    evaluate(f"localStorage.marker='{i}';document.cookie='marker={i};Max-Age=3600';caches.open('{i}').then(()=>true)")
                    evaluate("fetch('%s').then(r=>r.arrayBuffer()).then(b=>b.byteLength)"%endpoint[i])
                    bodies[i]=eventually(lambda:next((x["seq"] for x in app("bodies",id=i,url=endpoint[i])["entries"] if x["kind"]=="response" and x["complete"]),None))
                    eventually(lambda:app("timeline",id=i,config={"task":session,"event":"Network.requestWillBeSent"})["entries"])
            finally:
                web("close",session=session)
                if first:
                    app("task_stop",id=i)
                    app("record_stop",id=i)
        for i,j in ((a,b),(b,a)):
            assert not app("timeline",id=i,config={"task":str(j)})["entries"]
            assert not app("bodies",id=i,url=endpoint[j])["entries"]
            for action in ("body","body_export"):
                rejected(action,id=i,seq=bodies[j])
            logs=app("log",id=i)
            assert all(entry["id"]==i for entry in logs)
            seq=next(x["seq"] for x in logs if x["tool"]=="agent_browser_open")
            app("flow_save",id=i,name=str(i),steps=[seq])
            rejected("flow_save",id=j,name=str(i),steps=[seq])
            rejected("replay",id=j,steps=[seq])
            assert not any(f["name"]==str(i) for f in app("flows",id=j))
        for i in (a,b):
            app("delete",id=i)
    check("A/B/A/B persistent cookies, storage, caches, tasks, bodies, logs and replay",boundaries)

    def idle():
        app("settings",config={"idleMs":2000})
        try:
            app("task_start",name="hold")
            web("open",url=base+"/page")
            time.sleep(3)
            assert app("list")["environments"][0]["owner"]==proc.pid
            app("task_stop")
            eventually(lambda:not app("list")["environments"][0]["owner"],15)
            eventually(lambda:not [p for p in tracked() if p.pid!=proc.pid],15)
        finally:
            app("task_stop")
            app("settings",config={"idleMs":300000})
            if app("list")["environments"][0]["owner"]:
                web("close")
    check("active task blocks idle shutdown until released",idle)
    check("failed lookup drops previous region and still allows browsing",failed_lookup)

def tracked():
    result=[]
    for p in psutil.process_iter(["exe"]):
        path=p.info["exe"]
        if path and Path(path).is_relative_to(exe.parent):
            result.append(p)
    return result


def transfer():
    app("record_start")
    web("open",url=base+"/page")
    def fast():
        for endpoint,expected in (("/tiny-text","BrowserLite 快速响应".encode()),("/tiny-binary",bytes(range(256)))):
            assert js("fetch('%s').then(r=>r.arrayBuffer()).then(b=>b.byteLength)"%endpoint)==len(expected)
            def result():
                return next((x for x in app("bodies",url=endpoint)["entries"] if x["kind"]=="response" and x["error"]!="capture pending or interrupted"),None)
            item=eventually(result)
            assert item["complete"] and item["bytes"]==len(expected),item
            assert item["sha256"]==hashlib.sha256(expected).hexdigest()
            assert base64.b64decode(app("body",seq=item["seq"])["base64"])==expected
    check("immediate UTF-8 and binary responses",fast)
    def interrupted():
        js("fetch('/broken').then(r=>r.arrayBuffer()).catch(()=>{});true")
        def result():
            return next((x for x in app("bodies",url="/broken")["entries"] if x["error"] and x["error"]!="capture pending or interrupted"),None)
        item=eventually(result)
        assert not item["complete"] and 0<item["bytes"]<MiB,item
        return item
    check("interrupted transport retains partial file",interrupted)
    for size in ([8,300] if os.getenv("LARGE")=="true" else [8]):
        source=exe.parent/("transfer.txt" if size==8 else "transfer.bin")
        h=hashlib.sha256()
        with source.open("wb") as f:
            for _ in range(size*16):
                b=block(size)
                f.write(b)
                h.update(b)
        def verify(endpoint,kind):
            def find():
                r=app("bodies",url=endpoint)
                return next((x for x in reversed(r["entries"]) if x["kind"]==kind and (x["complete"] or x["error"]!="capture pending or interrupted")),None)
            item=eventually(find,40)
            assert item["complete"] and item["bytes"]==size*MiB and item["sha256"]==h.hexdigest(),item
            digest=hashlib.sha256()
            offset=0
            while offset is not None:
                part=app("body",seq=item["seq"],offset=offset,limit=MiB)
                digest.update(base64.b64decode(part["base64"],validate=True))
                offset=part["next"]
            assert digest.hexdigest()==h.hexdigest()
            export=app("body_export",seq=item["seq"])
            with open(export["path"],"rb") as f:
                assert hashlib.file_digest(f,"sha256").hexdigest()==h.hexdigest()
            if size==300:
                assert app("bodies")["warning"]
            return item
        def download():
            endpoint="/body/"+str(size)
            script="""window.finished=0;fetch('%s').then(async r=>{
            const reader=r.body.getReader();let n=0;
            for(;;){const x=await reader.read();if(x.done)break;n+=x.value.byteLength}
            window.finished=n});true""" % endpoint
            js(script)
            peak=0
            deadline=time.monotonic()+100
            while not js("window.finished"):
                peak=max(peak,sum(p.memory_info().rss for p in tracked() if p.is_running()))
                if time.monotonic()>deadline:
                    raise TimeoutError("download stalled")
                time.sleep(.3)
            return {"peakMiB":peak/MiB,"body":verify(endpoint,"response")}
        check(f"chunked download {size} MiB",download)
        def upload():
            endpoint="/upload/"+str(size)
            web("upload",selector="#file",files=[str(source)])
            js("""window.posted=false;fetch('%s',{method:'POST',body:document.querySelector('#file').files[0]}).then(()=>window.posted=true);true"""%endpoint)
            eventually(lambda: js("window.posted"),90)
            assert upload_hash[size]==h.hexdigest()
            return verify(endpoint,"request")
        check(f"upload {size} MiB",upload)
    app("record_stop")
    web("close")


def initialize():
    rpc("initialize",dict(protocolVersion="2025-06-18",capabilities={},clientInfo={"name":"acceptance","version":"1"}))


def recovery():
    global proc
    app("record_start")
    original=app("list")["environments"][0]
    web("open",url=base+"/page")
    js("localStorage.setItem('beforeCrash','saved');fetch('/crash').then(r=>r.arrayBuffer());true")
    pending=eventually(lambda:app("bodies",url="/crash")["entries"])[0]
    seq=pending["seq"]
    def written():
        data=app("body",seq=seq,limit=1)
        return data["bytes"]==4*len(sample) and not data["complete"]
    eventually(written)
    # Terminate only this test job while its response is still in flight.
    win32job.TerminateJobObject(job,17)
    proc.wait(timeout=15)
    release_response.set()
    eventually(lambda:not tracked(),15)
    proc=subprocess.Popen([exe,"--mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8")
    initialize()
    current=app("list")["environments"][0]
    assert not current["owner"] and original["id"]==current["id"] and original["config"]==current["config"]
    recovered=app("bodies",url="/crash")["entries"][0]
    assert recovered["seq"]==seq and recovered["bytes"]==len(sample)*4,recovered
    assert not recovered["complete"] and "interrupted" in recovered["error"],recovered
    data=app("body",seq=seq,limit=MiB)
    assert base64.b64decode(data["base64"],validate=True)==sample*4
    web("open",url=base+"/page")
    assert js("document.title")=="BrowserLite"
    app("record_stop")
    # Kill only the client on a second launch. Its daemon must reap the browser.
    proc.kill()
    proc.wait(timeout=10)
    eventually(lambda:not tracked(),20)
    proc=subprocess.Popen([exe,"--mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8")
    initialize()
    assert not app("list")["environments"][0]["owner"]
    return recovered


def interoperability():
    from haralyzer import HarParser
    original=environment_config()
    web("open",url="about:blank")
    try:
        assert any(original["kernel"] in Path(p.exe()).parts for p in tracked())
        size=960 if original.get("width")!=960 else 1024
        app("edit",config={"width":size,"height":640})
        assert next(e for e in app("list")["environments"] if e["default"])["pendingRestart"]
        app("restart",url="about:blank")
        assert not next(e for e in app("list")["environments"] if e["default"])["pendingRestart"]
        assert any(original["kernel"] in Path(p.exe()).parts for p in tracked())
        target=exe.parent/"verification.har"
        web("network_har_start")
        url=base+"/page?check=123"
        web("open",url=url)
        assert js("document.title")=="BrowserLite"
        web("network_har_stop",path=str(target))
        parsed=HarParser(json.loads(target.read_text(encoding="utf8")))
        entry=next(x for x in parsed.har_data["entries"] if x["request"]["url"]==url)
        assert entry["request"]["method"]=="GET" and entry["response"]["status"]==200
        assert {"name":"check","value":"123"} in entry["request"]["queryString"]
        assert any(h["name"].lower()=="content-type" and "text/html" in h["value"] for h in entry["response"]["headers"])
    finally:
        web("close")
        app("edit",config={k:original.get(k) for k in ("width","height")})
    return {"har":parsed.har_data["version"],"kernel":original["kernel"]}


def sustained():
    # Observe the real default timeout without sending new browser commands.
    assert app("list")["settings"]["idleMs"]==300000
    web("open",url=base+"/page")
    try:
        active=[]
        for i in range(60):
            web("open",url=base+"/page?iteration="+str(i))
            assert js("document.title")=="BrowserLite"
            active.append(sum(p.memory_info().rss for p in tracked() if p.is_running())/MiB)
            time.sleep(1)
        start=time.monotonic()
        group=tracked()
        for p in group:
            p.cpu_percent()
        idle=[]
        while time.monotonic()-start<340:
            time.sleep(5)
            live=[p for p in group if p.is_running()]
            if not any(p.pid!=proc.pid for p in live):
                break
            try:
                idle.append({"rssMiB":sum(p.memory_info().rss for p in live)/MiB,
                             "cpu":sum(p.cpu_percent() for p in live)})
            except psutil.NoSuchProcess:
                continue
        elapsed=time.monotonic()-start
        assert 290<=elapsed<340,elapsed
        assert not app("list")["environments"][0]["owner"]
        assert not [p for p in tracked() if p.pid!=proc.pid]
        return {"activeMiB":active,"idle":idle,"releasedAfter":elapsed}
    finally:
        if app("list")["environments"][0]["owner"]:
            web("close")


def cycle():
    start=time.monotonic()
    app("record_start")
    web("open",url=base+"/page")
    latency=time.monotonic()-start
    group=tracked()
    for p in group:
        p.cpu_percent()
    time.sleep(.5)
    cpu=sum(p.cpu_percent() for p in group if p.is_running())
    working=sum(p.memory_info().peak_wset for p in group if p.is_running())
    app("record_stop")
    web("close")
    eventually(lambda:len([p for p in tracked() if p.pid!=proc.pid])==0,15)
    assert not any(e["owner"] for e in app("list")["environments"])
    disk=sum(p.stat().st_size for p in (exe.parent/"data").rglob("*") if p.is_file())
    peak=win32job.QueryInformationJobObject(job,win32job.JobObjectExtendedLimitInformation)["PeakJobMemoryUsed"]
    return {"jobPeakMiB":peak/MiB,"startupSeconds":latency,"sumPeakWorkingSetMiB":working/MiB,"cpu":cpu,"diskBytes":disk}


with http.server.ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
    threading.Thread(target=server.serve_forever,daemon=True).start()
    base=f"http://127.0.0.1:{server.server_port}"
    os.environ["BROWSERLITE_TEST_PORT"]=str(server.server_port)
    # Only Windows components are visible via PATH to the app and its children.
    win=Path(os.environ["SystemRoot"])
    os.environ["PATH"]=os.pathsep.join(str(x) for x in (win/"System32",win,win/"System32/WindowsPowerShell/v1.0"))
    proc=subprocess.Popen([exe,"--mcp"],stdin=subprocess.PIPE,stdout=subprocess.PIPE,encoding="utf8")
    if suite in ("cycles","recovery","sustained"):
        import win32api
        import win32con
        import win32job
        job=win32job.CreateJobObject(None,"BrowserLiteTest"+str(os.getpid()))
        limits=win32job.QueryInformationJobObject(job,win32job.JobObjectExtendedLimitInformation)
        limits["BasicLimitInformation"]["LimitFlags"] |= (win32job.JOB_OBJECT_LIMIT_JOB_MEMORY |
            win32job.JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | win32job.JOB_OBJECT_LIMIT_AFFINITY)
        limits["BasicLimitInformation"]["Affinity"]=3
        limits["JobMemoryLimit"]=4096*MiB
        win32job.SetInformationJobObject(job,win32job.JobObjectExtendedLimitInformation,limits)
        handle=win32api.OpenProcess(win32con.PROCESS_SET_QUOTA | win32con.PROCESS_TERMINATE,False,proc.pid)
        win32job.AssignProcessToJobObject(job,handle)
        print("Job CPU",psutil.Process(proc.pid).cpu_affinity(),"Memory limit",limits["JobMemoryLimit"])
    try:
        initialize()
        if not app("list")["environments"]:
            app("create",config={"mode":"random","name":"环境 01"})
        if suite=="browser":
            browser()
        elif suite=="region":
            def region():
                web("open",url=base+"/page")
                try:
                    result=app("network_test")
                    print("Fixture check",result)
                    assert result["network"]["observed"]["cores"]>0
                    assert result["observed"]=={"language":"ja-JP","timezone":"Asia/Tokyo"}
                    return result
                finally:
                    web("close")
            check("automatic region",region)
        elif suite=="transfer":
            transfer()
        elif suite=="recovery":
            check("forced termination, partial data and environment recovery",recovery)
        elif suite=="interop":
            check("bundled kernel, viewport restart and external HAR parsing",interoperability)
        elif suite=="sustained":
            check("60 navigations and default five-minute idle release",sustained)
        elif suite=="cycles":
            print("Hosted CPU count",os.cpu_count(),"RAM MiB",psutil.virtual_memory().total/MiB)
            for iteration in range(int(os.getenv("ROUNDS","20"))):
                check(f"cycle {iteration+1}",cycle)
    finally:
        proc.stdin.close()
        proc.wait(timeout=30)
        server.shutdown()
if not tests or not all(t["passed"] for t in tests):
    sys.exit(1)
