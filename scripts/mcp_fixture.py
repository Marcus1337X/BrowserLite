"""Small loopback fixture for manual BrowserLite MCP checks. No browser automation."""
import base64
import hashlib
import json
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

PAGE = """<!doctype html><html lang="en"><meta charset=utf-8><title>BrowserLite Lab</title>
<link rel="icon" href="data:,"><h1>BrowserLite Lab</h1>
<label>Name <input id="name" placeholder="Name"></label>
<button id="go" onclick="this.textContent='Done'" ondblclick="this.textContent='Twice'">Run</button>
<label>Flag<input type=checkbox id=flag></label><select id=pick aria-label=Choice><option>A</option><option>B</option></select>
<input type=file id=file aria-label=File><a id=save href="/download" download>Download</a>
<div draggable=true id=src ondragstart="event.dataTransfer.setData('text/plain','ok')">Drag</div>
<div id=dst ondragover="event.preventDefault()" ondrop="event.preventDefault();this.textContent='Dropped'">Drop</div>
<iframe title="Frame" id=frame src="/frame"></iframe><div style="height:130vh"></div><p id=end>Finish</p>
<script>
console.log("lab-ready");
async function exercise(){
 const post=await fetch('/echo?case=1',{method:'POST',headers:{'Content-Type':'application/json','X-Lab':'sample'},body:JSON.stringify({msg:'中文',n:7})});
 const result=await post.json();
 await new Promise((ok,err)=>{let x=new XMLHttpRequest();x.open('GET','/xhr');x.onload=ok;x.onerror=err;x.send()});
 for(const path of ['redirect','fail','binary','chunked','broken']){
  try{result[path]=(await (await fetch('/'+path)).arrayBuffer()).byteLength}catch{result[path]='interrupted'}
 }
 await Promise.all([new Promise(ok=>{let e=new EventSource('/sse');e.onmessage=m=>{result.sse=m.data;e.close();ok()}}),
 new Promise(ok=>{let w=new WebSocket('ws://'+location.host+'/ws');w.onopen=()=>w.send('client');w.onmessage=m=>{result.ws=m.data;w.close();ok()}})]);
 return result
}
const mc=document.modelContext||navigator.modelContext;
if(mc)for(const name of ['echo','slow'])mc.registerTool({name,description:'Lab '+name,inputSchema:{type:'object',properties:{}},execute:async()=>name=='slow'?new Promise(()=>{}):{value:'ok'}});
</script></html>""".encode()


class Fixture(BaseHTTPRequestHandler):
    def log_message(self, *args):
        pass

    def send(self, data, mime="text/plain", status=200, **headers):
        self.send_response(status)
        self.send_header("Content-Type", mime)
        self.send_header("Cache-Control", "no-store")
        for k, v in headers.items():
            self.send_header(k.replace("_", "-"), v)
        if "Transfer_Encoding" not in headers and "Content_Length" not in headers:
            self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_POST(self):
        if self.path != "/echo?case=1" or not 0 < int(self.headers.get("Content-Length",0)) <= 4096:
            return self.send_error(400)
        data = self.rfile.read(int(self.headers["Content-Length"]))
        self.server.observed["post"] = [len(data), hashlib.sha256(data).hexdigest(),
                                       self.headers.get("X-Lab") == "sample"]
        self.send(data, "application/json", 201, X_Reply="echo")

    def do_GET(self):
        p = self.path
        if p in getattr(self.server, "libraries", {}):
            self.send(self.server.libraries[p],"application/javascript")
        elif p == "/":
            self.send(PAGE, "text/html;charset=utf-8")
        elif p == "/exit-test":
            self.send(b'{"ip":"192.0.2.5","country_code":"DE","timezone":"Europe/Berlin"}',"application/json")
        elif p == "/frame":
            self.send(b"<h2>Inside</h2>", "text/html")
        elif p == "/download":
            self.send(b"lab-download", "application/octet-stream", Content_Disposition="attachment; filename=lab.txt")
        elif p == "/redirect":
            self.send(b"", status=302, Location="/final")
        elif p == "/fail":
            self.send(b'{"error":"lab"}', "application/json", 503)
        elif p == "/binary":
            self.send(bytes(range(256))*17, "application/octet-stream")
        elif p == "/broken":
            self.send(b"partial"*512, Content_Length="8192")
            time.sleep(.15)
        elif p == "/chunked":
            self.protocol_version = "HTTP/1.1"
            self.send(b"3\r\nabc\r\n3\r\ndef\r\n0\r\n\r\n", Transfer_Encoding="chunked")
        elif p == "/sse":
            self.send(b"data: green\n\n", "text/event-stream")
        elif p == "/ws":
            self.protocol_version = "HTTP/1.1"
            key = self.headers["Sec-WebSocket-Key"]+"258EAFA5-E914-47DA-95CA-C5AB0DC85B11"
            self.send_response(101)
            self.send_header("Upgrade","websocket")
            self.send_header("Connection","Upgrade")
            self.send_header("Sec-WebSocket-Accept",base64.b64encode(hashlib.sha1(key.encode()).digest()).decode())
            self.end_headers()
            self.wfile.write(b"\x81\x05hello")
            time.sleep(.3)
        elif p == "/stats":
            self.send(json.dumps(self.server.observed).encode(),"application/json")
        elif p in ["/xhr","/final","/route","/off","/headers"]:
            self.server.observed[p] = self.server.observed.get(p,0)+1
            if p == "/headers":
                self.server.observed["header_ok"] = self.headers.get("X-Probe") == "verified"
            self.send(p[1:].encode())
        else:
            self.send(b"unknown",status=404)


if __name__ == "__main__":
    with ThreadingHTTPServer(("127.0.0.1",0),Fixture) as server:
        server.observed = {}
        print(f"http://127.0.0.1:{server.server_port}", flush=True)
        threading.Thread(target=server.serve_forever,daemon=True).start()
        try:
            input()
        finally:
            server.shutdown()
