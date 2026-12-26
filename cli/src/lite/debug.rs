use super::*;
use crate::native::cdp::client::CdpClient;
use std::{io::Write, sync::atomic::Ordering};

const METHODS: &[&str] = &[
    "DOM.enable",
    "DOM.getDocument",
    "DOM.querySelector",
    "DOM.querySelectorAll",
    "DOM.describeNode",
    "DOM.getOuterHTML",
    "DOM.setOuterHTML",
    "DOM.setAttributeValue",
    "DOM.removeAttribute",
    "DOM.resolveNode",
    "DOM.getBoxModel",
    "CSS.enable",
    "CSS.getComputedStyleForNode",
    "CSS.getMatchedStylesForNode",
    "CSS.setStyleTexts",
    "CSS.getStyleSheetText",
    "CSS.setStyleSheetText",
    "CSS.createStyleSheet",
    "CSS.addRule",
    "Runtime.enable",
    "Runtime.evaluate",
    "Runtime.getProperties",
    "Runtime.releaseObject",
    "Log.enable",
    "Debugger.enable",
    "Debugger.disable",
    "Debugger.getScriptSource",
    "Debugger.setBreakpointByUrl",
    "Debugger.setBreakpoint",
    "Debugger.setPauseOnExceptions",
    "Debugger.removeBreakpoint",
    "Debugger.pause",
    "Debugger.resume",
    "Debugger.stepOver",
    "Debugger.stepInto",
    "Debugger.stepOut",
    "Debugger.evaluateOnCallFrame",
    "Storage.getUsageAndQuota",
    "Storage.clearDataForOrigin",
    "Network.getCookies",
    "Emulation.setDeviceMetricsOverride",
    "Emulation.clearDeviceMetricsOverride",
    "Emulation.setTouchEmulationEnabled",
    "Emulation.setGeolocationOverride",
    "Emulation.clearGeolocationOverride",
    "Performance.enable",
    "Performance.getMetrics",
    "Performance.disable",
    "Profiler.enable",
    "Profiler.start",
    "Profiler.stop",
    "Profiler.startPreciseCoverage",
    "Profiler.takePreciseCoverage",
    "Profiler.stopPreciseCoverage",
    "Profiler.disable",
    "HeapProfiler.takeHeapSnapshot",
    "Security.enable",
    "Security.disable",
    "Audits.enable",
    "Audits.disable",
    "Network.getCertificate",
    "Page.getLayoutMetrics",
    "Page.getFrameTree",
    "Page.getNavigationHistory",
    "Page.getResourceTree",
    "Page.getResourceContent",
    "Page.setLifecycleEventsEnabled",
    "BrowserLite.fingerprint",
    "BrowserLite.summary",
    "BrowserLite.schedule",
];
fn webgl_enabled(info: &Value) -> bool {
    matches!(
        info["gpu"]["featureStatus"]["webgl"].as_str(),
        Some("enabled" | "enabled_on" | "enabled_readback")
    )
}

#[test]
fn only_probe_confirmed_webgl() {
    assert!(!webgl_enabled(&Value::Null));
    for (state, expected) in [
        ("unavailable_off", false),
        ("disabled_off", false),
        ("unknown", false),
        ("enabled", true),
    ] {
        assert_eq!(
            webgl_enabled(&json!({"gpu":{"featureStatus":{"webgl":state}}})),
            expected
        );
    }
}
pub fn schema() -> Value {
    json!({"name":"browserlite_debug","description":"Use DevTools on an already open environment. params follows CDP. Events including scripts, pauses, errors, security and issues appear in browserlite timeline. Enable DOM before CSS. BrowserLite.schedule takes params.script to run without blocking while paused. Heap snapshots are streamed to disk.","inputSchema":{"type":"object","required":["method"],"properties":{"session":{"type":"string"},"method":{"enum":METHODS},"params":{"type":"object"}}}})
}
pub fn invoke(id: i64, a: &Value) -> Result<Value> {
    let msg = json!({"action":"evaluate","id":uuid::Uuid::new_v4().to_string(),"script":"void 0","liteDebug":a,"timeout":120000});
    send(id, msg)
}
pub(super) fn refresh_exit(id: i64) -> Result<Value> {
    send(id, json!({"action":"evaluate","id":uuid::Uuid::new_v4().to_string(),
        "script":"void 0","liteRefreshExit":true,"timeout":15000}))
}
fn send(id: i64, msg: Value) -> Result<Value> {
    let result = crate::connection::send_command(msg, &id.to_string())?;
    if !result.success {
        return Err(result
            .error
            .unwrap_or_else(|| "DevTools command failed".into())
            .into());
    }
    Ok(result.data.unwrap_or_default())
}
pub async fn run(client: &CdpClient, sid: &str, a: &Value) -> std::result::Result<Value, String> {
    let method = a["method"].as_str().ok_or("method required")?;
    if !METHODS.contains(&method) {
        return Err("unsupported debug command".into());
    }
    let mut params = a.get("params").cloned().unwrap_or_else(|| json!({}));
    let mut name = method;
    if method == "BrowserLite.schedule" {
        let js = params["script"].as_str().ok_or("script required")?;
        params =
            json!({"expression":format!("setTimeout(()=>{{ {js} }},50)"),"returnByValue":true});
        name = "Runtime.evaluate";
    }
    if matches!(method, "BrowserLite.fingerprint" | "BrowserLite.summary") {
        let script = if method == "BrowserLite.summary" {
            include_str!("standard.js")
        } else {
            include_str!("observe.js")
        };
        // Ask the browser process first. On display-only Windows adapters
        // an attempted WebGL context can fail below the JavaScript layer.
        let status = tokio::time::timeout(
            std::time::Duration::from_secs(2),
            client.send_command("SystemInfo.getInfo", None, None),
        )
        .await;
        let enabled = matches!(status, Ok(Ok(ref info)) if webgl_enabled(info));
        name = "Runtime.evaluate";
        let expression = format!("((allowWebGL) => {script})({enabled})");
        params = json!({"expression":expression,"awaitPromise":true,"returnByValue":true});
    }
    if method != "HeapProfiler.takeHeapSnapshot" {
        return client.send_command(name, Some(params), Some(sid)).await;
    }
    let dir = root().join("diagnostics");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let mut file = tempfile::NamedTempFile::new_in(&dir).map_err(|e| e.to_string())?;
    let (mut rx, lost) =
        client.subscribe_methods_bounded_with_loss(&["HeapProfiler.addHeapSnapshotChunk"], 64);
    let cmd = client.send_command(name, Some(params), Some(sid));
    tokio::pin!(cmd);
    let mut done = false;
    loop {
        let event = if done {
            match rx.try_recv() {
                Ok(e) => e,
                Err(_) => break,
            }
        } else {
            tokio::select! {
                result=&mut cmd=>{result?;done=true;continue}
                event=rx.recv()=>event.ok_or("CDP disconnected")?
            }
        };
        if event.session_id.as_deref() == Some(sid) {
            file.write_all(
                event.params["chunk"]
                    .as_str()
                    .ok_or("missing heap chunk")?
                    .as_bytes(),
            )
            .map_err(|e| e.to_string())?;
        }
    }
    if lost.load(Ordering::SeqCst)
        || file.as_file().metadata().map_err(|e| e.to_string())?.len() == 0
    {
        return Err("incomplete heap snapshot".into());
    }
    let path = dir.join(format!("{}.heapsnapshot", uuid::Uuid::new_v4()));
    file.persist(&path).map_err(|e| e.to_string())?;
    Ok(json!({"path":path}))
}
