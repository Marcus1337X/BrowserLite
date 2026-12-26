//! Browser-scoped, read-only exit diagnostics. Never retry via a host HTTP client.
use super::{db, root};
use crate::native::cdp::client::CdpClient;
use base64::{engine::general_purpose::STANDARD, Engine};
use serde_json::{json, Value};
use std::{env, time::Duration};
use tokio::time::timeout;

const SERVICE: &str = "https://ipwho.is/";
type Outcome<T> = std::result::Result<T, String>;
pub(super) fn endpoint() -> String {
    // The hosted acceptance fixture is confined to a numeric loopback port.
    match env::var("BROWSERLITE_TEST_PORT")
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
    {
        Some(port) => format!("http://127.0.0.1:{port}/exit-test"),
        None => SERVICE.to_owned(),
    }
}
pub(super) fn parse(data: &Value) -> Outcome<Value> {
    let string = |key: &str| data[key].as_str().unwrap_or("").trim();
    let ip = string("ip")
        .parse::<std::net::IpAddr>()
        .map_err(|_| "未取得有效出口 IP")?;
    let country = string("country_code").to_ascii_uppercase();
    let zone = data["timezone"]["id"]
        .as_str()
        .unwrap_or_else(|| string("timezone"));
    if country.len() != 2
        || !country.bytes().all(|c| c.is_ascii_uppercase())
        || zone.is_empty()
        || zone.len() > 80
        || !zone
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_/-+".contains(&c))
    {
        return Err("地区或时区无效".into());
    }
    let first = string("languages").split(',').next().unwrap_or("").trim();
    let mut inferred = format!("und-{country}")
        .parse::<icu_locale::LanguageIdentifier>()
        .map_err(|_| "无效的国家代码")?;
    icu_locale::LocaleExpander::new_extended().maximize(&mut inferred);
    let lang = if first.is_empty() {
        inferred.language.as_str()
    } else {
        first.split('-').next().unwrap_or("")
    };
    if !(2..=3).contains(&lang.len()) || !lang.bytes().all(|c| c.is_ascii_alphabetic()) {
        return Err("缺少可用的地区语言".into());
    }
    let locale = format!("{}-{country}", lang.to_ascii_lowercase());
    let region = format!(
        "{country}  {}",
        string("city").chars().take(48).collect::<String>()
    );
    Ok(json!({"ip":ip.to_string(),"language":locale,"timezone":zone,"region":region.trim()}))
}
pub(super) async fn detect(client: &CdpClient, sid: &str) -> Outcome<Value> {
    let tree = client
        .send_command_no_params("Page.getFrameTree", Some(sid))
        .await?;
    let frame = tree["frameTree"]["frame"]["id"]
        .as_str()
        .ok_or("未找到主框架")?;
    let response=client.send_command("Network.loadNetworkResource",Some(json!({
        "frameId":frame,"url":endpoint(),"options":{"disableCache":true,"includeCredentials":false}
    })),Some(sid)).await?;
    let r = &response["resource"];
    let Some(stream) = r["stream"].as_str() else {
        return Err(format!("出口检测不可用 ({})", r["httpStatusCode"]));
    };
    let payload = async {
        if r["success"] != true || r["httpStatusCode"].as_f64() != Some(200.0) {
            return Err(format!("检测服务 HTTP {}", r["httpStatusCode"]));
        }
        let mut buf = Vec::new();
        loop {
            let part = client
                .send_command(
                    "IO.read",
                    Some(json!({"handle":stream,"size":8192})),
                    Some(sid),
                )
                .await?;
            let text = part["data"].as_str().ok_or("响应为空")?;
            if part["base64Encoded"] == true {
                buf.extend(STANDARD.decode(text).map_err(|_| "响应编码错误")?)
            } else {
                buf.extend_from_slice(text.as_bytes())
            }
            if buf.len() > 32768 {
                return Err("响应过大".into());
            }
            if part["eof"] == true {
                break;
            }
            if text.is_empty() {
                return Err("响应中断".into());
            }
        }
        parse(&serde_json::from_slice(&buf).map_err(|_| "检测服务未返回有效 JSON")?)
    }
    .await;
    let _ = client
        .send_command("IO.close", Some(json!({"handle":stream})), Some(sid))
        .await;
    payload
}
pub(super) async fn apply(client: &CdpClient, sid: &str, net: &Value) -> Outcome<()> {
    let lang = net["language"].as_str().ok_or("缺少语言")?;
    client
        .send_command(
            "Emulation.setTimezoneOverride",
            Some(json!({"timezoneId":net["timezone"]})),
            Some(sid),
        )
        .await?;
    client
        .send_command(
            "Emulation.setLocaleOverride",
            Some(json!({"locale":lang.replace('-',"_")})),
            Some(sid),
        )
        .await?;
    client
        .send_command(
            "Emulation.setUserAgentOverride",
            Some(json!({"userAgent":"","acceptLanguage":lang})),
            Some(sid),
        )
        .await?;
    Ok(())
}
static EXIT: tokio::sync::Mutex<Option<Value>> = tokio::sync::Mutex::const_new(None);

