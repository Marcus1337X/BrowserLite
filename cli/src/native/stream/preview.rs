//! Read-only snapshots for the local monitor. No browser launch, input or recording.
use crate::native::cdp::client::CdpClient;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use std::{sync::Arc, time::Duration};
use tokio::net::TcpStream;
use tokio::sync::{watch, RwLock};
use tokio_tungstenite::{tungstenite::Message, WebSocketStream};

pub(super) async fn serve(
    mut socket: WebSocketStream<TcpStream>,
    slot: Arc<RwLock<Option<Arc<CdpClient>>>>,
    active: Arc<RwLock<Option<String>>>,
    mut shutdown: watch::Receiver<bool>,
) {
    loop {
        let request = tokio::select! {
            _ = shutdown.changed() => return,
            message = socket.next() => message,
        };
        let Some(Ok(Message::Text(size))) = request else {
            return;
        };
        let Some(target) = dimensions(&size) else {
            return;
        };
        let frame = tokio::time::timeout(Duration::from_secs(4), async {
            let client = slot.read().await.clone()?;
            let sid = active.read().await.clone()?;
            let data = capture(&client, &sid, target).await?;
            if active.read().await.as_ref() != Some(&sid) {
                return None;
            }
            let current = slot.read().await.clone()?;
            Arc::ptr_eq(&current, &client).then_some(data)
        })
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
        if socket.send(Message::Text(frame)).await.is_err() {
            return;
        }
    }
}

fn dimensions(request: &str) -> Option<(u32, u32)> {
    if request == "small" {
        return Some((800, 450));
    }
    let (w, h) = request.strip_prefix("screen:")?.split_once('x')?;
    let w = w.parse::<u32>().ok()?.min(8192);
    let h = h.parse::<u32>().ok()?.min(8192);
    (w > 0 && h > 0).then_some((w, h))
}

fn clip(metrics: &Value, target: (u32, u32)) -> Option<Value> {
    let view = &metrics["cssVisualViewport"];
    let w = view["clientWidth"].as_f64()?;
    let h = view["clientHeight"].as_f64()?;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (width, height) = (f64::from(target.0), f64::from(target.1));
    Some(json!({
        "x": view["pageX"].as_f64()?, "y": view["pageY"].as_f64()?,
        "width": w, "height": h, "scale": (width / w).min(height / h).min(1.0)
    }))
}

async fn capture(client: &CdpClient, sid: &str, target: (u32, u32)) -> Option<String> {
    let metrics = client
        .send_command_no_params("Page.getLayoutMetrics", Some(sid))
        .await
        .ok()?;
    let params = json!({
        "format": "jpeg", "quality": if target == (800, 450) { 55 } else { 70 },
        "fromSurface": true, "captureBeyondViewport": false,
        "optimizeForSpeed": true, "clip": clip(&metrics, target)?
    });
    let mut result = client
        .send_command("Page.captureScreenshot", Some(params), Some(sid))
        .await
        .ok()?;
    match result["data"].take() {
        Value::String(data) => Some(data),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preview_keeps_scroll_position_and_aspect_ratio() {
        let metrics = json!({"cssVisualViewport": {
            "pageX": 40, "pageY": 960, "clientWidth": 1600, "clientHeight": 900
        }});
        let small = clip(&metrics, dimensions("small").unwrap()).unwrap();
        assert_eq!(small["x"], 40.0);
        assert_eq!(small["y"], 960.0);
        assert_eq!(small["scale"], 0.5);
        let screen = dimensions("screen:2560x1440").unwrap();
        assert_eq!(screen, (2560, 1440));
        assert_eq!(clip(&metrics, screen).unwrap()["scale"], 1.0);
        assert_eq!(clip(&metrics, (1280, 720)).unwrap()["scale"], 0.8);
        assert!(dimensions("screen:0x900").is_none());
        assert!(clip(&Value::Null, screen).is_none());
    }
}
