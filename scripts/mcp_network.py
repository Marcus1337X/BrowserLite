"""Network correctness checks against a loopback origin on the disposable runner."""
import base64
import gzip
import hashlib
import json
import os
import time
from collections import Counter
from pathlib import Path
from mcp_fixture import Fixture


TEXT = "BrowserLite 中文".encode() * 1024
COMPRESSED = gzip.compress(TEXT, mtime=0)
BINARY = bytes(range(256)) * 32768


class NetworkFixture(Fixture):
    def do_HEAD(self):
        self.send(b"", Content_Length="123")

    def do_GET(self):
        if self.path.startswith("/empty/"):
            self.send(b"", status=int(self.path.split("/")[-1]))
        elif self.path in ("/compressed","/zip-utf8"):
            mime = "text/plain" if self.path == "/compressed" else "text/plain; charset=utf-8"
            self.send(COMPRESSED, mime, Content_Encoding="gzip")
        elif self.path == "/large" or self.path.startswith("/repeat/"):
            self.send(BINARY, "application/octet-stream")
        elif self.path.startswith(("/paused/", "/resumed/")):
            self.send(self.path.encode())
        elif self.path == "/paced":
            self.send_response(200)
            self.send_header("Content-Type","application/octet-stream")
            self.send_header("Content-Length",str(len(BINARY)))
            self.end_headers()
            for start in range(0,len(BINARY),65536):
                self.wfile.write(BINARY[start:start+65536])
                time.sleep(.01)
        elif self.path == "/hop1":
            self.send(b"", status=302, Location="/hop2")
        elif self.path == "/hop2":
            self.send(b"", status=307, Location="/landed")
        elif self.path == "/landed":
            self.send(b"arrived")
        else:
            super().do_GET()

    def do_POST(self):
        if not self.path.startswith(("/batch/", "/utf8/")):
            return super().do_POST()
        size = int(self.headers.get("Content-Length", 0))
        if not 0 < size < 4096:
            return self.send_error(400)
        data = self.rfile.read(size)
        n = int(self.path.split("/")[-1])
        time.sleep((5 - n % 6) * .012)
        mime = "text/plain" if self.path.startswith("/batch/") else "text/plain; charset=utf-8"
        self.send(b"reply:" + data, mime, status=201)


