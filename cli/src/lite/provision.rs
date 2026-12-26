//! Collect a newly created environment before it is visible to clients.
use super::*;
use crate::native::{
    browser::{BrowserManager, WaitUntil},
    cdp::chrome::LaunchOptions,
};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
    time::timeout,
};

// A NULL configuration is invisible to list/select, but its owner reserves the
// same single browser slot checked by MCP. No write lock spans browser startup.
struct Slot(i64);
impl Slot {
    fn reserve(c: &mut Connection, creating: bool) -> Result<Self> {
        Self::try_reserve(c, creating)?.ok_or_else(|| "已有环境运行，请先关闭".into())
    }

    fn try_reserve(c: &mut Connection, creating: bool) -> Result<Option<Self>> {
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for entry in rows(
            &tx,
            "SELECT json_object('id',id,'pid',owner) FROM env WHERE owner IS NOT NULL",
        )? {
            if runtime::slot_busy(
                entry["id"].as_i64().ok_or("编号无效")?,
                entry["pid"].as_u64().unwrap_or_default() as u32,
            ) {
                return Ok(None);
            }
            tx.execute(
                "UPDATE env SET owner=NULL,active=NULL WHERE id=?",
                [entry["id"].as_i64()],
            )?;
        }
        if creating && tx.query_row("SELECT count(*) FROM env WHERE cfg IS NOT NULL", [], |r| {
            r.get::<_, usize>(0)
        })? >= 10
        {
            return Err("最多 10 个环境".into());
        }
        if tx.query_row("SELECT count(*) FROM env", [], |r| r.get::<_, usize>(0))? >= 900000 {
            return Err("ID space exhausted".into());
        }
        let id = loop {
            let candidate = i64::from(100000 + number() % 900000);
            if !tx.query_row("SELECT EXISTS(SELECT 1 FROM env WHERE id=?)", [candidate], |r| r.get::<_, bool>(0))? {
                break candidate;
            }
        };
        if tx.execute(
            "INSERT OR IGNORE INTO env(id,owner) VALUES(?,?)",
            params![id, std::process::id()],
        )? != 1
        {
            return Err("编号已占用，请重新添加".into());
        }
        // Only an unpublished MCP creation gets a progress indicator. A
        // fingerprint refresh also reserves a slot but never sets this marker.
        tx.execute("DELETE FROM mcp_creation", [])?;
        if creating && super::enabled() {
            tx.execute("INSERT INTO mcp_creation(id) VALUES(?)", [id])?;
        }
        tx.commit()?;
        Ok(Some(Self(id)))
    }
    pub(super) fn release(&self, c: &Connection) -> Result<()> {
        if c.execute(
            "DELETE FROM env WHERE id=? AND cfg IS NULL AND owner=?",
            params![self.0, std::process::id()],
        )? != 1
        {
            return Err("采集已中断，请重试".into());
        }
        Ok(())
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        // On success the row now has a configuration and cannot match.
        if let Ok(c) = db(&root()) {
            let _ = self.release(&c);
        }
    }
}

fn next_name(c: &Connection) -> Result<String> {
    let names = rows(
        c,
        "SELECT json_quote(json_extract(cfg,'$.name')) FROM env WHERE cfg IS NOT NULL",
    )?;
    let mut n = 1;
    let name = loop {
        let candidate = format!("环境 {n:02}");
        if !names.iter().any(|v| v.as_str() == Some(candidate.as_str())) {
            break candidate;
        }
        n += 1;
    };
    Ok(name)
}

pub(super) fn create(c: &mut Connection, config: &Value) -> Result<(i64, Value)> {
    let mut cfg = json!({"kernel":bundle::VERSION,"mode":"random"});
    if !config.is_null() {
        let patch = config.as_object().ok_or("配置格式无效")?;
        check_patch(patch)?;
        cfg.as_object_mut().unwrap().extend(patch.clone());
    }
    validate_config(c, &mut cfg)?;
    let slot = Slot::reserve(c, true)?;
    let name = match &cfg["name"] {
        Value::Null => next_name(c)?,
        Value::String(s) if !s.trim().is_empty() => s.trim().to_owned(),
        _ => return Err("请填写环境名称".into()),
    };
    cfg["name"] = json!(name);
    if let Some(raw) = cfg["proxy"].as_str() {
        let p = proxy::Address::parse(raw)?;
        cfg["proxy"] = json!(p.encoded()?);
    }
    let report = collect(c, &cfg, None)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    slot.release(&tx)?;
    kernel_path(&tx, cfg["kernel"].as_str().ok_or("内核版本无效")?)?;
    let id = register(&tx, &cfg, Some(slot.0))?;
    proxy::save_report(&tx, id, &report)?;
    tx.commit()?;
    Ok((id, report))
}

