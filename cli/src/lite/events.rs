use super::*;
use crate::native::cdp::types::CdpEvent;
use std::io::{BufWriter, Write};

pub const SCHEMA:&str="
CREATE TABLE IF NOT EXISTS tasks(env INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE IF NOT EXISTS events(seq INTEGER PRIMARY KEY,env INTEGER,task TEXT,at TEXT DEFAULT(strftime('%Y-%m-%dT%H:%M:%fZ','now')),session TEXT,tab TEXT,request TEXT,event TEXT,url TEXT,method TEXT,resource TEXT,status INTEGER,details TEXT);
CREATE INDEX IF NOT EXISTS event_env ON events(env,seq);
CREATE INDEX IF NOT EXISTS event_request ON events(env,session,tab,request);
CREATE TABLE IF NOT EXISTS flows(env INTEGER,name TEXT,steps TEXT,PRIMARY KEY(env,name));
CREATE TABLE IF NOT EXISTS recording(env INTEGER PRIMARY KEY,enabled INTEGER);
CREATE TABLE IF NOT EXISTS recording_changes(env INTEGER,at_us INTEGER,enabled INTEGER,PRIMARY KEY(env,at_us));
";
pub fn record(c: &Connection, id: i64, session: &str, event: &CdpEvent) -> rusqlite::Result<()> {
    let p = &event.params;
    let request = p["requestId"].as_str();
    let meta = if event.method == "Network.requestWillBeSent" {
        let mut m = serde_json::Map::new();
        for (k, v) in p.as_object().into_iter().flatten() {
            let val = if k == "request" {
                serde_json::from_str(&capture::metadata(v)).unwrap_or_default()
            } else {
                v.clone()
            };
            m.insert(k.clone(), val);
        }
        Value::Object(m).to_string()
    } else {
        p.to_string()
    };
    c.execute(
        "INSERT INTO events(env,task,session,tab,request,event,url,method,resource,status,details)
    VALUES(?1,(SELECT name FROM tasks WHERE env=?1),?2,?3,?4,?5,?6,?7,?8,?9,?10)",
        params![
            id,
            session,
            event.session_id,
            request,
            event.method,
            p["url"]
                .as_str()
                .or(p["request"]["url"].as_str())
                .or(p["response"]["url"].as_str()),
            p["request"]["method"].as_str(),
            p["type"].as_str(),
            p["response"]["status"].as_i64(),
            meta
        ],
    )?;
    Ok(())
}
pub fn tool(c: &Connection, id: i64, name: &str, args: &Value, result: &Value) -> Result<()> {
    let details = json!({"arguments":args,"result":result});
    c.execute("INSERT INTO events(env,task,event,details) VALUES(?1,(SELECT name FROM tasks WHERE env=?1),?2,?3)",params![id,name,details.to_string()])?;
    Ok(())
}

fn export_body(c: &Connection, dir: &Path, id: i64, seq: i64, formatted: bool) -> Result<Value> {
    let (file, len, sha, complete): (String, u64, Option<String>, bool) = c.query_row(
        "SELECT file,bytes,sha256,complete FROM bodies WHERE env=? AND seq=?",
        params![id, seq],
        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
    )?;
    let src = dir.join("bodies").join(file);
    let path = dir.join("exports").join(format!(
        "{}.{}",
        uuid::Uuid::new_v4(),
        if formatted { "json" } else { "bin" }
    ));
    if formatted {
        let value: Value = serde_json::from_reader(std::io::BufReader::new(fs::File::open(src)?))?;
        let mut out = BufWriter::new(fs::File::create_new(&path)?);
        serde_json::to_writer_pretty(&mut out, &value)?;
        out.flush()?;
    } else {
        fs::copy(src, &path)?;
    }
    Ok(json!({"path":path,"sourceBytes":len,"sha256":sha,"complete":complete}))
}

pub fn manage(c: &Connection, dir: &Path, id: i64, a: &Value) -> Result<Value> {
    let action = a["action"].as_str().ok_or("action required")?;
    let cfg = &a["config"];
    let name = || {
        a["name"]
            .as_str()
            .filter(|x| !x.is_empty())
            .ok_or("name required")
    };
    match action {
        "task_start" => {
            c.execute(
                "INSERT OR REPLACE INTO tasks VALUES(?,?)",
                params![id, name()?],
            )?;
            return Ok(json!({"task":name()?}));
        }
        "task_stop" => {
            c.execute("DELETE FROM tasks WHERE env=?", [id])?;
            return Ok(json!({"stopped":true}));
        }
        "flow_save" => {
            let steps = a["steps"].as_array().ok_or("steps required")?;
            let mut data = vec![];
            for n in steps {
                let (tool, args): (String, String) = c.query_row(
                    "SELECT tool,args FROM log WHERE seq=? AND id=? AND tool!='browserlite'",
                    params![n.as_i64().ok_or("invalid step")?, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )?;
                let args: Value = serde_json::from_str(&args)?;
                crate::mcp::check_lite_call(&tool, &args)?;
                data.push(json!({"name":tool,"arguments":args}));
            }
            c.execute(
                "INSERT OR REPLACE INTO flows VALUES(?,?,?)",
                params![id, name()?, json!(data).to_string()],
            )?;
            return Ok(json!({"name":name()?,"steps":data}));
        }
        "flows" => {
            return Ok(json!(rows(
                c,
                &format!(
                    "SELECT json_object('name',name,'steps',json(steps)) FROM flows WHERE env={id}"
                )
            )?))
        }
        "record_start" | "record_stop" => {
            let enabled = action == "record_start";
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_micros() as i64;
            c.execute("INSERT OR IGNORE INTO recording_changes SELECT env,0,enabled FROM recording WHERE env=?", [id])?;
            c.execute("INSERT OR REPLACE INTO recording_changes VALUES(?,?,?)", params![id,now,enabled])?;
            c.execute(
                "INSERT OR REPLACE INTO recording VALUES(?,?)",
                params![id, enabled],
            )?;
            return Ok(json!({"recording":enabled}));
        }
        "clear_records" => {
            if c.query_row("SELECT owner IS NOT NULL FROM env WHERE id=?", [id], |r| {
                r.get::<_, bool>(0)
            })? {
                return Err("close environment first".into());
            }
            let files = rows(
                c,
                &format!("SELECT json_quote(file) FROM bodies WHERE env={id}"),
            )?;
            for f in &files {
                let name = uuid::Uuid::parse_str(f.as_str().ok_or("invalid body")?)?;
                let path = dir.join("bodies").join(name.to_string());
                if path.exists() {
                    fs::remove_file(path)?
                }
            }
            c.execute("DELETE FROM bodies WHERE env=?", [id])?;
            c.execute("DELETE FROM events WHERE env=?", [id])?;
            c.execute("DELETE FROM recording_changes WHERE env=?", [id])?;
            return Ok(json!({"removed":files.len()}));
        }
        "body_export" => {
            fs::create_dir_all(dir.join("exports"))?;
            return export_body(
                c,
                dir,
                id,
                a["seq"].as_i64().ok_or("seq required")?,
                cfg["pretty"] == true,
            );
        }
        _ => {}
    }
    let pattern = cfg["regex"]
        .as_str()
        .map(regex_lite::Regex::new)
        .transpose()?;
    let export = action == "events_export";
    let limit = c.query_row("SELECT value FROM settings WHERE key='pageSize'", [], |r| {
        r.get::<_, usize>(0)
    })?;
    let mut stmt=c.prepare("SELECT json_object('seq',e.seq,'at',e.at,'task',e.task,'session',e.session,'tab',e.tab,'request',e.request,'event',e.event,'url',coalesce(e.url,q.url),'method',coalesce(e.method,q.method),'resource',coalesce(e.resource,q.resource),'status',coalesce(e.status,r.status,json_extract(r.details,'$.redirectResponse.status')),'details',json(e.details)) FROM events e
    LEFT JOIN events q ON q.seq=(SELECT max(seq) FROM events WHERE env=e.env AND session=e.session AND tab=e.tab AND request=e.request AND event='Network.requestWillBeSent' AND seq<=e.seq)
    LEFT JOIN events r ON r.seq=(SELECT min(seq) FROM events
      WHERE env=q.env AND session=q.session AND tab=q.tab AND request=q.request AND seq>q.seq
      AND event IN ('Network.responseReceived','Network.requestWillBeSent'))
    WHERE e.env=? AND e.seq>? ORDER BY e.seq")?;
    let iter = stmt.query_map(params![id, a["after"].as_i64().unwrap_or(0)], |r| {
        r.get::<_, String>(0)
    })?;
    let mut entries = Vec::new();
    let path = dir
        .join("exports")
        .join(format!("{}.json", uuid::Uuid::new_v4()));
    let mut output = if export {
        fs::create_dir_all(dir.join("exports"))?;
        let mut f = BufWriter::new(fs::File::create_new(&path)?);
        f.write_all(b"[")?;
        Some(f)
    } else {
        None
    };
    let mut count = 0;
    let mut errors = 0;
    for item in iter {
        let text = item?;
        let v: Value = serde_json::from_str(&text)?;
        let url = v["url"].as_str().unwrap_or_default();
        let at = v["at"].as_str().unwrap_or_default();
        if [
            "task", "session", "tab", "request", "event", "method", "resource", "status",
        ]
        .iter()
        .any(|&k| !cfg[k].is_null() && cfg[k] != v[k])
            || !url.contains(a["url"].as_str().unwrap_or_default())
            || pattern.as_ref().is_some_and(|re| !re.is_match(url))
            || cfg["from"].as_str().is_some_and(|s| at < s)
            || cfg["to"].as_str().is_some_and(|s| at > s)
        {
            continue;
        }
        if matches!(
            v["event"].as_str(),
            Some(
                "BrowserLite.pageException"
                    | "Runtime.exceptionThrown"
                    | "Network.loadingFailed"
                    | "Audits.issueAdded"
            )
        ) || v["details"]["result"]["isError"] == true
        {
            errors += 1;
        }
        if let Some(f) = output.as_mut() {
            if count > 0 {
                f.write_all(b",")?
            }
            f.write_all(text.as_bytes())?;
        } else {
            entries.push(v);
        }
        count += 1;
        if !export && count >= limit {
            break;
        }
    }
    if let Some(mut f) = output {
        f.write_all(b"]")?;
        f.flush()?;
        return Ok(json!({"file":path,"count":count,"errors":errors}));
    }
    Ok(json!({"entries":entries,"errors":errors,"after":entries.last().map(|x|&x["seq"])}))
}
