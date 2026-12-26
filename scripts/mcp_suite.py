"""Optional full MCP inventory checks on the hosted disposable fixture."""
import time
import traceback
from pathlib import Path

TEST_PASSWORD = "fixture-pass-794"


def catalog(rpc):
    result, params = {}, {}
    while True:
        page = rpc("tools/list", **params)
        for tool in page["tools"]:
            assert tool["name"] not in result
            result[tool["name"]] = tool["inputSchema"]["properties"]
        if not page.get("nextCursor"):
            return result
        params = {"cursor": page["nextCursor"]}


def coverage(tools, passed, actions, check):
    for label, expected, actual in [
        ("tools", set(tools), passed),
        ("actions", set(tools["browserlite"]["action"]["enum"]), actions),
    ]:
        print(label, len(actual), "/", len(expected), "missing", sorted(expected - actual))
        check(label, expected == actual)


def setup(call, ident):
    global app, body_id
    body_id = None

    def app(action, **args):
        args.setdefault("id", ident)
        return call("browserlite", action=action, **args)

    other = app("copy")["id"]
    assert other != ident
    app("default")
    app("settings", config={"maxSessions": 1})
    app("edit", id=other, config={"name": "secondary"})
    app("regenerate", id=other)
    assert app("proxy_parse", config={"proxy": "http://127.0.0.1:8080"})["port"] == "8080"
    app("proxy_test", config={"proxy": None})
    app("task_start", name="suite")
    return other


def requests(query, rows, base):
    global body_id
    body_id = next(v["seq"] for v in rows if v["url"] == base + "/binary")
    assert query("timeline", config={"task": "suite", "event": "Network.requestWillBeSent"})["entries"]