fn owner(c: &Connection, id: i64) -> Result<Option<u32>> {
    let (pid, pending): (Option<u32>, bool) = c.query_row(
        "SELECT owner,active IS NOT NULL AND active<>cfg FROM env WHERE id=? AND cfg IS NOT NULL",
        [id],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    let live = pid.filter(|p| runtime::slot_busy(id, *p));
    if let Some(p) = live {
        if p != std::process::id() {
            return Err("环境正在由其他客户端使用".into());
        }
        if pending {
            return Err("配置已变更，请重启环境后刷新".into());
        }
        if !crate::connection::daemon_ready(&id.to_string()) {
            return Err("环境尚未就绪".into());
        }
    }
    Ok(live)
}

pub(super) fn refresh(c: &mut Connection, args: &Value, fingerprint: bool) -> Result<Value> {
    let (id, cfg) = select(c, args)?.ok_or("环境不存在")?;
    let running = owner(c, id)?;
    let mut slot = None;
    let report = match (fingerprint, running.is_some()) {
        (false, true) => debug::refresh_exit(id)?,
        (false, false) => proxy::test_config(&cfg["proxy"])?,
        (true, true) => {
            let result = debug::invoke(id, &json!({"method":"BrowserLite.summary"}))?;
            let fields = &result["result"]["value"];
            validate_fields(fields)?;
            let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            json!({"observed":fields,"observedAt":now})
        }
        (true, false) => {
            // A temporary probe also needs exclusive access, even at ten profiles.
            slot = Some(Slot::reserve(c, false)?);
            collect(c, &cfg, None)?
        }
    };
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    if let Some(slot) = &slot {
        slot.release(&tx)?;
    }
    let (_, current) = select(&tx, &json!({"id":id}))?.ok_or("环境已删除")?;
    if current != cfg || owner(&tx, id)? != running {
        return Err("环境已变更，请重试".into());
    }
    if fingerprint && report["ip"].is_null() {
        tx.execute(
            "INSERT INTO exit_info(env,report) VALUES(?1,?2)
             ON CONFLICT(env) DO UPDATE SET report=json_set(exit_info.report,
               '$.observed',json_extract(excluded.report,'$.observed'),
               '$.observedAt',json_extract(excluded.report,'$.observedAt'))",
            params![id, report.to_string()],
        )?;
    } else {
        proxy::save_report(&tx, id, &report)?;
    }
    let saved: String = tx.query_row("SELECT report FROM exit_info WHERE env=?", [id], |r| {
        r.get(0)
    })?;
    let network: Value = serde_json::from_str(&saved)?;
    tx.commit()?;
    Ok(json!({"id":id,"network":network}))
}

pub(super) struct ProxyEdit {
    id: i64,
    previous: Value,
    next: Value,
}

impl ProxyEdit {
    pub(super) fn checked_config(&self, id: i64, current: &Value) -> Result<Value> {
        if id != self.id || current != &self.previous {
            return Err("采集期间环境已变更，请重试".into());
        }
        Ok(self.next.clone())
    }
}

pub(super) struct VerifiedProxy {
    pub(super) edit: Option<ProxyEdit>,
    report: Value,
    slot: Option<Slot>,
}

impl VerifiedProxy {
    pub(super) fn commit(&self, c: &Connection, id: i64) -> Result<()> {
        if let Some(slot) = &self.slot {
            slot.release(c)?;
        } else if self.edit.is_some() {
            // A running browser cannot adopt the new route until restart.
            // Retain only observations independent of the previous exit.
            c.execute(
                "UPDATE exit_info SET report=json_remove(report,
                    '$.observed.language','$.observed.languages','$.observed.timezone')
                 WHERE env=?",
                [id],
            )?;
        }
        proxy::save_report(c, id, &self.report)
    }
}

// GUI and MCP share the same candidate configuration. Do not hold the write
// transaction during network I/O or start a second browser when the slot is busy.
pub(super) fn prepare_proxy(c: &mut Connection, a: &Value) -> Result<Option<VerifiedProxy>> {
    let Some(mut report) = proxy::preflight(a)? else {
        return Ok(None);
    };
    let mut slot = None;
    let mut edit = None;
    if a["action"] == "edit" {
        let (id, previous) = select(c, a)?.ok_or("所选环境已不存在")?;
        let next = merged_config(c, previous.clone(), a)?;
        slot = Slot::try_reserve(c, false)?;
        if slot.is_some() {
            report = collect(c, &next, Some(report))?;
        }
        edit = Some(ProxyEdit { id, previous, next });
    }
    Ok(Some(VerifiedProxy { edit, report, slot }))
}

