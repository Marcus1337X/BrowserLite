use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Value};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process::Command,
};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub fn enabled() -> bool {
    env::args_os().nth(1).is_some_and(|v| v == "--mcp")
}
pub fn root() -> PathBuf {
    env::current_exe().unwrap().with_file_name("data")
}

fn db(dir: &Path) -> Result<Connection> {
    fs::create_dir_all(dir)?;
    let c = Connection::open(dir.join("browser.db"))?;
    c.busy_timeout(std::time::Duration::from_secs(10))?;
    c.execute_batch("CREATE TABLE IF NOT EXISTS env(id INTEGER PRIMARY KEY CHECK(id BETWEEN 100000 AND 999999), cfg TEXT, selected INTEGER DEFAULT 0,owner INTEGER,active TEXT);
 CREATE UNIQUE INDEX IF NOT EXISTS selected ON env(selected) WHERE selected=1;
 CREATE TABLE IF NOT EXISTS mcp_creation(id INTEGER PRIMARY KEY);
 CREATE TRIGGER IF NOT EXISTS clear_mcp_creation AFTER DELETE ON env
 WHEN OLD.cfg IS NULL BEGIN DELETE FROM mcp_creation WHERE id=OLD.id; END;
 CREATE TRIGGER IF NOT EXISTS single_env_insert BEFORE INSERT ON env
 WHEN NEW.owner IS NOT NULL AND EXISTS(SELECT 1 FROM env WHERE owner IS NOT NULL)
 BEGIN SELECT RAISE(ABORT,'已有环境运行'); END;
 CREATE TRIGGER IF NOT EXISTS single_env_update BEFORE UPDATE OF owner ON env
 WHEN NEW.owner IS NOT NULL AND EXISTS(SELECT 1 FROM env WHERE owner IS NOT NULL AND id<>NEW.id)
 BEGIN SELECT RAISE(ABORT,'已有环境运行'); END;
 CREATE TABLE IF NOT EXISTS kernels(version TEXT PRIMARY KEY,path TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS log(seq INTEGER PRIMARY KEY,at TEXT DEFAULT CURRENT_TIMESTAMP,id INTEGER,tool TEXT,args TEXT,result TEXT);
 CREATE TABLE IF NOT EXISTS bodies(seq INTEGER PRIMARY KEY,env INTEGER,at TEXT DEFAULT CURRENT_TIMESTAMP,tab TEXT,request TEXT,kind TEXT,url TEXT,meta TEXT,file TEXT NOT NULL,bytes INTEGER DEFAULT 0,sha256 TEXT,complete INTEGER DEFAULT 0,error TEXT DEFAULT 'capture pending or interrupted');
 CREATE INDEX IF NOT EXISTS body_env ON bodies(env,seq);
 CREATE TABLE IF NOT EXISTS exit_info(env INTEGER PRIMARY KEY,report TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS client_names(pid INTEGER PRIMARY KEY,name TEXT NOT NULL);
 CREATE TABLE IF NOT EXISTS clients(pid INTEGER PRIMARY KEY,connected TEXT DEFAULT CURRENT_TIMESTAMP);
 CREATE TABLE IF NOT EXISTS debugging(env INTEGER PRIMARY KEY);
 CREATE TABLE IF NOT EXISTS settings(key TEXT PRIMARY KEY,value INTEGER);
 INSERT OR IGNORE INTO settings VALUES ('maxSessions',1),('idleMs',300000),('pageSize',50),('previewBytes',65536),('warningBytes',268435456);")?;
    c.execute(
        "UPDATE settings SET value=1 WHERE key='maxSessions' AND value!=1",
        [],
    )?;
    c.execute_batch(events::SCHEMA)?;
    Ok(c)
}

pub fn schema() -> Value {
    json!({"name":"browserlite","description":"Manage persistent environments. Create an environment before first use. Up to 10 environments. Each launch detects exit IP using the browser network and sets language and time zone automatically. network_test returns the latest report and current page observations; use network_refresh for a fresh lookup. Pass a six-digit id as session to browser tools. Bundled Chromium is ready. create(config) collects before publishing, defaults to a numbered name and random seed, requires the browser slot. proxy_parse returns parsed config.proxy including credentials. proxy_test checks config.proxy without saving (null for direct). seed_generate returns a new seed without saving. network_refresh rechecks the exit. fingerprint_refresh collects and saves observations. status returns resources, clients and running environment without GUI control. restart reopens the selected environment at url or about:blank. copy/edit merge config. export returns config for import. log and replay are scoped to the selected environment. Only one environment may run at once. settings accepts positive integers. Enable config.capture before launching. bodies lists captured requests and responses by url and after cursor. body reads base64 by seq, offset and limit. timeline and events_export filter config.task/session/tab/event/request/method/status/resource/regex/from/to. task_start, flow_save and replay accept name.","inputSchema":{"type":"object","required":["action"],"properties":{
 "action":{"enum":["list","restart","create","copy","edit","delete","default","regenerate","import","export","kernel_import","kernel_remove","network_test","proxy_parse","proxy_test","seed_generate","network_refresh","fingerprint_refresh","status","log","settings","replay","bodies","body","timeline","events_export","flow_save","flows","task_start","task_stop","record_start","record_stop","clear_records","body_export"]},
 "id":{"type":"integer","minimum":100000,"maximum":999999},"config":{"type":"object","description":"name,group,tags,notes,kernel,mode(default/random/custom),seed,platform,platformVersion,brand,brandVersion,cores,width,height,scale,proxy"},
 "name":{"type":"string"},"seq":{"type":"integer"},"offset":{"type":"integer","minimum":0},"limit":{"type":"integer","minimum":1},"url":{"type":"string"},"path":{"type":"string"},"version":{"type":"string"},"after":{"type":"integer"},"steps":{"type":"array","items":{"type":"integer"}}}}})
}
fn rows(c: &Connection, sql: &str) -> Result<Vec<Value>> {
    let mut q = c.prepare(sql)?;
    let data = q.query_map([], |r| r.get::<_, String>(0))?;
    data.map(|s| Ok(serde_json::from_str(&s?)?)).collect()
}
fn list(c: &Connection) -> Result<Value> {
    Ok(
        json!({"environments":rows(c,"SELECT json_object('id',id,'config',json(cfg),'network',json((SELECT report FROM exit_info WHERE env=id)),'default',selected,'owner',owner,'pendingRestart',active IS NOT NULL AND active<>cfg) FROM env WHERE cfg IS NOT NULL ORDER BY id")?,
 "kernels":rows(c,"SELECT json_quote(version) FROM kernels ORDER BY version")?,
 "settings":rows(c,"SELECT json_group_object(key,value) FROM settings")?[0]}),
    )
}
fn select(c: &Connection, a: &Value) -> Result<Option<(i64, Value)>> {
    let id = a.get("id").or(a.get("session")).map(|v| {
        v.as_str()
            .map_or_else(|| v.to_string(), String::from)
            .parse::<i64>()
            .unwrap_or(-1)
    });
    let row=c.query_row("SELECT id,cfg FROM env WHERE cfg IS NOT NULL AND (id=?1 OR (?1 IS NULL AND selected=1))",[id],|r|Ok((r.get::<_,i64>(0)?,r.get::<_,String>(1)?))).optional()?;
    row.map(|(id, s)| Ok((id, serde_json::from_str(&s)?)))
        .transpose()
}
fn number() -> u32 {
    u32::from_le_bytes(uuid::Uuid::new_v4().as_bytes()[..4].try_into().unwrap())
}
fn register(c: &Connection, cfg: &Value, requested: Option<i64>) -> Result<i64> {
    if c.query_row("SELECT count(*) FROM env WHERE cfg IS NOT NULL", [], |r| {
        r.get::<_, usize>(0)
    })? >= 10
    {
        return Err("最多 10 个环境".into());
    }
    if c.query_row("SELECT count(*) FROM env", [], |r| r.get::<_, usize>(0))? >= 900000 {
        return Err("ID space exhausted".into());
    }
    loop {
        let id = requested.unwrap_or_else(|| i64::from(100000 + number() % 900000));
        if c.execute("INSERT OR IGNORE INTO env(id,cfg,selected) VALUES(?1,?2,NOT EXISTS(SELECT 1 FROM env WHERE selected=1))",params![id,cfg.to_string()])?==1{return Ok(id)}
        if requested.is_some() {
            return Err("编号已占用，请重新添加".into());
        }
    }
}
fn kernel(c: &Connection, dir: &Path, a: &Value, remove: bool) -> Result<Value> {
    let v = a["version"].as_str().ok_or("version required")?;
    if !v
        .split('.')
        .all(|p| !p.is_empty() && p.bytes().all(|x| x.is_ascii_digit()))
    {
        return Err("invalid version".into());
    }
    let base = dir.join("kernels");
    let dest = base.join(v);
    if remove {
        if v == bundle::VERSION {
            return Err("内置内核不可移除".into());
        }
        if c.query_row("SELECT EXISTS(SELECT 1 FROM env WHERE json_extract(cfg,'$.kernel')=?1 OR json_extract(active,'$.kernel')=?1)",[v],|r|r.get::<_,bool>(0))?{return Err("kernel in use".into())}
        if c.execute("DELETE FROM kernels WHERE version=?1", [v])? == 0 {
            return Err("unknown kernel".into());
        }
        fs::remove_dir_all(dest)?;
    } else {
        let file = fs::File::open(a["path"].as_str().ok_or("path required")?)?;
        install_kernel(c, dir, v, file)?;
    }
    list(c)
}
fn install_kernel(
    c: &Connection,
    dir: &Path,
    v: &str,
    file: impl std::io::Read + std::io::Seek,
) -> Result<()> {
    let base = dir.join("kernels");
    let dest = base.join(v);
    fs::create_dir_all(&base)?;
    let tmp = tempfile::tempdir_in(&base)?;
    let mut zip = zip::ZipArchive::new(file)?;
    let mut chrome = None;
    for i in 0..zip.len() {
        let item = zip.by_index(i)?;
        let p = item.enclosed_name().ok_or("unsafe zip path")?;
        if item.is_symlink() {
            return Err("zip links refused".into());
        }
        if p.ends_with("chrome.exe") {
            chrome = Some(p.to_path_buf());
        }
    }
    let exe = chrome.ok_or("chrome.exe missing")?;
    zip.extract(tmp.path())?;
    let bin = tmp.path().join(&exe);
    use std::io::{Read, Seek, SeekFrom};
    let mut f = fs::File::open(&bin)?;
    let mut header = [0; 64];
    f.read_exact(&mut header)?;
    f.seek(SeekFrom::Start(
        u32::from_le_bytes(header[60..].try_into()?) as u64,
    ))?;
    let mut pe = [0; 6];
    f.read_exact(&mut pe)?;
    if &header[..2] != b"MZ"
        || pe != *b"PE\0\0\x64\x86"
        || !bin.with_file_name("chrome.dll").exists()
    {
        return Err("expected Windows x64 Chromium".into());
    }
    drop(f);
    c.execute(
        "INSERT INTO kernels VALUES(?1,?2)",
        params![
            v,
            Path::new("kernels")
                .join(v)
                .join(exe)
                .to_str()
                .ok_or("invalid path")?
        ],
    )?;
    fs::rename(tmp.path(), dest)?;
    Ok(())
}
fn clear_observations(c: &Connection, id: i64) -> Result<()> {
    c.execute(
        "UPDATE exit_info SET report=json_remove(report,'$.observed','$.observedAt') WHERE env=?",
        [id],
    )?;
    Ok(())
}
fn check_patch(patch: &serde_json::Map<String, Value>) -> Result<()> {
    if ["plugin", "plugins", "extension", "extensions"]
        .iter()
        .any(|k| patch.contains_key(*k))
    {
        return Err("不支持插件或浏览器扩展".into());
    }
    if ["language", "timezone", "locale", "region"]
        .iter()
        .any(|k| patch.contains_key(*k))
    {
        return Err("地区、语言和时区由出口 IP 自动确定，不支持手动指定".into());
    }
    Ok(())
}
fn fresh_seed(c: &Connection) -> Result<u32> {
    loop {
        let seed = number().max(1);
        if !c.query_row(
            "SELECT EXISTS(SELECT 1 FROM env WHERE json_extract(cfg,'$.seed')=?1 OR json_extract(active,'$.seed')=?1)",
            [seed],
            |r| r.get::<_, bool>(0),
        )? {
            return Ok(seed);
        }
    }
}
fn validate_config(c: &Connection, cfg: &mut Value) -> Result<()> {
    viewport(cfg)?;
    match cfg["mode"].as_str() {
        Some("random") if cfg["seed"].is_null() => cfg["seed"] = json!(fresh_seed(c)?),
        Some("default") => cfg["seed"] = Value::Null,
        Some("custom" | "random")
            if cfg["seed"]
                .as_u64()
                .is_some_and(|n| n > 0 && n <= u32::MAX.into()) => {}
        _ => return Err("invalid mode or seed".into()),
    }
    kernel_path(c, cfg["kernel"].as_str().ok_or("内核版本无效")?)?;
    Ok(())
}
fn viewport(cfg: &Value) -> Result<Option<(u32, u32)>> {
    if cfg["width"].is_null() && cfg["height"].is_null() {
        return Ok(None);
    }
    let dimension = |v: &Value| {
        v.as_u64()
            .and_then(|n| u32::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or("视口宽度和高度须同时设置为正整数")
    };
    Ok(Some((dimension(&cfg["width"])?, dimension(&cfg["height"])?)))
}
fn manage(c: &Connection, dir: &Path, a: &Value) -> Result<Value> {
    let op = a["action"].as_str().ok_or("action required")?;
    match op {
        "list" => return list(c),
        "log" => {
            let (id, _) = select(c, a)?.ok_or("environment not found")?;
            return Ok(json!(rows(c,&format!("SELECT json_object('seq',seq,'at',at,'id',id,'tool',tool,'args',json(CASE WHEN tool='browserlite' THEN json_remove(args,'$.config.proxy') ELSE args END),'result',CASE WHEN tool='browserlite' THEN json_object('isError',json_extract(result,'$.isError')) ELSE json(result) END) FROM log WHERE id={id} AND seq>{} ORDER BY seq LIMIT (SELECT value FROM settings WHERE key='pageSize')",a["after"].as_u64().unwrap_or(0)))?));
        }
        "kernel_import" | "kernel_remove" => return kernel(c, dir, a, op == "kernel_remove"),
        "settings" => {
            for (k, v) in a["config"].as_object().ok_or("config required")? {
                if k == "maxSessions" && *v != 1 {
                    return Err("同时只允许使用一个环境".into());
                }
                let val = v
                    .as_i64()
                    .filter(|x| *x > 0)
                    .ok_or("positive integer required")?;
                if c.execute("UPDATE settings SET value=?1 WHERE key=?2", params![val, k])? != 1 {
                    return Err("unknown setting".into());
                }
            }
            return list(c);
        }
        _ => {}
    }
    let (mut id, mut cfg) = if op == "import" {
        (
            0,
            json!({"mode":"default","name":"BrowserLite","kernel":bundle::VERSION}),
        )
    } else if let Some(pair) = select(c, a)? {
        pair
    } else {
        return list(c);
    };
    match op {
        "timeline" | "events_export" | "flow_save" | "flows" | "task_start" | "task_stop"
        | "record_start" | "record_stop" | "clear_records" | "body_export" => {
            return events::manage(c, dir, id, a)
        }
        "bodies" | "body" => return capture::query(c, dir, id, a),
        "export" => return Ok(cfg),
        "default" => {
            c.execute("UPDATE env SET selected=0 WHERE selected=1", [])?;
            c.execute("UPDATE env SET selected=1 WHERE id=?1", [id])?;
        }
        "delete" => {
            if c.execute(
                "UPDATE env SET cfg=NULL,selected=0 WHERE id=?1 AND owner IS NULL",
                [id],
            )? != 1
            {
                return Err("close environment first".into());
            }
            c.execute("UPDATE env SET selected=1 WHERE id=(SELECT min(id) FROM env WHERE cfg IS NOT NULL) AND NOT EXISTS(SELECT 1 FROM env WHERE selected=1)",[])?;
            c.execute("DELETE FROM exit_info WHERE env=?", [id])?;
            let path = dir.join("profiles").join(id.to_string());
            if path.exists() {
                fs::remove_dir_all(path)?
            }
        }
        "import" | "copy" | "edit" | "regenerate" => {
            let previous = cfg.clone();
            if let Some(config) = a.get("config") {
                let mut patch = config.as_object().ok_or("配置格式无效")?.clone();
                check_patch(&patch)?;
                if patch.contains_key("width") != patch.contains_key("height") {
                    return Err("请同时设置视口宽度和高度".into());
                }
                if let Some(value) = patch.get_mut("name") {
                    let name = value.as_str().map(str::trim).filter(|s| !s.is_empty())
                        .ok_or("请填写环境名称")?;
                    *value = json!(name);
                }
                if op == "edit" && cfg["mode"] == "default" && !patch.contains_key("mode")
                    && patch.get("seed").is_some_and(|v| !v.is_null())
                {
                    patch.insert("mode".into(), json!("random"));
                }
                if op == "edit" && patch.get("proxy").is_some_and(|p| p != &cfg["proxy"]) {
                    c.execute("DELETE FROM exit_info WHERE env=?", [id])?;
                }
                cfg.as_object_mut().unwrap().extend(patch)
            }
            if op == "regenerate" || (op == "copy" && cfg["mode"] == "random") {
                cfg["mode"] = json!("random");
                cfg["seed"] = json!(fresh_seed(c)?);
            }
            validate_config(c, &mut cfg)?;
            if id == 0 || op == "copy" {
                id = register(c, &cfg, None)?
            } else {
                if op == "regenerate"
                    || a["config"].as_object().is_some_and(|patch| {
                        patch.keys().any(|key| {
                            if cfg[key] == previous[key] {
                                return false;
                            }
                            !matches!(
                                key.as_str(),
                                "name" | "notes" | "tags" | "group" | "capture"
                            )
                        })
                    })
                {
                    clear_observations(c, id)?;
                }
                let metadata_only = op == "edit" && a["config"].as_object().is_some_and(|patch| {
                    patch.keys().all(|k| matches!(k.as_str(), "name" | "notes" | "tags" | "group"))
                });
                c.execute(
                    "UPDATE env SET active=CASE WHEN ?3 AND active=cfg THEN ?1 ELSE active END,cfg=?1 WHERE id=?2",
                    params![cfg.to_string(), id, metadata_only],
                )?;
            }
        }
        _ => return Err("unknown action".into()),
    }
    Ok(json!({"id":id,"state":list(c)?}))
}
fn kernel_path(c: &Connection, v: &str) -> Result<String> {
    Ok(
        c.query_row("SELECT path FROM kernels WHERE version=?1", [v], |r| {
            r.get(0)
        })?,
    )
}
pub mod bundle;
pub mod capture;
pub mod debug;
mod events;
pub mod locale;
mod monitor;
mod provision;
mod proxy;
mod runtime;
pub use monitor::gui;
pub use runtime::*;

#[test]
fn environments_exclude_plugins_and_extensions() {
    for key in ["plugin", "plugins", "extension", "extensions"] {
        let patch = json!({(key): ["unused"]});
        assert!(check_patch(patch.as_object().unwrap()).is_err());
    }
    let flags = runtime::launch_flags(bundle::VERSION, &json!({})).unwrap();
    assert!(flags.iter().any(|s| s == "--disable-extensions"));
}

#[test]
fn viewport_uses_paired_environment_dimensions() {
    assert_eq!(viewport(&json!({})).unwrap(), None);
    assert_eq!(viewport(&json!({"width":null,"height":null})).unwrap(), None);
    let cfg = json!({"width":1280,"height":720});
    assert!(runtime::launch_flags(bundle::VERSION, &cfg)
        .unwrap()
        .iter()
        .any(|arg| arg == "--window-size=1280,720"));
    for cfg in [json!({"width":720}), json!({"width":0,"height":720})] {
        assert!(viewport(&cfg).is_err());
    }
}

#[test]
fn multiple_profiles_share_one_browser_slot() {
    let dir = tempfile::tempdir().unwrap();
    let c = db(dir.path()).unwrap();
    for id in 100001..=100010 {
        register(&c, &json!({"name":"test"}), Some(id)).unwrap();
    }
    assert!(register(&c, &json!({}), None).is_err());
    c.execute("UPDATE env SET owner=1 WHERE id=100001", []).unwrap();
    for owner in [1, 2] {
        assert!(c
            .execute("UPDATE env SET owner=? WHERE id=100002", [owner])
            .is_err());
    }
    assert!(c
        .execute("INSERT OR IGNORE INTO env(id,owner) VALUES(100011,2)", [])
        .is_err());
    c.execute("UPDATE env SET owner=NULL WHERE id=100001", []).unwrap();
    c.execute("UPDATE env SET owner=2 WHERE id=100002", []).unwrap();
}