def exercise(web, js, call, check, ident, other, base, root, server):
    original = web

    def web(tool_name, **args):
        value = original(tool_name, **args)
        if isinstance(value, dict) and isinstance(value.get("data"), dict) and value["data"].get("confirmation_required"):
            return original("confirm", id=value["data"]["confirmation_id"])
        return value

    def run(label, fn):
        try:
            fn()
            check(label, True)
        except Exception as exc:
            print(label, traceback.extract_tb(exc.__traceback__)[-1].lineno, type(exc).__name__, str(exc)[:180])
            check(label, False)

    def data(name, **kw):
        v = web(name, **kw)
        return v.get("data", v) if isinstance(v, dict) else v

    def details():
        web("network_requests", clear=True)
        assert js("fetch('/xhr').then(r=>r.text())") == "xhr"
        time.sleep(.3)
        result = data("network_requests", filter="/xhr")
        assert isinstance(result, dict) and "requests" in result, str(result)[:140]
        row = result["requests"][-1]
        info = data("network_request", requestId=row["requestId"])
        assert "/xhr" in str(info) and "200" in str(info), str(info)[:100]

    def routing():
        web("network_route", url=base+"/route", body="simulated")
        try:
            assert js("fetch('/route').then(r=>r.text())") == "simulated"
        finally:
            web("network_unroute", url=base+"/route")
        assert js("fetch('/route').then(r=>r.text())") == "route"
        web("set_headers", headers={"X-Probe": "verified"})
        js("fetch('/headers').then(r=>r.text())")
        assert server.observed["header_ok"]
        web("set_headers", headers={})
        web("set_offline", enabled=True)
        try:
            assert js("fetch('/off').then(()=>false,()=>true)")
        finally:
            web("set_offline", enabled=False)
        assert js("fetch('/off').then(r=>r.text())") == "off"
        assert not app("bodies", url="/off")["entries"]

    def forms():
        web("fill", selector="#name", text="hello")
        after = 0
        seq = None
        while page := app("log", after=after):
            for row in page:
                if row["tool"] == "agent_browser_set_credentials":
                    print("Synthetic credential in local log:", TEST_PASSWORD in str(row))
                if row["tool"] == "agent_browser_fill" and row["args"].get("text") == "hello":
                    seq = row["seq"]
            assert page[-1]["seq"] > after
            after = page[-1]["seq"]
            if seq is not None:
                break
        assert seq is not None
        app("flow_save", steps=[seq], name="form")
        assert "form" in str(app("flows"))
        js("document.querySelector('#name').value=''")
        app("replay", name="form")
        field = web("element", action="value", selector="#name")
        assert "hello" in str(field), str(field)[:100]
        web("focus", selector="#name")
        assert js("document.activeElement.id") == "name"
        web("press", key="End")
        web("type", selector="#name", text="123")
        web("key_event", action="down", key="Shift")
        web("key_event", action="up", key="Shift")
        web("keyboard_input", action="insert", text="XYZ")
        assert "123XYZ" in js("document.querySelector('#name').value")
        web("checkbox", action="check", selector="#flag")
        web("select", selector="#pick", values=["B"])
        assert js("document.querySelector('#flag').checked && document.querySelector('#pick').value==='B'")
        f = root/"sample.txt"
        f.write_bytes(b"upload")
        web("upload", selector="#file", files=[str(f)])
        assert js("document.querySelector('#file').files[0].text()") == "upload"

    def pointer():
        web("hover", selector="#go")
        check("button hovered",js("document.querySelector('#go').matches(':hover')"))
        result = web("dblclick", selector="#go")
        assert js("document.querySelector('#go').textContent") == "Twice", str(result)[:120]
        web("drag", source="#src", target="#dst")
        assert js("document.querySelector('#dst').textContent") == "Dropped"
        web("mouse_move", x=20, y=20)
        for button in ("down", "up"):
            web("mouse_button", action=button, button="left")
        web("mouse_wheel", dy=80)
        web("scroll_into_view", selector="#end")
        web("wait_for_function",expression="scrollY>0",waitTimeoutMs=3000)
        web("scroll", direction="up", amount=2000)
        web("tap", selector="#go")
        web("swipe", direction="down", amount=50)
        js("window.scrollTo(0,0)")

    def dialogs():
        for name, expected in [("accept", True), ("dismiss", False)]:
            js("setTimeout(()=>window.choice=confirm('lab'),150);true")
            time.sleep(.5)
            web("dialog_status")
            web("dialog_"+name)
            assert js("window.choice") is expected

    def storage():
        web("storage_set", storageType="local", key="marker", value="first")
        assert "first" in str(web("storage_get", storageType="local", key="marker"))
        web("storage_clear", storageType="local")
        assert js("localStorage.getItem('marker')") is None
        web("cookies_set", name="marker", value="first", url=base+"/")
        assert "first" in str(web("cookies_get"))
        f = root/"cookies.txt"
        f.write_text(f"curl '{base}/' -H 'Cookie: probe=second'")
        web("cookies_set_curl", file=str(f), url=base+"/")
        assert "probe=second" in js("document.cookie")
        web("cookies_clear")
        assert not js("document.cookie")

    def webmcp():
        assert "echo" in str(web("webmcp_list"))
        for tool in ("echo", "slow"):
            v = data("webmcp_invoke", tool=tool, params={}, detach=True)
            value = data("webmcp_result" if tool=="echo" else "webmcp_cancel", invocationId=v["invocationId"])
            assert ("completed" if tool=="echo" else "canceled") in str(value), str(value)[:100]
            if tool == "echo":
                check("WebMCP return value", "ok" in str(value))

    def frames():
        web("frame_switch", frame="#frame")
        try:
            assert "Inside" in str(web("element", selector="h2", action="text"))
        finally:
            web("frame_main")
        assert "BrowserLite Lab" in str(web("element", selector="h1", action="text"))

    def tabs():
        web("tab_new", label="labtab", url=base+"/frame")
        listing = web("tab_list")
        check("new tab listed", "/frame" in str(listing))
        web("tab_keep", keep="live", tab="labtab")
        web("tab_switch", tab="labtab")
        check("tab target", js("location.pathname")=="/frame")
        web("tab_close")
        check("closed tab removed", "labtab" not in str(web("tab_list")))
        web("window_new")
        web("tab_close")

    def files():
        png, pdf = root/"lab.png", root/"lab.pdf"
        web("screenshot", path=str(png))
        raw = png.read_bytes()
        assert raw.startswith(b"\x89PNG") and b"IEND" in raw[-16:]
        web("diff_screenshot", baseline=str(png))
        web("pdf", path=str(pdf))
        raw = pdf.read_bytes()
        assert raw.startswith(b"%PDF") and b"%%EOF" in raw[-64:]

    def recording(name, ext):
        path = root/(name+ext)
        web(name+"_start")
        js("document.title='BrowserLite Lab'")
        web(name+"_stop", path=str(path))
        assert path.stat().st_size > 0

    def media():
        web("set_media", colorScheme="dark")
        assert js("matchMedia('(prefers-color-scheme: dark)').matches")

    def views():
        web("pushstate", url=base+"/#lab")
        check("pushstate location",js("location.hash")=="#lab")
        web("navigation", action="back")
        web("wait_for_function",expression="location.hash===''",waitTimeoutMs=3000)
        web("diff_url", url1=base+"/", url2=base+"/frame")

    def verify_result(name, args):
        result = web(name, **args)
        expected = {"page_info":"BrowserLite Lab", "snapshot":"Run", "get_attr":"Name",
                    "eval":"BrowserLite Lab", "batch":"BrowserLite Lab", "find":"Run"}
        if name in expected:
            assert expected[name] in str(result), str(result)[:100]

    for name, args in [
        ("wait_ms", dict(ms=50)), ("wait_for_selector", dict(selector="#go")),
        ("wait_for_url", dict(url=base+"/")), ("wait_for_load", dict(state="load")),
        ("wait_for_function", dict(expression="document.title.includes('Lab')")),
        ("page_info", dict(action="title")), ("snapshot", {}), ("diff_snapshot", {}),
        ("eval", dict(script="document.title")), ("get_attr", dict(selector="#name", name="placeholder")),
        ("find", dict(locator="text", value="Run", action="text")),
        ("batch", dict(commands=[["get","title"],["get","url"]])),
        ("session_info", {}), ("page_logs", dict(action="console")), ("vitals", {}),
        ("read", {}), ("a11y", {}), ("highlight", dict(selector="#go")),
        ("set_credentials", dict(username="fixture", password=TEST_PASSWORD)),
    ]:
        run(name, lambda: verify_result(name,args))
    exported = Path(app("events_export")["file"]).read_text(encoding="utf8")
    # Plaintext retention is explicitly configured by the project. Report
    # it separately and never send any real credentials to this fixture.
    print("Synthetic credential in local event export:", TEST_PASSWORD in exported)
    for fn in [details, routing, forms, pointer, dialogs, storage, webmcp, frames, files, media]:
        run(fn.__name__, fn)
    run("trace", lambda: recording("trace", ".zip"))
    run("profiler", lambda: recording("profiler", ".json"))
    run("views", views)
    run("tabs", tabs)
    web("open", url=base+"/")
    for action in ("network_test", "network_refresh", "fingerprint_refresh", "status"):
        run(action, lambda: app(action))
    app("task_stop")
    js("localStorage.marker='first';document.cookie='marker=first; Max-Age=3600';true")
    for name, args in [
        ("single active", dict(name="agent_browser_open", session=str(other), url=base+"/")),
        ("body isolation", dict(name="browserlite", action="body", id=other, seq=body_id)),
        ("export isolation", dict(name="browserlite", action="body_export", id=other, seq=body_id)),
    ]:
        try:
            call(args.pop("name"), **args)
        except RuntimeError as exc:
            print(name, str(exc)[:100])
            check(name, True)
        else:
            check(name, False)


def isolation(web, js, call, check, ident, other, base):
    call("agent_browser_open", session=str(other), url=base+"/")
    v = call("browserlite_debug", session=str(other), method="Runtime.evaluate",
             params={"expression":"[localStorage.marker||null,document.cookie]", "returnByValue":True})
    check("B storage", v["result"]["value"] == [None, ""])
    call("agent_browser_close", session=str(other))
    app("clear_records", id=other)
    app("delete", id=other)
    web("open", url=base+"/")
    app("restart", url=base+"/")
    check("A persistence", js("[localStorage.marker,document.cookie]") == ["first","marker=first"])
    web("close")
    check("list before cleanup", len(app("list")["environments"]) == 1)
