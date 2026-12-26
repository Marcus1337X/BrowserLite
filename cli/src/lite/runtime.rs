use super::*;
use std::cell::RefCell;

thread_local! {static OPTIONS:RefCell<Vec<(String,String)>>=const{RefCell::new(Vec::new())};}
pub fn launch_configured() -> bool {
    OPTIONS.with(|opts| !opts.borrow().is_empty())
}
pub fn configure(cmd: &mut Command) {
    cmd.env_remove("BROWSERLITE_SOCKS_ENV")
        .env_remove("AGENT_BROWSER_PROXY_USERNAME")
        .env_remove("AGENT_BROWSER_PROXY_PASSWORD");
    OPTIONS.with(|v| {
        cmd.envs(v.borrow().iter().cloned());
    });
}
fn release(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        "UPDATE env SET owner=NULL,active=NULL WHERE id=?1 AND owner=?2",
        params![id, std::process::id()],
    )?;
    Ok(())
}
// A dead MCP owner can leave its daemon closing the browser for a few seconds.
// Keep the slot reserved until daemon_exit or actual process termination.
pub(super) fn slot_busy(id: i64, owner: u32) -> bool {
    crate::connection::is_pid_alive(owner) || daemon_alive(id)
}
pub(super) fn daemon_pid(id: i64) -> Option<u32> {
    let pid = crate::session_files::SessionFile::Pid
        .path_in(&root().join("sessions"), &id.to_string());
    fs::read_to_string(pid)
        .ok()
        .and_then(|s| s.trim().parse::<u32>().ok())
}
fn daemon_alive(id: i64) -> bool {
    daemon_pid(id).is_some_and(crate::connection::is_pid_alive)
}
pub(super) fn launch_flags(v: &str, cfg: &Value) -> Result<Vec<String>> {
    let mut flags = vec!["--disable-extensions".to_string()];
    if v == bundle::VERSION && cfg["mode"] == "default" {
        flags.push("--fingerprint=off".to_string());
    }
    for (key, flag) in [
        ("seed", "fingerprint"),
        ("platform", "fingerprint-platform"),
        ("platformVersion", "fingerprint-platform-version"),
        ("brand", "fingerprint-brand"),
        ("brandVersion", "fingerprint-brand-version"),
        ("cores", "fingerprint-hardware-concurrency"),
        ("scale", "force-device-scale-factor"),
    ] {
        if !cfg[key].is_null() {
            let value = cfg[key]
                .as_str()
                .map_or_else(|| cfg[key].to_string(), String::from);
            if value.contains([',', '\n', '\r']) {
                return Err("invalid launch option".into());
            }
            flags.push(format!("--{flag}={value}"))
        }
    }
    if let Some((w, h)) = viewport(cfg)? {
        flags.push(format!("--window-size={w},{h}"));
    }
    Ok(flags)
}
fn launch(c: &Connection, id: i64, cfg: &Value, owner: u32) -> Result<()> {
    let dir = root();
    let v = cfg["kernel"]
        .as_str()
        .ok_or("缺少内置内核版本")?;
    let exe = dir.join(kernel_path(c, v)?);
    if !exe.exists() {
        return Err("missing kernel".into());
    }
    let flags = launch_flags(v, cfg)?;
    let download = dir.join("profiles").join(id.to_string()).join("downloads");
    fs::create_dir_all(&download)?;
    let mut opts = vec![
        ("AGENT_BROWSER_DOWNLOAD_PATH".into(), download.display().to_string()),
        ("AGENT_BROWSER_ENABLE".into(), "react-devtools".into()),
        ("BROWSERLITE_KERNEL".into(), v.to_owned()),
        ("BROWSERLITE_OWNER".into(), owner.to_string()),
        ("AGENT_BROWSER_SESSION".into(), id.to_string()),
        (
            "AGENT_BROWSER_EXECUTABLE_PATH".into(),
            exe.display().to_string(),
        ),
        (
            "AGENT_BROWSER_PROFILE".into(),
            dir.join("profiles")
                .join(id.to_string())
                .display()
                .to_string(),
        ),
        ("AGENT_BROWSER_ARGS".into(), flags.join(",")),
    ];
    opts.push(("BROWSERLITE_ENV".into(), id.to_string()));
    if c.query_row("SELECT enabled FROM recording WHERE env=?", [id], |r| {
        r.get::<_, bool>(0)
    })
    .optional()?
    .unwrap_or(cfg["capture"] == true)
    {
        fs::create_dir_all(dir.join("bodies"))?;
        opts.push(("BROWSERLITE_CAPTURE".into(), id.to_string()));
    }
    if !cfg["proxy"].is_null() {
        let address = proxy::Address::parse(cfg["proxy"].as_str().ok_or("请检查代理格式")?)?;
        opts.push(("AGENT_BROWSER_PROXY".into(), address.server()?));
        if address.needs_relay() {
            opts.push(("BROWSERLITE_SOCKS_ENV".into(), id.to_string()));
        } else if !address.user.is_empty() {
            opts.push(("AGENT_BROWSER_PROXY_USERNAME".into(), address.user));
            opts.push(("AGENT_BROWSER_PROXY_PASSWORD".into(), address.password));
        }
    }

    for (key, var) in [
        ("idleMs", "AGENT_BROWSER_IDLE_TIMEOUT_MS"),
        ("maxSessions", crate::admission::MAX_SESSIONS_ENV),
    ] {
        let n: i64 = c.query_row("SELECT value FROM settings WHERE key=?1", [key], |r| {
            r.get(0)
        })?;
        opts.push((var.into(), n.to_string()));
    }
    OPTIONS.with(|v| v.replace(opts));
    Ok(())
}
fn response(value: Value, error: bool) -> Value {
    json!({"content":[{"type":"text","text":value.to_string()}],"isError":error})
}
type Call<'a> = dyn Fn(&Value) -> std::result::Result<Value, String> + 'a;
fn invoke(c: &mut Connection, params: &Value, call: &Call<'_>) -> Result<Value> {
    invoke_inner(c, params, call, false)
}

