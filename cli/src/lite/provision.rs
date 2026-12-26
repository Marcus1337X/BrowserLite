//! Collect a newly created desktop environment before it is visible to clients.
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
pub(super) struct Slot(i64);
impl Slot {
    pub(super) fn reserve(c: &mut Connection, id: i64) -> Result<Self> {
        let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for entry in rows(
            &tx,
            "SELECT json_object('id',id,'pid',owner) FROM env WHERE owner IS NOT NULL",
        )? {
            if runtime::slot_busy(
                entry["id"].as_i64().ok_or("编号无效")?,
                entry["pid"].as_u64().unwrap_or_default() as u32,
            ) {
                return Err(format!("环境 {} 正在使用，请先关闭", entry["id"]).into());
            }
            tx.execute(
                "UPDATE env SET owner=NULL,active=NULL WHERE id=?",
                [entry["id"].as_i64()],
            )?;
        }
        if tx.query_row("SELECT count(*) FROM env WHERE cfg IS NOT NULL", [], |r| {
            r.get::<_, usize>(0)
        })? >= 10
        {
            return Err("最多 10 个环境".into());
        }
        if tx.execute(
            "INSERT OR IGNORE INTO env(id,owner) VALUES(?,?)",
            params![id, std::process::id()],
        )? != 1
        {
            return Err("编号已占用，请重新添加".into());
        }
        tx.commit()?;
        Ok(Self(id))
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

pub(super) fn collect(c: &Connection, cfg: &Value) -> Result<Value> {
    let exe = root().join(kernel_path(c, bundle::VERSION)?);
    let options = LaunchOptions {
        executable_path: Some(exe.to_string_lossy().into_owned()),
        args: runtime::launch_flags(bundle::VERSION, cfg)?,
        ..Default::default()
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let mut browser = BrowserManager::launch(options, None)
            .await
            .map_err(|_| "内核启动失败，请重试")?;
        let result = timeout(Duration::from_secs(18), observe(&mut browser)).await;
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

async fn observe(browser: &mut BrowserManager) -> Result<Value> {
    let sid = browser.active_session_id()?;
    let mut report =
        match timeout(Duration::from_secs(5), locale::detect(&browser.client, sid)).await {
            Ok(Ok(data)) => {
                locale::apply(&browser.client, sid, &data)
                    .await
                    .map_err(|_| "地区应用失败，请重试")?;
                data
            }
            _ => json!({"status":"出口检测失败，启动时重试"}),
        };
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
    if !fields["cores"].is_number()
        || !fields["memory"].is_number()
        || !fields["userAgent"].is_string()
        || !fields["screen"].is_string()
    {
        return Err("未取得完整系统和硬件信息，请重试".into());
    }
    let now = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
    report["provider"] = json!(locale::endpoint());
    report["checked"] = json!(now);
    report["observedAt"] = json!(now);
    report["observed"] = fields.clone();
    Ok(report)
}