fn collect(c: &Connection, cfg: &Value, checked: Option<Value>) -> Result<Value> {
    let version = cfg["kernel"].as_str().ok_or("内核版本无效")?;
    let exe = root().join(kernel_path(c, version)?);
    let proxy = match cfg.get("proxy") {
        None | Some(Value::Null) => None,
        Some(Value::String(raw)) => Some(proxy::Address::parse(raw)?),
        _ => return Err("请检查代理格式".into()),
    };
    // HTTP auth still uses the existing preflight. Authenticated SOCKS5
    // can now verify the actual temporary browser's route before publishing.
    let socks = proxy.as_ref().filter(|p| p.needs_relay());
    let verified = if socks.is_some() {
        None
    } else if checked.is_some() {
        checked
    } else {
        proxy.as_ref().map(proxy::Address::test).transpose()?
    };
    let options = LaunchOptions {
        executable_path: Some(exe.to_string_lossy().into_owned()),
        args: runtime::launch_flags(version, cfg)?,
        proxy: proxy.as_ref().map(proxy::Address::server).transpose()?,
        ..Default::default()
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut options = options;
        let mut relay = None;
        if let Some(address) = socks {
            let bridge = socks::start(address).await?;
            options.proxy = Some(bridge.url.clone());
            relay = Some(bridge);
        }
        let mut browser = BrowserManager::launch(options, None)
            .await
            .map_err(|_| "内核启动失败，请重试")?;
        let result = timeout(
            Duration::from_secs(18),
            observe(&mut browser, verified, relay.is_some()),
        )
        .await;
        if !matches!(
            timeout(Duration::from_secs(8), browser.close()).await,
            Ok(Ok(()))
        ) {
            browser
                .kill_and_reap()
                .await
                .map_err(|_| "内核未能退出，请重试")?;
        }
        result.map_err(|_| "指纹采集超时，请重试")?
    })
}

async fn observe(
    browser: &mut BrowserManager,
    verified: Option<Value>,
    require_exit: bool,
) -> Result<Value> {
    let sid = browser.active_session_id()?;
    let mut report = match verified {
        Some(data) => data,
        None => timeout(Duration::from_secs(5), locale::detect(&browser.client, sid))
            .await
            .ok()
            .and_then(|v| v.ok())
            .unwrap_or_else(|| json!({"status":"出口检测失败，启动时重试"})),
    };
    if require_exit && !report["ip"].is_string() {
        return Err("SOCKS5 浏览器出口检测失败，请检查代理".into());
    }
    if report["ip"].is_string() {
        locale::apply(&browser.client, sid, &report)
            .await
            .map_err(|_| "地区应用失败，请重试")?;
    }
    // about:blank does not expose secure-context APIs such as deviceMemory.
    // Serve only a fixed, empty document on an ephemeral loopback port.
    let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
    let url = format!("http://{}/", listener.local_addr()?);
    let serve = tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = [0; 4096];
            if let Ok(Ok(1..)) = timeout(Duration::from_secs(1), socket.read(&mut buf)).await {
                let _=socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Type: text/html\r\nCache-Control: no-store\r\nConnection: close\r\nContent-Length: 15\r\n\r\n<!doctype html>").await;
            }
        }
    });
    let nav = browser
        .navigate(&url, WaitUntil::DomContentLoaded, 5000)
        .await;
    serve.abort();
    nav.map_err(|_| "采集页加载失败，请重试")?;
    let result = debug::run(
        &browser.client,
        browser.active_session_id()?,
        &json!({"method":"BrowserLite.summary"}),
    )
    .await
    .map_err(|_| "指纹采集失败，请重试")?;
    let fields = &result["result"]["value"];
    validate_fields(fields)?;
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    report["provider"] = json!(locale::endpoint());
    report["checked"] = json!(now);
    report["observedAt"] = json!(now);
    report["observed"] = fields.clone();
    Ok(report)
}

pub(super) fn validate_fields(fields: &Value) -> Result<()> {
    if !fields["cores"].is_number()
        || !fields["memory"].is_number()
        || !fields["userAgent"].is_string()
        || !fields["screen"].is_string()
    {
        return Err("未取得完整系统和硬件信息，请重试".into());
    }
    Ok(())
}
