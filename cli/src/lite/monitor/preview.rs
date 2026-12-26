use super::{ComponentHandle, Duration, Monitor, Rc, RefCell, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use std::io::Cursor;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

type Frame = Option<image::RgbImage>;

fn clear(ui: &Monitor) {
    ui.set_expanded(false);
    ui.set_has_frame(false);
    ui.set_frame(slint::Image::default());
}

// Each subscription owns a separate latest-frame slot. Dropping the receiver
// cancels even an idle socket and prevents delivery after an environment switch.
pub(super) fn install(ui: &Monitor) -> impl Fn() + 'static {
    let weak = ui.as_weak();
    let (zoom, _) = watch::channel(None);
    let size = zoom.clone();
    ui.on_expand_frame(move |expanded| {
        if let Some(ui) = weak.upgrade() {
            ui.window().set_fullscreen(expanded);
        }
    });
    let current = Rc::new(RefCell::new(None));
    let slot = current.clone();
    let weak = ui.as_weak();
    ui.on_watch_feed(move |id| {
        let ui = weak.unwrap();
        slot.borrow_mut().take();
        zoom.send_replace(None);
        clear(&ui);
        ui.set_unavailable(false);
        if id.is_empty() {
            return;
        }
        let (tx, rx) = watch::channel(None);
        *slot.borrow_mut() = Some(rx);
        let id = id.to_string();
        let mut expanded = zoom.subscribe();
        std::thread::spawn(move || {
            let Ok(rt) = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            else {
                return;
            };
            rt.block_on(async {
                tokio::select! {
                    biased;
                    _ = tx.closed() => {}
                    _ = async {
                        loop {
                            let _ = receive(&id, &tx, &mut expanded).await;
                            tx.send_replace(None);
                            tokio::time::sleep(Duration::from_secs(2)).await;
                        }
                    } => {}
                }
            });
        });
    });
    let weak = ui.as_weak();
    move || {
        let mut slot = current.borrow_mut();
        let Some(rx) = slot.as_mut() else { return };
        let ui = weak.unwrap();
        // Fullscreen resize is asynchronous. Use the window's physical pixels
        // after the OS has resized it, including changes in monitor or DPI.
        let target = ui.get_expanded().then(|| {
            let pixels = ui.window().size();
            (pixels.width.max(1), pixels.height.max(1))
        });
        if *size.borrow() != target {
            size.send_replace(target);
        }
        if matches!(rx.has_changed(), Ok(false)) {
            return;
        }
        let frame = rx.borrow_and_update();
        if let Some(img) = frame.as_ref() {
            let pixels = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::clone_from_slice(
                img.as_raw(),
                img.width(),
                img.height(),
            );
            ui.set_frame(slint::Image::from_rgb8(pixels));
            ui.set_has_frame(true);
            ui.set_unavailable(false);
        } else {
            clear(&ui);
            ui.set_unavailable(true);
        }
    }
}

async fn receive(
    id: &str,
    tx: &watch::Sender<Frame>,
    expanded: &mut watch::Receiver<Option<(u32, u32)>>,
) -> Result<()> {
    use crate::session_files::SessionFile;
    use tokio::time::timeout;
    let path = SessionFile::Stream.path_in(&crate::lite::root().join("sessions"), id);
    let port = std::fs::read_to_string(path)?.trim().parse::<u16>()?;
    let url = format!("ws://127.0.0.1:{port}/preview/{id}");
    let (mut ws, response) =
        timeout(Duration::from_secs(3), tokio_tungstenite::connect_async(url)).await??;
    if !response.headers().contains_key("x-browserlite-preview") {
        return Err("preview unavailable".into());
    }
    let mut previous = String::new();
    loop {
        let target = *expanded.borrow_and_update();
        let size = match target {
            Some((w, h)) => format!("screen:{w}x{h}"),
            None => "small".to_owned(),
        };
        ws.send(Message::Text(size)).await?;
        let Some(Ok(Message::Text(text))) = timeout(Duration::from_secs(6), ws.next()).await? else {
            break;
        };
        if text.is_empty() {
            previous.clear();
            tx.send_replace(None);
        } else if text != previous {
            let bytes = STANDARD.decode(&text)?;
            let mut reader =
                image::ImageReader::with_format(Cursor::new(bytes), image::ImageFormat::Jpeg);
            let mut limits = image::Limits::default();
            limits.max_image_width = Some(8192);
            limits.max_image_height = Some(8192);
            limits.max_alloc = Some(160 * 1024 * 1024);
            reader.limits(limits);
            let img = reader.decode()?;
            let (w, h) = target.unwrap_or((800, 450));
            let img = if img.width() > w || img.height() > h {
                img.thumbnail(w, h)
            } else {
                img
            };
            tx.send_replace(Some(img.into_rgb8()));
            previous = text;
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            changed = expanded.changed() => if changed.is_err() { break; },
        }
    }
    Ok(())
}
