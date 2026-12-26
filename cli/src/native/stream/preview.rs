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
        let large = match size.as_str() {
            "small" => false,
            "large" => true,
            _ => return,
        };
        let frame = tokio::time::timeout(Duration::from_secs(4), async {
            let client = slot.read().await.clone()?;
            let sid = active.read().await.clone()?;
            let data = capture(&client, &sid, large).await?;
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

fn clip(metrics: &Value, large: bool) -> Option<Value> {
    let view = &metrics["cssVisualViewport"];
    let w = view["clientWidth"].as_f64()?;
    let h = view["clientHeight"].as_f64()?;
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let (width, height) = if large {
        (1280.0, 720.0)
    } else {
        (800.0, 450.0)
    };
    Some(json!({
        "x": view["pageX"].as_f64()?, "y": view["pageY"].as_f64()?,
        "width": w, "height": h, "scale": (width / w).min(height / h).min(1.0)
    }))
}

async fn capture(client: &CdpClient, sid: &str, large: bool) -> Option<String> {
    let metrics = client
        .send_command_no_params("Page.getLayoutMetrics", Some(sid))
        .await
        .ok()?;
    let params = json!({
        "format": "jpeg", "quality": if large { 70 } else { 55 },
        "fromSurface": true, "captureBeyondViewport": false,
        "optimizeForSpeed": true, "clip": clip(&metrics, large)?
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
        let small = clip(&metrics, false).unwrap();
        assert_eq!(small["x"], 40.0);
        assert_eq!(small["y"], 960.0);
        assert_eq!(small["scale"], 0.5);
        assert_eq!(clip(&metrics, true).unwrap()["scale"], 0.8);
        assert!(clip(&Value::Null, false).is_none());
    }
}