def run(web, js, call, check, ident, base, root):
    def app(action, **args):
        args.setdefault("id", ident)
        return call("browserlite", action=action, **args)

    def pages(action, **args):
        items = []
        after = 0
        for _ in range(40):
            page = app(action, after=after, **args)["entries"]
            if not page:
                return items
            assert all(row["seq"] > after for row in page)
            after = page[-1]["seq"]
            items.extend(page)
        raise AssertionError("pagination did not terminate")

    def matches(row, data):
        return (row.get("complete") and not row["error"] and row["bytes"] == len(data)
                and row["sha256"] == hashlib.sha256(data).hexdigest())

    def fetch(path):
        return js("fetch('/" + path + "').then(r=>r.text())")

    def denied(action, **args):
        try:
            app(action, **args)
        except RuntimeError as err:
            print("Rejected", action, str(err)[:90])
            return True
        return False

    app("task_start", name="integrity")
    app("record_start")
    web("network_requests", clear=True)
    web("network_har_start", content="all")
    cases = ["empty/200", "empty/204", "empty/404", "empty/503", "head", "compressed", "hop1"]
    actual = js("""(async () => {
        let rows = [];
        for (const p of PATHS) {
            const r = await fetch('/'+p, {method:p==='head'?'HEAD':'GET'});
            rows.push([r.status,(await r.arrayBuffer()).byteLength]);
        }
        return rows
    })()""".replace("PATHS", json.dumps(cases)))
    check("page response sizes", actual == [[s, 0] for s in (200,204,404,503,200)] +
          [[200,len(TEXT)], [200,7]])
    time.sleep(.6)
    har = root/"integrity.har"
    web("network_har_stop", path=str(har))
    entries = json.loads(har.read_bytes())["log"]["entries"]
    responses = {x["request"]["url"][len(base)+1:]:x["response"] for x in entries}
    chain = ["hop1","hop2","landed"]
    check("HAR redirect chain", [responses.get(k,{}).get("status") for k in chain] == [302,307,200])
    check("HAR empty and HEAD", all(responses.get(k,{}).get("bodySize")==0 for k in cases[:5]))
    gz = responses.get("compressed", {})
    check("HAR gzip wire and decoded sizes", gz.get("bodySize")==len(COMPRESSED)
          and gz["content"]["size"]==len(TEXT))
    rows = {x["url"][len(base)+1:]:x for x in pages("bodies",url=base) if x["kind"]=="response"}
    for path in cases[:5]:
        row = rows.get(path,{})
        print("Empty",path,row.get("bytes"),row.get("error"))
        check(path, matches(row,b""))
    def describe(row):
        sample = app("body",seq=row["seq"],limit=32)
        print("Sample",row["url"][len(base):],row["bytes"],row["error"],base64.b64decode(sample["base64"]).hex())

    if "compressed" in rows:
        describe(rows["compressed"])
    check("gzip decoded body", matches(rows.get("compressed",{}),TEXT))
    reqs = web("network_requests")["data"]["requests"]
    hops = [x for x in reqs if x["url"] in [base+"/"+k for k in chain]]
    check("request list redirect statuses", [r["status"] for r in hops]==[302,307,200])
    print("Redirect rows and distinct IDs",len(hops),len({x["requestId"] for x in hops}))
    detail_matches = []
    for row in hops:
        detail = str(web("network_request",requestId=row["requestId"]))
        detail_matches.append(row["url"] in detail and str(row["status"]) in detail)
        scoped = pages("timeline",url=row["url"],config={"task":"integrity","status":row["status"],
                                                        "event":"Network.requestWillBeSent"})
        check("timeline "+row["url"].split("/")[-1],len(scoped)==1)
    print("Redirect details matching URL and status",detail_matches)
    check("individual redirect details",detail_matches==[True]*3)

    count = 120
    started = time.monotonic()
    valid = 0
    for start in range(0,count,6):
        valid += js("""Promise.all(Array.from({length:6},async(_,i)=>{
            const n=START+i,body="payload-"+n+"-中文";
            const r=await fetch('/batch/'+n,{method:'POST',body});
            return r.status===201 && await r.text()==='reply:'+body
        })).then(rows=>rows.filter(Boolean).length)""".replace("START",str(start)))
    print("Browser round trips",valid,count,"seconds",round(time.monotonic()-started,2))
    check("browser POST replies",valid==count)
    time.sleep(1)
    batch = pages("bodies",url="/batch/")
    expected = {}
    for n in range(count):
        payload = f"payload-{n}-中文".encode()
        url = base+"/batch/"+str(n)
        expected[url,"request"] = payload
        expected[url,"response"] = b"reply:"+payload
    keys = [(r["url"],r["kind"]) for r in batch]
    good = Counter(r["kind"] for r,k in zip(batch,keys) if k in expected and matches(r,expected[k]))
    print("Body count",len(batch),"verified",dict(good),"errors",Counter(r["error"] for r in batch))
    check("no missing or duplicate bodies",Counter(keys)==Counter(expected.keys()))
    check("batch hashes and completion",good=={"request":count,"response":count})
    for row in batch:
        if row["kind"]=="response":
            describe(row)
            break
    config = {"task":"integrity","resource":"Fetch","method":"POST","status":201,
              "event":"Network.requestWillBeSent"}
    events = pages("timeline",url="/batch/",config=config)
    exported = app("events_export",url="/batch/",config=config)
    records = json.loads(Path(exported["file"]).read_bytes())
    print("Filtered events",len(events),len(records))
    check("timeline pagination and JSON export",len(events)==len(records)==count
          and [x["seq"] for x in records]==[x["seq"] for x in events])
    check("request list filters",len(web("network_requests",filter="/batch/",method="POST",
                                        status="201")["data"]["requests"])==count)

    fetch("zip-utf8")
    for start in range(0,count,6):
        assert js("""Promise.all(Array.from({length:6},async(_,i)=>{
            const n=START+i,body="payload-"+n+"-中文";
            const r=await fetch('/utf8/'+n,{method:'POST',body});
            return await r.text()==='reply:'+body
        })).then(rows=>rows.every(Boolean))""".replace("START",str(start)))
    time.sleep(1)
    check("gzip explicit UTF8",any(matches(x,TEXT) for x in pages("bodies",url="/zip-utf8")))
    rows8 = pages("bodies",url="/utf8/")
    valid8 = {(x["url"],x["kind"]) for x in rows8 if matches(x,expected[x["url"].replace("/utf8/","/batch/"),x["kind"]])}
    print("Explicit UTF8 verified",len(valid8),len(rows8))
    check("concurrent explicit UTF8",len(valid8)==len(rows8)==count*2)
    def verify_large(path):
        length = js("fetch('/"+path+"').then(r=>r.arrayBuffer()).then(b=>b.byteLength)")
        check(path+" browser size",length==len(BINARY))
        time.sleep(1)
        large = pages("bodies",url="/"+path)
        check(f"{path} 8 MiB capture",len(large)==1 and matches(large[0],BINARY))
        if large:
            describe(large[0])
            seq = large[0]["seq"]
            offset, parts = 0, []
            while offset is not None:
                part = app("body",seq=seq,offset=offset,limit=524287)
                data = base64.b64decode(part["base64"])
                assert part["next"] is None or part["next"]==offset+len(data)>offset
                parts.append(data)
                offset = part["next"]
            check(f"{path} 8 MiB paged bytes",b"".join(parts)==BINARY)
            check(f"{path} 8 MiB exported bytes",Path(app("body_export",seq=seq)["path"]).read_bytes()==BINARY)
            check("reject out-of-range offset",denied("body",seq=seq,offset=len(BINARY)+1))

    for path in ("large", "paced"):
        verify_large(path)

    extended = os.environ.get("EXTENDED_NETWORK")=="true"
    for group in range(10 if extended else 1):
        prefix = f"/repeat/{group}/"
        sizes = js("""(async()=>{
            const sizes=[];
            for(let i=0;i<10;i++){
                const r=await fetch(PREFIX+i);
                sizes.push((await r.arrayBuffer()).byteLength);
            }
            return sizes;
        })()""".replace("PREFIX",json.dumps(prefix)))
        # Browser completion precedes durable capture. Check the actual final
        # state and measure backlog separately, without retrying any request.
        ended = time.monotonic()
        while True:
            repeated = pages("bodies",url=prefix)
            settled = len(repeated)>=10 and all(r["error"]!="capture pending or interrupted" for r in repeated)
            if settled or time.monotonic()-ended>20:
                break
            time.sleep(.25)
        print("Rapid capture drain seconds",round(time.monotonic()-ended,2))
        counts = {method:len(pages("timeline",url=prefix,config={"event":"Network."+method}))
                  for method in ("requestWillBeSent","responseReceived","loadingFinished")}
        print("Rapid timeline counts", counts)
        check("all rapid lifecycle events",all(n==10 for n in counts.values()))
        print("Rapid sequence",[(r["url"].split("/")[-1],r["bytes"],r["error"]) for r in repeated])
        verified = {r["url"] for r in repeated if matches(r,BINARY)}
        print("Rapid 8 MiB browser sizes",sizes,"captured", [r["bytes"] for r in repeated])
        print("Rapid capture errors",Counter(r["error"] for r in repeated))
        check("ten rapid browser downloads", sizes==[len(BINARY)]*10)
        check("ten rapid captures",len(repeated)==10 and verified=={base+prefix+str(i) for i in range(10)})

    cycles = 100 if extended else 30
    for i in range(cycles):
        app("record_stop")
        assert fetch("paused/"+str(i))=="/paused/"+str(i)
        app("record_start")
        assert fetch("resumed/"+str(i))=="/resumed/"+str(i)
    time.sleep(1)
    for label, expected_count in [("paused",0),("resumed",cycles)]:
        path = "/"+label+"/"
        bodies = pages("bodies",url=path)
        requests = pages("timeline",url=path,config={"event":"Network.requestWillBeSent"})
        print("Switch",label,"request events",len(requests),"body count",len(bodies))
        check(label+" recording boundary",len(requests)==len(bodies)==expected_count
              and {r["url"] for r in bodies}=={base+path+str(i) for i in range(expected_count)})

    for delay, endpoint in [(0,"off"),(.5,"xhr")]:
        before = len(pages("bodies",url="/"+endpoint))
        active = len(pages("bodies",url="/headers"))
        for i in range(5):
            app("record_stop")
            assert fetch(endpoint)==endpoint
            time.sleep(delay)
            app("record_start")
            assert fetch("headers")=="headers"
            time.sleep(delay)
        time.sleep(.5)
        off = len(pages("bodies",url="/"+endpoint))-before
        on = len(pages("bodies",url="/headers"))-active
        print("Recording delay, off, on",delay,off,on)
        check(f"recording off delay {delay}",off==0)
        check(f"recording on delay {delay}",on==5)
    app("record_stop")
    app("task_stop")
    web("close")
    other = app("copy")["id"]
    try:
        check("isolated timeline",not pages("timeline",id=other,url="/batch/"))
        if batch:
            for action in ("body","body_export"):
                check("isolated "+action,denied(action,id=other,seq=batch[0]["seq"]))
    finally:
        app("delete",id=other)
    web("open",url=base+"/")
    app("record_start")
    check("reopen after capture",fetch("route")=="route")
    time.sleep(.5)
    check("record after reopen",any(matches(r,b"route") for r in pages("bodies",url="/route")))
    app("record_stop")
    web("close")
