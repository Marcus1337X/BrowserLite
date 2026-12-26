use super::{ComponentHandle, Duration, FrameViewer, Monitor, Rc, RefCell, Result};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{SinkExt, StreamExt};
use std::io::Cursor;
use tokio::sync::watch;
use tokio_tungstenite::tungstenite::Message;

type Frame = Option<image::RgbImage>;

fn clear(ui: &Monitor) {
    ui.set_has_frame(false);
    ui.set_frame(slint::Image::default());
}

// Each subscription owns a separate latest-frame slot. Dropping the receiver
// cancels even an idle socket and prevents delivery after an environment switch.
pub(super) fn install(ui: &Monitor) -> impl Fn() + 'static {
    let weak = ui.as_weak();
    let (zoom, _) = watch::channel(None);
    let size = zoom.clone();
    // Never change the native fullscreen/maximized state of the monitor.
    // Both windows share the same image and the same stream subscription.
    let viewer = Rc::new(RefCell::new(None::<FrameViewer>));
    let active = viewer.clone();
    ui.on_expand_frame(move || {
        let Some(ui) = weak.upgrade() else { return };
        if !ui.get_has_frame() || active.borrow().as_ref().is_some_and(|v| v.window().is_visible()) {
            return;
        }
        let Ok(view) = FrameViewer::new() else { return };
        let handle = view.as_weak();
        view.on_dismiss(move || {
            if let Some(view) = handle.upgrade() {
                let _ = view.hide();
            }
        });
        view.set_frame(ui.get_frame());
        view.window().set_position(ui.window().position());
        if view.show().is_ok() {
            view.window().set_fullscreen(true);
            active.replace(Some(view));
        }
    });
    let current = Rc::new(RefCell::new(None));
    let slot = current.clone();
    let active = viewer.clone();
    let weak = ui.as_weak();
    ui.on_watch_feed(move |id| {
        let ui = weak.unwrap();
        slot.borrow_mut().take();
        if let Some(view) = active.take() {
            let _ = view.hide();
        }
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
        let mut active = viewer.borrow_mut();
        if active.as_ref().is_some_and(|v| !v.window().is_visible()) {
            active.take();
        }
        let target = active.as_ref().map(|view| {
            let pixels = view.window().size();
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
            let image = slint::Image::from_rgb8(pixels);
            if let Some(view) = active.as_ref() {
                view.set_frame(image.clone());
                view.set_reconnecting(false);
            }
            ui.set_frame(image);
            ui.set_has_frame(true);
            ui.set_unavailable(false);
        } else {
            // Losing a frame must not dismiss the viewer or disable its exit area.
            if let Some(view) = active.as_ref() {
                view.set_reconnecting(true);
                view.set_frame(slint::Image::default());
            }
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
