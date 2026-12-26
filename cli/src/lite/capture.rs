use super::*;
use crate::native::cdp::{client::CdpClient, types::CdpEvent};
use base64::{engine::general_purpose::STANDARD, Engine};
use sha2::{Digest, Sha256};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::{
    collections::HashMap,
    sync::{atomic::Ordering, Arc},
};

#[derive(Default)]
struct Progress {
    bytes: u64,
    hash: Sha256,
}
impl Progress {
    fn append(&mut self, out: &mut impl Write, mut chunk: &[u8]) -> io::Result<()> {
        while !chunk.is_empty() {
            match out.write(chunk) {
                Ok(0) => return Err(io::ErrorKind::WriteZero.into()),
                Ok(n) => {
                    self.hash.update(&chunk[..n]);
                    self.bytes += n as u64;
                    chunk = &chunk[n..];
                }
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }
}
struct Body {
    seq: i64,
    file: fs::File,
    progress: Progress,
    expected: u64,
    failure: Option<String>,
    stream_missed: bool,
    empty_allowed: bool,
    charset: Option<&'static encoding_rs::Encoding>,
}
pub(super) fn metadata(value: &Value) -> String {
    let fields: std::collections::BTreeMap<_, _> = value
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(key, _)| !matches!(key.as_str(), "postData" | "postDataEntries"))
        .collect();
    json!(fields).to_string()
}
impl Body {
    fn open(
        c: &Connection,
        dir: &Path,
        id: i64,
        event: &CdpEvent,
        kind: &str,
        meta: &Value,
    ) -> Result<Self> {
        let name = uuid::Uuid::new_v4().to_string();
        c.execute(
            "INSERT INTO bodies(env,tab,request,kind,url,meta,file) VALUES(?,?,?,?,?,?,?)",
            params![
                id,
                event.session_id,
                event.params["requestId"].as_str(),
                kind,
                meta["url"].as_str(),
                metadata(meta),
                name
            ],
        )?;
        let seq = c.last_insert_rowid();
        let file = fs::File::create_new(dir.join(name)).inspect_err(|e| {
            let _ = c.execute(
                "UPDATE bodies SET error=? WHERE seq=?",
                params![e.to_string(), seq],
            );
        })?;
        Ok(Self {
            seq,
            file,
            progress: Progress::default(),
            expected: 0,
            failure: None,
            stream_missed: false,
            empty_allowed: matches!(meta["status"].as_u64(), Some(204 | 205 | 304))
                || content_length(&meta["headers"]) == Some(0),
            charset: meta["charset"].as_str().filter(|s| !s.is_empty())
                .and_then(|s| encoding_rs::Encoding::for_label(s.as_bytes())),
        })
    }
    fn encoded(&mut self, s: &str) {
        if self.failure.is_some() {
            return;
        }
        for part in s.as_bytes().chunks(64 * 1024) {
            let result = STANDARD
                .decode(part)
                .map_err(io::Error::other)
                .and_then(|bytes| self.progress.append(&mut self.file, &bytes));
            if let Err(e) = result {
                self.failure = Some(e.to_string());
                break;
            }
        }
    }
    fn needs_buffer(&self) -> bool {
        self.progress.bytes == 0
            && (1..=10_000_000).contains(&self.expected)
            && (self.failure.is_none() || self.stream_missed)
    }
    fn buffered(&mut self, data: &Value) {
        let Some(body) = data["body"].as_str() else {
            self.failure = Some("missing response body".into());
            return;
        };
        self.failure = None;
        if data["base64Encoded"] == true {
            self.encoded(body);
        } else {
            // CDP returns decoded text for a buffered response. Undo the
            // browser's legacy decoding only if the conversion is lossless.
            let bytes = if body.len() as u64 != self.expected {
                let encoding = self.charset.unwrap_or(encoding_rs::WINDOWS_1252);
                let (raw, _, errors) = encoding.encode(body);
                if errors || raw.len() as u64 != self.expected || body.contains('\u{fffd}') {
                    self.failure = Some("cannot recover original response encoding".into());
                    return;
                }
                raw
            } else {
                std::borrow::Cow::Borrowed(body.as_bytes())
            };
            if let Err(e) = self.progress.append(&mut self.file, &bytes) {
                self.failure = Some(e.to_string());
            }
        }
    }
    fn finish(self, c: &Connection, reason: Option<&str>) -> rusqlite::Result<()> {
        let mut error = self.failure.or_else(|| reason.map(str::to_owned));
        if self.progress.bytes != self.expected {
            error.get_or_insert_with(|| {
                format!(
                    "source supplied {} of {} bytes",
                    self.progress.bytes, self.expected
                )
            });
        }
        if let Err(e) = self.file.sync_data() {
            error.get_or_insert_with(|| e.to_string());
        }
        c.execute(
            "UPDATE bodies SET bytes=?,sha256=?,complete=?,error=? WHERE seq=?",
            params![
                self.progress.bytes,
                hex::encode(self.progress.hash.finalize()),
                error.is_none(),
                error,
                self.seq
            ],
        )?;
        Ok(())
    }
}

pub fn query(c: &Connection, dir: &Path, id: i64, a: &Value) -> Result<Value> {
    let settings = |key: &str| {
        c.query_row("SELECT value FROM settings WHERE key=?", [key], |r| {
            r.get::<_, i64>(0)
        })
    };
    // A killed writer never gets to finalize the index. Only reconcile when
    // no live client owns the environment. Never infer success from file size.
    if !c.query_row(
        "SELECT EXISTS(SELECT 1 FROM env WHERE id=? AND owner IS NOT NULL)",
        [id],
        |r| r.get::<_, bool>(0),
    )? {
        let mut pending = c.prepare("SELECT seq,file FROM bodies WHERE env=? AND complete=0 AND error='capture pending or interrupted'")?;
        let files = pending
            .query_map([id], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        for (seq, file) in files {
            let (bytes, error) = match fs::metadata(dir.join("bodies").join(file)) {
                Ok(meta) => (
                    meta.len(),
                    "capture interrupted before finalization".to_owned(),
                ),
                Err(e) => (0, e.to_string()),
            };
            c.execute(
                "UPDATE bodies SET bytes=?,error=? WHERE seq=? AND complete=0",
                params![bytes, error, seq],
            )?;
        }
    }
    let used = c.query_row("SELECT coalesce(sum(bytes),0) FROM bodies", [], |r| {
        r.get::<_, i64>(0)
    })?;
    if a["action"] == "bodies" {
        let mut stmt=c.prepare("SELECT json_object('seq',seq,'time',at,'tab',tab,'request',request,'url',url,'kind',kind,'bytes',bytes,'sha256',sha256,'complete',complete,'error',error) FROM bodies WHERE env=? AND seq>? AND instr(url,?)>0 ORDER BY seq LIMIT ?")?;
        let data = stmt.query_map(
            params![
                id,
                a["after"].as_i64().unwrap_or(0),
                a["url"].as_str().unwrap_or(""),
                settings("pageSize")?
            ],
            |r| r.get::<_, String>(0),
        )?;
        let entries = data
            .map(|s| Ok(serde_json::from_str::<Value>(&s?)?))
            .collect::<Result<Vec<_>>>()?;
        return Ok(
            json!({"entries":entries,"usedBytes":used,"warning":used>=settings("warningBytes")?}),
        );
    }
    let seq = a["seq"].as_i64().ok_or("seq required")?;
    type Record = (String, bool, Option<String>, Option<String>, String);
    let (file, complete, error, hash, meta): Record = c.query_row(
        "SELECT file,complete,error,sha256,meta FROM bodies WHERE env=? AND seq=?",
        params![id, seq],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
    )?;
    let mut f = fs::File::open(dir.join("bodies").join(file))?;
    let total = f.metadata()?.len();
    let offset = a["offset"].as_u64().unwrap_or_default();
    if offset > total {
        return Err("offset exceeds body length".into());
    }
    f.seek(SeekFrom::Start(offset))?;
    let size = a["limit"]
        .as_u64()
        .unwrap_or(settings("previewBytes")? as u64)
        .clamp(1, 4 * 1024 * 1024);
    let mut buf = vec![0; (total - offset).min(size) as usize];
    f.read_exact(&mut buf)?;
    let next = offset + buf.len() as u64;
    Ok(
        json!({"seq":seq,"meta":serde_json::from_str::<Value>(&meta)?,"bytes":total,"complete":complete,"error":error,"sha256":hash,"base64":STANDARD.encode(buf),"offset":offset,"next":(next<total).then_some(next)}),
    )
}

fn content_length(headers: &Value) -> Option<u64> {
    headers
        .as_object()
        .and_then(|h| {
            h.iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
        })
        .and_then(|(_, v)| v.as_str()?.trim().parse::<u64>().ok())
}

// ExtraInfo may precede or follow the request. CDP reuses requestId on
// redirects, so skip exactly the previous hops that emitted extra info.
fn verify_upload(c: &Connection, id: i64, session: &str, key: &(Option<String>, String), b: &mut Body) {
    if b.failure.as_deref() != Some("upload length not verified") {
        return;
    }
    let headers = c.query_row(
        "SELECT json_extract(details,'$.headers') FROM events
         WHERE env=?1 AND session=?2 AND tab IS ?3 AND request=?4
         AND event='Network.requestWillBeSentExtraInfo'
         ORDER BY seq LIMIT 1 OFFSET (
           SELECT count(*) FROM events WHERE env=?1 AND session=?2 AND tab IS ?3 AND request=?4
           AND event='Network.requestWillBeSent' AND json_extract(details,'$.redirectHasExtraInfo')=1
         )",
        params![id, session, key.0, key.1], |r| r.get::<_,String>(0));
    if let Some(length) = headers.ok().and_then(|h| serde_json::from_str::<Value>(&h).ok())
        .and_then(|v| content_length(&v))
    {
        b.expected = length;
        b.failure = None;
    }
}

fn upload(body: &mut Body, req: &Value) {
    let length = content_length(&req["headers"]);
    if let Some(parts) = req["postDataEntries"].as_array() {
        for part in parts {
            if let Some(s) = part["bytes"].as_str() {
                body.encoded(s)
            } else {
                body.failure = Some("upload entry missing from CDP".into());
                break;
            }
        }
    } else if let Some(s) = req["postData"].as_str() {
        if let Err(e) = body.progress.append(&mut body.file, s.as_bytes()) {
            body.failure = Some(e.to_string());
        }
    } else {
        body.failure = Some("CDP did not supply upload bytes".into());
    }
    body.expected = length.unwrap_or(body.progress.bytes);
    if length.is_none() {
        body.failure
            .get_or_insert_with(|| "upload length not verified".into());
    }
}
async fn read_blob(
    client: &CdpClient,
    event: &CdpEvent,
    body: &mut Body,
) -> std::result::Result<(), String> {
    let req = &event.params["request"];
    let key = json!(format!(
        "{} {}",
        req["method"].as_str().unwrap_or(""),
        req["url"].as_str().unwrap_or("")
    ));
    let id = &event.params["requestId"];
    loop {
        let pos = body.progress.bytes;
        let js = format!("window.__browserLiteUploads?.({key},{id},{pos})");
        let reply = client
            .send_command(
                "Runtime.evaluate",
                Some(json!({"expression":js,"returnByValue":true,"awaitPromise":true})),
                event.session_id.as_deref(),
            )
            .await?;
        let part = &reply["result"]["value"];
        let size = part["size"]
            .as_u64()
            .ok_or("CDP omitted upload bytes and no matching immutable Blob was found")?;
        if body.expected != 0 && size != body.expected {
            return Err("upload length mismatch".into());
        }
        body.expected = size;
        body.failure = None;
        body.encoded(part["data"].as_str().ok_or("missing Blob data")?);
        if body.failure.is_some() || body.progress.bytes == size {
            return Ok(());
        }
        if body.progress.bytes <= pos || body.progress.bytes > size {
            return Err("invalid Blob offset".into());
        }
    }
}
pub fn attach(client: &Arc<CdpClient>) {
    let Some(id) = env::var("BROWSERLITE_ENV")
        .ok()
        .and_then(|s| s.parse::<i64>().ok())
    else {
        return;
    };
    let (mut events, lost) = client.subscribe_methods_bounded_with_loss(
        &[
            "Network.webSocketCreated",
            "Network.webSocketWillSendHandshakeRequest",
            "Network.webSocketHandshakeResponseReceived",
            "Network.webSocketFrameReceived",
            "Network.webSocketFrameSent",
            "Network.webSocketFrameError",
            "Network.webSocketClosed",
            "Network.eventSourceMessageReceived",
            "Network.requestWillBeSentExtraInfo",
            "Network.responseReceivedExtraInfo",
            "Runtime.consoleAPICalled",
            "Runtime.exceptionThrown",
            "Runtime.bindingCalled",
            "Log.entryAdded",
            "Debugger.scriptParsed",
            "Debugger.paused",
            "Debugger.resumed",
            "Security.visibleSecurityStateChanged",
            "Audits.issueAdded",
            "Network.requestWillBeSent",
            "Network.responseReceived",
            "Network.dataReceived",
            "Network.loadingFinished",
            "Network.loadingFailed",
        ],
        128,
    );
    let weak = Arc::downgrade(client);
    let session = uuid::Uuid::new_v4().to_string();
    let default = env::var_os("BROWSERLITE_CAPTURE").is_some();
    tokio::spawn(async move {
        let dir = root().join("bodies");
        let Ok(c) = db(&root()) else { return };
        if let Err(e) = fs::create_dir_all(&dir) {
            eprintln!("{e}");
            return;
        }
        let mut uploads = HashMap::<(Option<String>, String), Body>::new();
        let mut decisions = HashMap::<(Option<String>, String), (bool, bool)>::new();
        let mut open = HashMap::<(Option<String>, String), Body>::new();
        while let Some(mut event) = events.recv().await {
            if lost.swap(false, Ordering::SeqCst) {
                decisions.clear();
                for (_, b) in open.drain().chain(uploads.drain()) {
                    let _ = b.finish(&c, Some("CDP queue overflow"));
                }
                let _=c.execute("INSERT INTO log(id,tool,args,result) VALUES(?,'capture','{}','{\"error\":\"CDP queue overflow\"}')",[id]);
            }
            if event.method == "Runtime.bindingCalled" {
                if event.params["name"] != "__browserLitePageError" {
                    continue;
                }
                let Some(payload) = event.params["payload"].as_str() else {
                    continue;
                };
                let Ok(mut details) = serde_json::from_str::<Value>(payload) else {
                    continue;
                };
                if !matches!(
                    details["kind"].as_str(),
                    Some("error" | "unhandledrejection")
                ) || !details["message"].is_string()
                    || !details["stack"].is_string()
                {
                    continue;
                }
                details["executionContextId"] = event.params["executionContextId"].clone();
                event.method = "BrowserLite.pageException".into();
                event.params = details;
            }
            let p = &event.params;
            let request = p["requestId"].as_str().unwrap_or("");
            let key = (event.session_id.clone(), request.to_owned());
            // Decide once at request start, not when this disk writer drains
            // its queue. Preserve that choice through redirects and completion.
            if event.method == "Network.requestWillBeSent" && !request.is_empty() {
                let stamp = p["wallTime"].as_f64().map(|s| (s * 1e6) as i64).unwrap_or(i64::MAX);
                let record = c.query_row(
                    "SELECT enabled FROM recording_changes WHERE env=? AND at_us<=?
                     ORDER BY at_us DESC LIMIT 1", params![id,stamp], |r| r.get::<_,bool>(0)
                ).optional().map(|x| x.unwrap_or(default)).unwrap_or(false);
                let old = decisions.get(&key).map(|x| x.0);
                let enabled = if p.get("redirectResponse").is_some() { old.unwrap_or(record) } else { record };
                decisions.insert(key.clone(), (enabled, p["request"]["method"] == "HEAD"));
            }
            let decision = if matches!(event.method.as_str(),"Network.loadingFailed" | "Network.loadingFinished") {
                decisions.remove(&key)
            } else {
                decisions.get(&key).copied()
            };
            let recording = !event.method.starts_with("Network.") || decision.map(|v| v.0).unwrap_or_else(|| {
                c.query_row("SELECT enabled FROM recording WHERE env=?", [id], |r| r.get(0))
                    .optional().map(|v| v.unwrap_or(default)).unwrap_or(false)
            });
            if !recording {
                continue;
            }
            if event.method != "Network.dataReceived" {
                if let Err(err) = events::record(&c, id, &session, &event) {
                    eprintln!("{err}")
                }
            }
            if request.is_empty() {
                continue;
            }
            match event.method.as_str() {
                "Network.requestWillBeSent" => {
                    if let Some(b) = open.remove(&key) {
                        let _ = b.finish(&c, Some("redirect before end"));
                    }
                    if let Some(previous) = uploads.remove(&key) {
                        let reason = p.get("redirectResponse").is_none().then_some("upload interrupted");
                        let _ = previous.finish(&c, reason);
                    }
                    if p["request"]["hasPostData"] == true {
                        let Ok(mut b) = Body::open(&c, &dir, id, &event, "request", &p["request"])
                        else {
                            continue;
                        };
                        upload(&mut b, &p["request"]);
                        if b.progress.bytes == 0 && b.failure.is_some() {
                            if let Some(client) = weak.upgrade() {
                                if let Err(e) = read_blob(&client, &event, &mut b).await {
                                    b.failure = Some(e);
                                }
                            }
                        }
                        verify_upload(&c, id, &session, &key, &mut b);
                        uploads.insert(key, b);
                    }
                }
                "Network.requestWillBeSentExtraInfo" => {
                    if let Some(b) = uploads.get_mut(&key) {
                        verify_upload(&c, id, &session, &key, b);
                    }
                }
                "Network.responseReceived" => {
                    let Some(client) = weak.upgrade() else { break };
                    let Ok(mut b) = Body::open(&c, &dir, id, &event, "response", &p["response"])
                    else {
                        continue;
                    };
                    b.empty_allowed |= decision.is_some_and(|(_, head)| head);
                    if b.empty_allowed {
                        open.insert(key, b);
                        continue;
                    }
                    match client
                        .send_command(
                            "Network.streamResourceContent",
                            Some(json!({"requestId":request})),
                            event.session_id.as_deref(),
                        )
                        .await
                    {
                        Ok(data) => match data["bufferedData"].as_str() {
                            Some(s) => b.encoded(s),
                            None => b.failure = Some("missing bufferedData".into()),
                        },
                        Err(e) => {
                            b.stream_missed = true;
                            b.failure = Some(e);
                        }
                    }
                    open.insert(key, b);
                }
                "Network.dataReceived" => {
                    if let Some(b) = open.get_mut(&key) {
                        b.expected += p["dataLength"].as_u64().unwrap_or(0);
                        if let Some(s) = p["data"].as_str() {
                            b.encoded(s)
                        }
                    }
                }
                "Network.loadingFinished" | "Network.loadingFailed" => {
                    // Fast and cached responses can finish before streaming starts.
                    // Recover within the bounded browser buffer, never on failure.
                    if event.method == "Network.loadingFinished" {
                        if let Some(b) = open.get_mut(&key).filter(|b| b.needs_buffer()) {
                            let Some(client) = weak.upgrade() else { break };
                            match client
                                .send_command(
                                    "Network.getResponseBody",
                                    Some(json!({"requestId":request})),
                                    event.session_id.as_deref(),
                                )
                                .await
                            {
                                Ok(data) => b.buffered(&data),
                                Err(e) => b.failure = Some(e),
                            }
                        }
                    }
                    for b in [open.remove(&key), uploads.remove(&key)]
                        .into_iter()
                        .flatten()
                    {
                        let issue = if event.method == "Network.loadingFailed" {
                            Some(p["errorText"].as_str().unwrap_or("transfer interrupted"))
                        } else {
                            None
                        };
                        let _ = b.finish(&c, issue);
                    }
                }
                _ => {}
            }
        }
        for (_, b) in open.into_iter().chain(uploads) {
            let _ = b.finish(&c, Some("CDP disconnected"));
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn extra_headers_are_scoped_to_the_redirect_hop() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let c = db(tmp.path())?;
        let key = (Some("tab".to_owned()), "req".to_owned());
        let event = |name: &str, mut p: Value| {
            p["requestId"] = json!("req");
            CdpEvent { method: format!("Network.{name}"), session_id: key.0.clone(), params: p }
        };
        let extra = |n: u64| event("requestWillBeSentExtraInfo",
            json!({"headers":{"content-length":n.to_string()}}));
        let first = event("requestWillBeSent", json!({"request":{"url":"/a","method":"POST"}}));
        let second = event("requestWillBeSent", json!({"request":{"url":"/b","method":"POST"},
            "redirectResponse":{"status":307},"redirectHasExtraInfo":true}));
        let first_extra = extra(3);
        let second_extra = extra(5);
        for e in [&first_extra, &first, &second, &second_extra] {
            events::record(&c, 123456, "test", e)?;
            if e.method == "Network.requestWillBeSent" {
                let mut b = Body::open(&c, tmp.path(), 123456, e, "request", &e.params["request"])?;
                upload(&mut b, &json!({"postData":"abc"}));
                verify_upload(&c, 123456, "test", &key, &mut b);
                if e.params["redirectHasExtraInfo"] == true {
                    assert!(b.failure.is_some(), "must not reuse the previous hop length");
                } else {
                    assert!(b.failure.is_none());
                }
            }
        }
        let mut b = Body::open(&c, tmp.path(), 123456, &second, "request", &second.params["request"])?;
        upload(&mut b, &json!({"postData":"abc"}));
        verify_upload(&c, 123456, "test", &key, &mut b);
        assert_eq!(b.expected, 5);
        let seq = b.seq;
        b.finish(&c, None)?;
        assert!(!c.query_row("SELECT complete FROM bodies WHERE seq=?", [seq], |r| r.get::<_,bool>(0))?);
        let response = event("responseReceived", json!({"response":{"url":"/b","status":201}}));
        events::record(&c, 123456, "test", &response)?;
        let timeline = events::manage(&c, tmp.path(), 123456,
            &json!({"action":"timeline","config":{"event":"Network.requestWillBeSent"}}))?;
        assert_eq!(timeline["entries"][0]["status"], 307);
        assert_eq!(timeline["entries"][1]["status"], 201);
        Ok(())
    }

    #[test]
    fn index_keeps_headers_without_duplicating_uploads() {
        let req = json!({"method":"POST","headers":{"X":"raw"},"postData":"abc","postDataEntries":[{"bytes":"YWJj"}]});
        let index: Value = serde_json::from_str(&metadata(&req)).unwrap();
        assert_eq!(index, json!({"method":"POST","headers":{"X":"raw"}}));
    }
    #[test]
    fn short_write_counts_only_saved_bytes() {
        let mut p = Progress::default();
        let mut storage = [0u8; 3];
        let error = p
            .append(&mut storage.as_mut_slice(), b"abcdef")
            .unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::WriteZero);
        assert_eq!(p.bytes, 3);
        assert_eq!(storage, *b"abc");
        assert_eq!(p.hash.finalize(), Sha256::digest(b"abc"));
    }
    #[test]
    fn full_volume_and_writer_crash_preserve_partial_data() -> Result<()> {
        struct Limited(fs::File);
        impl Write for Limited {
            fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
                if self.0.metadata()?.len() >= 3 {
                    return Err(io::ErrorKind::StorageFull.into());
                }
                self.0.write(&buf[..buf.len().min(3)])
            }
            fn flush(&mut self) -> io::Result<()> {
                self.0.flush()
            }
        }
        let tmp = tempfile::tempdir()?;
        let c = db(tmp.path())?;
        let dir = tmp.path().join("bodies");
        fs::create_dir(&dir)?;
        let event = CdpEvent {
            method: "Network.responseReceived".into(),
            session_id: None,
            params: json!({"requestId":"id"}),
        };
        for crash in [false, true] {
            let mut body = Body::open(
                &c,
                &dir,
                123456,
                &event,
                "response",
                &json!({"url":"http://localhost/"}),
            )?;
            let seq = body.seq;
            let mut writer = Limited(body.file.try_clone()?);
            let failure = body.progress.append(&mut writer, b"abcdef").unwrap_err();
            assert_eq!(failure.kind(), io::ErrorKind::StorageFull);
            let message = failure.to_string();
            body.failure = Some(message.clone());
            if crash {
                drop(body);
            } else {
                body.finish(&c, None)?;
            }
            let result = query(
                &c,
                tmp.path(),
                123456,
                &json!({"action":"bodies","after":seq-1}),
            )?;
            let item = &result["entries"][0];
            assert_eq!(item["bytes"], 3);
            assert_eq!(item["complete"], 0);
            if crash {
                assert!(item["error"].as_str().unwrap().contains("interrupted"));
            } else {
                assert_eq!(item["error"], message);
            }
            let data = query(&c, tmp.path(), 123456, &json!({"action":"body","seq":seq}))?;
            assert_eq!(data["base64"], "YWJj");
        }
        Ok(())
    }
    #[test]
    fn segmented_reads_preserve_partial_data_and_report_interruptions() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let root = tmp.path();
        let c = db(root)?;
        let dir = root.join("bodies");
        fs::create_dir(&dir)?;
        let event = CdpEvent {
            method: "Network.responseReceived".into(),
            session_id: Some("tab".into()),
            params: json!({"requestId":"r1"}),
        };
        for (expected, reason, success) in [
            (5, None, true),
            (6, None, false),
            (5, Some("interrupted"), false),
        ] {
            let mut b = Body::open(
                &c,
                &dir,
                123456,
                &event,
                "response",
                &json!({"url":"http://localhost/"}),
            )?;
            let seq = b.seq;
            b.expected = expected;
            b.encoded(&STANDARD.encode([0, 1, 255]));
            b.encoded(&STANDARD.encode([3, 4]));
            b.finish(&c, reason)?;
            let mut bytes = vec![];
            let mut offset = 0;
            loop {
                let v = query(
                    &c,
                    root,
                    123456,
                    &json!({"action":"body","seq":seq,"offset":offset,"limit":2}),
                )?;
                assert_eq!(v["complete"], success);
                assert_eq!(v["error"].is_null(), success);
                bytes.extend(STANDARD.decode(v["base64"].as_str().unwrap())?);
                let Some(next) = v["next"].as_u64() else {
                    break;
                };
                offset = next;
            }
            assert_eq!(bytes, [0, 1, 255, 3, 4]);
            assert!(query(&c, root, 654321, &json!({"action":"body","seq":seq})).is_err());
        }
        Ok(())
    }
}