// Keep the GUI as daemon owner. Claim a single client only after startup.
// Compare the previous PID so simultaneous first calls cannot both attach.
pub(super) fn attach_gui(c: &Connection, id: i64, owner: u32) -> Result<()> {
    let pid = std::process::id();
    let busy = "busy: owned by another client";
    let client = c.query_row("SELECT client FROM gui_session WHERE id=?", [id],
        |r| r.get::<_, Option<u32>>(0)).optional()?.ok_or(busy)?;
    if client.is_some_and(|p| p != pid && crate::connection::is_pid_alive(p)) {
        return Err(busy.into());
    }
    if !crate::connection::is_pid_alive(owner) || !crate::connection::daemon_ready(&id.to_string()) {
        return Err("环境未就绪，请稍后重试".into());
    }
    if c.execute("UPDATE gui_session SET client=?1 WHERE id=?2 AND client IS ?3
        AND EXISTS(SELECT 1 FROM env WHERE id=?2 AND owner=?4)",
        params![pid, id, client, owner])? != 1 {
        return Err(busy.into());
    }
    Ok(())
}

pub(super) fn start_gui(c: &mut Connection, id: i64) -> Result<()> {
    let params = json!({"name":"agent_browser_open",
        "arguments":{"session":id.to_string(),"url":"about:blank"}});
    let result = invoke_inner(c, &params, &crate::mcp::open_gui_environment, true)?;
    if result["isError"] == true {
        return Err("启动失败，请检查环境日志".into());
    }
    Ok(())
}