pub(crate) async fn refresh(client: &CdpClient, sid: &str) -> Outcome<Value> {
    let mut cache = EXIT.lock().await;
    let mut report = timeout(Duration::from_secs(8), detect(client, sid))
        .await
        .map_err(|_| "出口检测超时")??;
    apply(client, sid, &report).await?;
    if let Some(previous) = cache.as_ref() {
        report["startedAt"] = previous["startedAt"].clone();
        report["headless"] = previous["headless"].clone();
    }
    report["checked"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
    report["provider"] = json!(endpoint());
    report["status"] = json!("语言和时区已自动匹配");
    *cache = Some(report.clone());
    Ok(report)
}

pub async fn configure(client: &CdpClient, sid: &str, headless: bool) {
    let Some(id) = env::var("BROWSERLITE_ENV")
        .ok()
        .and_then(|x| x.parse::<i64>().ok())
    else {
        return;
    };
    let mut cache = EXIT.lock().await;
    let mut report = match cache.as_ref() {
        Some(v) => v.clone(),
        None => {
            let started = chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string();
            let mut report = match timeout(Duration::from_secs(5), detect(client, sid)).await {
                Ok(Ok(v)) => v,
                Ok(Err(e)) => json!({"status":format!("检测失败 · {e}，使用系统默认值")}),
                Err(_) => json!({"status":"检测超时 · 使用系统默认值"}),
            };
            report["startedAt"] = json!(started);
            report["headless"] = json!(headless);
            report["checked"] = json!(chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string());
            report["provider"] = json!(endpoint());
            *cache = Some(report.clone());
            report
        }
    };
    if report["ip"].is_string() {
        report["status"] = match apply(client, sid, &report).await {
            Ok(()) => json!("语言和时区已自动匹配"),
            Err(e) => json!(format!("自动应用未完成 · {e}")),
        };
    }
    if let Ok(c) = db(&root()) {
        let _ = c.execute(
            "INSERT INTO exit_info(env,report) SELECT id,?2 FROM env WHERE id=?1 AND active=cfg
             ON CONFLICT(env) DO UPDATE SET report=CASE
             WHEN json_extract(exit_info.report,'$.startedAt')=json_extract(excluded.report,'$.startedAt') AND json_extract(exit_info.report,'$.checked')=json_extract(excluded.report,'$.checked')
              AND json_extract(exit_info.report,'$.ip') IS json_extract(excluded.report,'$.ip')
             THEN json_set(exit_info.report,'$.status',json_extract(excluded.report,'$.status'))
             WHEN json_type(exit_info.report,'$.observed')='object'
             THEN json_set(excluded.report,
                  '$.observed',json_remove(json_extract(exit_info.report,'$.observed'),
                     '$.language','$.languages','$.timezone'),
                  '$.observedAt',json_extract(exit_info.report,'$.observedAt'))
             ELSE excluded.report END",
            rusqlite::params![id, report.to_string()],
        );
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn automatic_language_and_zone() {
        let mut sample = json!({"ip":"2001:db8::1","country_code":"CA","languages":"en-CA,fr-CA","timezone":"America/Toronto"});
        assert_eq!(parse(&sample).unwrap()["language"], "en-CA");
        sample["languages"] = json!("fr");
        assert_eq!(parse(&sample).unwrap()["language"], "fr-CA");
        let tokyo = json!({"ip":"203.0.113.8","country_code":"JP","timezone":{"id":"Asia/Tokyo"}});
        assert_eq!(parse(&tokyo).unwrap()["language"], "ja-JP");
        sample["timezone"] = json!("bad\nzone");
        assert!(parse(&sample).is_err());
    }
}