fn invoke_inner(c: &mut Connection, params: &Value, call: &Call<'_>, gui_start: bool) -> Result<Value> {
    let name = params["name"].as_str().ok_or("missing tool")?;
    let a = &params["arguments"];
    crate::mcp::check_lite_call(name, a)?;
    if name == "browserlite" {
        let data = match a["action"].as_str() {
            Some("create") => {
                let (id, report) = provision::create(c, &a["config"])?;
                Some(json!({"id":id,"network":report,"state":list(c)?}))
            }
            Some("proxy_parse") => {
                let raw = a["config"]["proxy"].as_str().ok_or("请提供代理地址")?;
                let p = proxy::Address::parse(raw)?;
                Some(json!({"protocol":p.protocol,"host":p.host,"port":p.port,
                    "user":p.user,"password":p.password,"proxy":p.encoded()?}))
            }
            Some("proxy_test") => {
                let proxy = a["config"].get("proxy").ok_or("请提供代理地址，直连请传 null")?;
                Some(proxy::test_config(proxy)?)
            }
            Some("network_refresh") => Some(provision::refresh(c, a, false)?),
            Some("fingerprint_refresh") => Some(provision::refresh(c, a, true)?),
            Some("status") => Some(monitor::resources()?),
            _ => None,
        };
        if let Some(data) = data {
            return Ok(response(data, false));
        }
    }
    // Network checks happen before the SQLite write transaction.
    let verified = if name == "browserlite" {
        provision::prepare_proxy(c, a)?
    } else {
        None
    };
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    let owners = rows(
        &tx,
        "SELECT json_object('id',id,'pid',owner) FROM env WHERE owner IS NOT NULL",
    )?;
    for owner in owners {
        let id = owner["id"].as_i64().ok_or("编号无效")?;
        let pid = owner["pid"].as_u64().ok_or("进程编号无效")? as u32;
        if !slot_busy(id, pid) {
            tx.execute(
                "UPDATE env SET owner=NULL,active=NULL WHERE id=?1 AND owner=?2",
                params![id, pid],
            )?;
        }
    }
    let id;
    let result = if name == "browserlite" {
        let data = manage(&tx, &root(), a, verified.as_ref())?;
        id = data["id"].as_i64();
        tx.commit()?;
        response(data, false)
    } else {
        // Browser tools own their "id" (React node or confirmation token).
        // Only "session" selects a profile. Never return unrelated configs on error.
        let target = match a.get("session") {
            Some(session) => json!({"session": session}),
            None => json!({}),
        };
        let (n, cfg) = select(&tx, &target)?.ok_or("环境不存在")?;
        id = Some(n);
        if a.get("extraArgs").is_some() {
            return Err("configure launch options in the environment".into());
        }
        let active: Option<String> =
            tx.query_row("SELECT active FROM env WHERE id=?", [n], |r| r.get(0))?;
        let current = active
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or(cfg);
        if let Some(other) = tx
            .query_row(
                "SELECT id FROM env WHERE owner IS NOT NULL AND id!=? LIMIT 1",
                [n],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
        {
            if gui_start {
                return Err("请先停止正在运行的环境".into());
            }
            return Err(format!("busy: 环境 {other} 正在使用，请先关闭再切换").into());
        }
        let pid = std::process::id();
        let owner: Option<u32> = tx.query_row("SELECT owner FROM env WHERE id=?", [n], |r| r.get(0))?;
        if gui_start && owner.is_some() {
            return Err("环境已运行".into());
        }
        if let Some(other) = owner.filter(|p| *p != pid) {
            attach_gui(&tx, n, other)?;
        } else if owner.is_none() {
            tx.execute("UPDATE env SET owner=?,active=cfg WHERE id=?", params![pid, n])?;
        }
        launch(&tx, n, &current, owner.unwrap_or(pid))?;
        if let Err(err) = tx.commit() {
            OPTIONS.with(|v| v.borrow_mut().clear());
            return Err(err.into());
        }
        let mut p = params.clone();
        if let Some(obj) = p["arguments"].as_object_mut() {
            obj.remove("session");
        }
        let value = if name == "browserlite_debug" {
            match debug::invoke(n, a) {
                Ok(v) => response(v, false),
                Err(e) => response(json!(e.to_string()), true),
            }
        } else {
            call(&p).unwrap_or_else(|e| response(json!(e), true))
        };
        if name == "browserlite_debug" && value["isError"] != true {
            match a["method"].as_str() {
                Some("Debugger.enable") => {
                    c.execute("INSERT OR IGNORE INTO debugging VALUES(?)", [n])?;
                }
                Some("Debugger.disable") => {
                    c.execute("DELETE FROM debugging WHERE env=?", [n])?;
                }
                _ => {}
            }
        }
        OPTIONS.with(|v| v.borrow_mut().clear());
        if gui_start && daemon_alive(n) {
            c.execute("INSERT OR REPLACE INTO gui_session(id) SELECT id FROM env WHERE id=? AND owner=?",
                params![n, std::process::id()])?;
        }
        if name == "agent_browser_open" && value["isError"] != true {
            let result = debug::invoke(n, &json!({"method":"BrowserLite.summary"}));
            let fields = result.as_ref().ok().map(|v| &v["result"]["value"]);
            if let Some(fields) = fields.filter(|v| provision::validate_fields(v).is_ok()) {
                c.execute("UPDATE exit_info SET report=json_set(report,'$.observed',json(?),'$.observedAt',datetime('now','localtime')) WHERE env=? AND EXISTS(SELECT 1 FROM env e WHERE e.id=exit_info.env AND e.active=e.cfg)",
                    params![fields.to_string(),n])?;
            }
        }
        if !name.starts_with("agent_browser_clipboard_") {
            events::tool(c, n, name, a, &value)?;
        }
        if (name == "agent_browser_close" && value["isError"] != true)
            || (value["isError"] == true
                && !crate::connection::daemon_ready(&n.to_string())
                && !daemon_alive(n))
        {
            release(c, n)?;
        }
        value
    };
    if !name.starts_with("agent_browser_clipboard_")
        && (name != "browserlite" || !matches!(
            a["action"].as_str(),
            Some("log" | "list" | "body" | "bodies" | "timeline" | "events_export" | "delete")
        ))
    {
        c.execute(
            "INSERT INTO log(id,tool,args,result) VALUES(?1,?2,?3,?4)",
            params![
                id,
                name,
                if name == "browserlite" && a["config"].get("proxy").is_some() {
                    let mut args = a.clone();
                    args["config"]["proxy"] = json!("[已隐藏]");
                    args.to_string()
                } else {
                    a.to_string()
                },
                if name == "browserlite" {
                    response(json!({"id":id,"action":a["action"]}), false).to_string()
                } else {
                    result.to_string()
                }
            ],
        )?;
    }
    Ok(result)
}
fn execute(p: &Value, call: &Call<'_>) -> Result<Value> {
    let expanded = crate::mcp::expand_lite_call(p)?;
    let p = expanded.as_ref().unwrap_or(p);
    static READY: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    if READY.get().is_none() {
        bundle::prepare()?;
        let _ = READY.set(());
    }
    let mut c = db(&root())?;
    if p["name"] == "browserlite" && p["arguments"]["action"] == "network_test" {
        let Some((id, _)) = select(&c, &p["arguments"])? else {
            return Err("环境不存在".into());
        };
        let report: Option<String> = c
            .query_row("SELECT report FROM exit_info WHERE env=?", [id], |r| {
                r.get(0)
            })
            .optional()?;
        let report: Value = report
            .map(|s| serde_json::from_str(&s))
            .transpose()?
            .unwrap_or(Value::Null);
        let owner: Option<u32> =
            c.query_row("SELECT owner FROM env WHERE id=?", [id], |r| r.get(0))?;
        let observed = if owner.is_some_and(|p| p == std::process::id() || attach_gui(&c, id, p).is_ok())
            && crate::connection::daemon_ready(&id.to_string())
        {
            let value = debug::invoke(
                id,
                &json!({"method":"Runtime.evaluate","params":{"expression":"({language:navigator.language,timezone:Intl.DateTimeFormat().resolvedOptions().timeZone})","returnByValue":true}}),
            )?;
            value["result"]["value"].clone()
        } else {
            Value::Null
        };
        return Ok(response(
            json!({"id":id,"network":report,"observed":observed}),
            false,
        ));
    }
    if p["name"] == "browserlite" && p["arguments"]["action"] == "restart" {
        let a = &p["arguments"];
        let Some((id, _)) = select(&c, a)? else {
            return Err("环境不存在".into());
        };
        let close = invoke(
            &mut c,
            &json!({"name":"agent_browser_close","arguments":{"session":id.to_string()}}),
            call,
        )?;
        if close["isError"] == true {
            return Ok(close);
        }
        return invoke(
            &mut c,
            &json!({"name":"agent_browser_open","arguments":{"session":id.to_string(),"url":a["url"].as_str().unwrap_or("about:blank")}}),
            call,
        );
    }
    if p["name"] == "browserlite" && p["arguments"]["action"] == "replay" {
        let mut out = vec![];
        let args = &p["arguments"];
        if let Some(name) = args["name"].as_str() {
            let (id, _) = select(&c, args)?.ok_or("environment not found")?;
            let data: String = c.query_row(
                "SELECT steps FROM flows WHERE env=? AND name=?",
                params![id, name],
                |r| r.get(0),
            )?;
            let steps: Vec<Value> = serde_json::from_str(&data)?;
            for step in &steps {
                let tool = step["name"].as_str().ok_or("invalid flow step")?;
                crate::mcp::check_lite_call(tool, &step["arguments"])?;
            }
            for (i, mut step) in steps.into_iter().enumerate() {
                step["arguments"]["session"] = json!(id.to_string());
                let r = invoke(&mut c, &step, call)?;
                let failed = r["isError"] == true;
                out.push(json!({"step":i+1,"result":r}));
                if failed {
                    return Ok(response(json!(out), true));
                }
            }
            return Ok(response(json!(out), false));
        }
        let (id, _) = select(&c, args)?.ok_or("environment not found")?;
        let mut selected = Vec::new();
        for seq in args["steps"].as_array().ok_or("steps required")? {
            let (name, s): (String, String) = c
                .query_row(
                    "SELECT tool,args FROM log WHERE seq=? AND id=? AND tool!='browserlite'",
                    params![seq.as_i64().ok_or("invalid step")?, id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?
                .ok_or("step is not part of this environment")?;
            let args: Value = serde_json::from_str(&s)?;
            crate::mcp::check_lite_call(&name, &args)?;
            selected.push((seq, name, args));
        }
        for (seq, name, mut a) in selected {
            a["session"] = json!(id.to_string());
            let r = invoke(&mut c, &json!({"name":name,"arguments":a}), call)?;
            let failed = r["isError"] == true;
            out.push(json!({"step":seq,"result":r}));
            if failed {
                return Ok(response(json!(out), true));
            }
        }
        return Ok(response(json!(out), false));
    }
    invoke(&mut c, p, call)
}
pub fn dispatch(p: &Value, call: impl Fn(&Value) -> std::result::Result<Value, String>) -> Value {
    execute(p, &call).unwrap_or_else(|e| response(json!({"error":e.to_string()}), true))
}
pub fn identify_client(name: &str) -> Result<()> {
    db(&root())?.execute(
        "INSERT OR REPLACE INTO client_names VALUES(?,?)",
        params![
            std::process::id(),
            name.chars().take(100).collect::<String>()
        ],
    )?;
    Ok(())
}
pub fn mark_connected() -> Result<()> {
    identify_client("")?;
    let c = db(&root())?;
    c.execute(
        "INSERT OR REPLACE INTO clients(pid) VALUES(?)",
        [std::process::id()],
    )?;
    Ok(())
}
pub fn holds_session(session: &str) -> bool {
    if env::var_os("BROWSERLITE_ENV").is_none() {
        return false;
    }
    let Ok(c) = db(&root()) else { return false };
    c.query_row("SELECT EXISTS(SELECT 1 FROM tasks WHERE env=?1 UNION ALL SELECT 1 FROM debugging WHERE env=?1 UNION ALL SELECT 1 FROM recording WHERE env=?1 AND enabled=1 UNION ALL SELECT 1 FROM env WHERE id=?1 AND json_extract(active,'$.capture')=1 AND NOT EXISTS(SELECT 1 FROM recording WHERE env=?1))",[session],|r|r.get(0)).unwrap_or(false)
}
pub fn daemon_exit(session: &str) {
    if let Ok(owner) = env::var("BROWSERLITE_OWNER") {
        if let Ok(c) = db(&root()) {
            let _ = c.execute(
                "UPDATE env SET owner=NULL,active=NULL WHERE id=? AND owner=?",
                params![session, owner],
            );
            let _ = c.execute("DELETE FROM debugging WHERE env=?", [session]);
        }
    }
}
pub fn shutdown() {
    if let Ok(c) = db(&root()) {
        let _ = c.execute("UPDATE gui_session SET client=NULL WHERE client=?", [std::process::id()]);
        let _ = c.execute("DELETE FROM client_names WHERE pid=?", [std::process::id()]);
        let _ = c.execute("DELETE FROM clients WHERE pid=?", [std::process::id()]);
        let sql = format!(
            "SELECT json(id) FROM env WHERE owner={}",
            std::process::id()
        );
        for id in rows(&c, &sql).unwrap_or_default() {
            let status = Command::new(env::current_exe().unwrap())
                .args(["--session", &id.to_string(), "close"])
                .output();
            if status.is_ok_and(|s| s.status.success()) {
                let _ = release(&c, id.as_i64().unwrap());
            }
        }
    }
}
pub fn status() -> Result<Value> {
    monitor_status(None)
}
pub fn monitor_status(selected: Option<i64>) -> Result<Value> {
    let c = db(&root())?;
    let mut v = list(&c)?;
    let mut clients = rows(
        &c,
        "SELECT json_object('pid',pid,'connected',connected,'name',name) FROM clients LEFT JOIN client_names USING(pid)",
    )?;
    clients
        .retain(|v| crate::connection::is_pid_alive(v["pid"].as_u64().unwrap_or_default() as u32));
    v["clients"] = json!(clients);
    if let Some(id) = selected {
        let sql=format!("SELECT json_object('at',datetime(at,'localtime'),'tool',tool,'bad',coalesce(json_extract(result,'$.isError'),0) OR json_extract(result,'$.error') IS NOT NULL) FROM log WHERE id={id} ORDER BY seq DESC LIMIT 200");
        v["log"] = json!(rows(&c, &sql)?);
        for e in v["environments"].as_array_mut().unwrap() {
            if e["owner"]
                .as_u64()
                .is_some_and(|pid| !slot_busy(e["id"].as_i64().unwrap_or_default(), pid as u32))
            {
                e["owner"] = Value::Null;
                e["pendingRestart"] = json!(0);
            }
        }
        return Ok(v);
    }
    let mut recent = c.prepare(
        "SELECT id,max(at) FROM log WHERE id IS NOT NULL AND tool!='browserlite' GROUP BY id",
    )?;
    let times = recent
        .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?
        .collect::<rusqlite::Result<std::collections::HashMap<_, _>>>()?;
    for e in v["environments"].as_array_mut().unwrap() {
        if let Some(at) = e["id"].as_i64().and_then(|id| times.get(&id)) {
            e["last"] = json!(at);
        }
        if e["owner"]
            .as_u64()
            .is_some_and(|pid| !slot_busy(e["id"].as_i64().unwrap_or_default(), pid as u32))
        {
            e["owner"] = Value::Null;
        }
    }
    v["log"]=json!(rows(&c,"SELECT json_object('seq',seq,'at',at,'id',id,'tool',tool,'result',json(result)) FROM log ORDER BY seq DESC LIMIT 50")?);
    v["stats"] = json!(rows(
        &c,
        "SELECT json_object('tool',tool,'count',count(*),'last',max(at)) FROM log GROUP BY tool"
    )?);
    Ok(v)
}
