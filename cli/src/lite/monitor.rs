use super::*;
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
slint::include_modules!();

fn field(v: &Value, k: &str, default: &str) -> String {
    match &v[k] {
        Value::Null => default.to_owned(),
        Value::Bool(true) => "是".into(),
        Value::Bool(false) => "否".into(),
        Value::String(s) if !s.trim().is_empty() => s.clone(),
        Value::String(_) => default.to_owned(),
        x => x.to_string(),
    }
}
fn clock(v: &Value) -> SharedString {
    v.as_str()
        .and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M:%S").ok())
        .map(|t| {
            t.and_utc()
                .with_timezone(&chrono::Local)
                .format("%m-%d %H:%M")
                .to_string()
        })
        .unwrap_or_else(|| "尚未使用".into())
        .into()
}
fn profile(e: &Value) -> Profile {
    let c = &e["config"];
    let net = &e["network"];
    let pending = e["pendingRestart"] == 1;
    let running = !e["owner"].is_null();
    let observed = if pending {
        &Value::Null
    } else {
        &net["observed"]
    };
    let key = e["id"].to_string();
    let mut left = Vec::new();
    let mut right = Vec::new();
    let mut details = String::new();
    let mut group = |index: i32, heading: &str, fields: &[(&str, &Value, &str)]| {
        let mut rows = Vec::new();
        for &(label, value, unit) in fields {
            let mut content = match value {
                Value::Bool(b) => if *b { "是" } else { "否" }.to_string(),
                Value::Number(n) => n.to_string(),
                Value::String(s) if !s.trim().is_empty() => s.trim().to_string(),
                _ => continue,
            };
            content.push_str(unit);
            if rows.is_empty() {
                details.push_str(&format!("{heading}\n"));
            }
            details.push_str(&format!("{label}    {content}\n"));
            rows.push(Fact {
                caption: label.into(),
                content: content.into(),
            });
        }
        if !rows.is_empty() {
            let side = if index % 2 == 0 {
                &mut left
            } else {
                &mut right
            };
            side.push(Group {
                heading: heading.into(),
                kind: index,
                rows: model(rows),
            });
        }
    };
    group(
        0,
        "基础信息",
        &[
            ("环境编号", &e["id"], ""),
            ("指纹种子", &c["seed"], ""),
            ("内核版本", &c["kernel"], ""),
        ],
    );
    group(
        1,
        "系统",
        &[
            ("操作系统", &observed["system"], ""),
            ("User-Agent", &observed["userAgent"], ""),
            ("平台", &observed["platform"], ""),
        ],
    );
    group(
        2,
        "硬件",
        &[
            ("CPU 核心数", &observed["cores"], ""),
            ("设备内存", &observed["memory"], " GiB"),
        ],
    );
    group(
        3,
        "显示",
        &[
            ("屏幕分辨率", &observed["screen"], ""),
            ("可用区域", &observed["available"], ""),
            ("DPR", &observed["scale"], ""),
        ],
    );
    group(
        4,
        "GPU",
        &[
            ("WebGL Vendor", &observed["vendor"], ""),
            ("Renderer", &observed["renderer"], ""),
        ],
    );
    group(
        5,
        "音频",
        &[
            ("采样率", &observed["sampleRate"], " Hz"),
            ("通道数量", &observed["channels"], ""),
        ],
    );
    group(
        6,
        "区域",
        &[
            ("时区", &observed["timezone"], ""),
            ("语言", &observed["language"], ""),
        ],
    );
    if running {
        group(
            7,
            "运行环境",
            &[
                ("Headless", &net["headless"], ""),
                ("启动时间", &net["startedAt"], ""),
            ],
        );
    }
    Profile {
        key: key.into(),
        label: field(c, "name", "未命名").into(),
        running,
        primary: e["default"] == 1,
        pending,
        left_groups: model(left),
        right_groups: model(right),
        details: details.into(),
    }
}
#[test]
fn monitor_limits_fields_to_available_values() {
    let mut e = json!({"id":123456,"owner":9,"config":{"seed":123,"kernel":"159","cores":42,"proxy":"hidden"},"network":{"headless":false,"startedAt":"2026-12-25 12:34:56","observed":{"vendor":null,"renderer":"","channels":2,"sampleRate":48000,"memory":8,"scale":1.25,"language":"zh-CN","touch":0,"userAgent":"UA full"}}});
    let shown = profile(&e);
    for value in [
        "Headless    否",
        "通道数量    2",
        "采样率    48000 Hz",
        "DPR    1.25",
        "User-Agent    UA full",
        "设备内存    8 GiB",
        "语言    zh-CN",
    ] {
        assert!(shown.details.contains(value));
    }
    for missing in ["WebGL", "GPU", "触控", "hidden", "CPU", "未提供", "时区"] {
        assert!(!shown.details.contains(missing));
    }
    e["pendingRestart"] = json!(1);
    e["owner"] = Value::Null;
    let hidden = profile(&e);
    assert!(!hidden.details.contains("运行环境") && !hidden.details.contains("音频"));
}
fn model<T: 'static + Clone>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
fn filter(ui: &Monitor, all: &[Profile]) {
    let selected = ui.get_profiles();
    let old = slint::Model::row_data(&selected, ui.get_selection() as usize).map(|p| p.key);
    let needle = ui.get_search().trim().to_lowercase();
    let list = all
        .iter()
        .filter(|p| {
            needle.is_empty() || p.label.to_lowercase().contains(&needle) || p.key.contains(&needle)
        })
        .cloned()
        .collect::<Vec<_>>();
    let index = list
        .iter()
        .position(|p| Some(&p.key) == old.as_ref())
        .unwrap_or(0);
    ui.set_selection(0);
    ui.set_profiles(model(list));
    ui.set_selection(index as i32);
}
fn size(n: u64) -> String {
    let mb = n as f64 / 1048576.;
    if mb >= 1024. {
        format!("{:.2} GiB", mb / 1024.)
    } else {
        format!("{mb:.1} MiB")
    }
}
fn disk_usage(path: &Path) -> u64 {
    fs::read_dir(path)
        .into_iter()
        .flatten()
        .filter_map(|e| e.ok())
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => disk_usage(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}
fn snapshot(sys: &mut System, exe: &Path) -> Result<Value> {
    let mut s = status()?;
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
    let mut cpu = 0.;
    let mut bytes = 0;

    let dir = root().join("kernels");
    let cores = std::thread::available_parallelism().map_or(1, usize::from) as f32;
    for p in sys.processes().values() {
        if !p
            .exe()
            .is_some_and(|path| path == exe || path.starts_with(&dir))
        {
            continue;
        }
        let load = p.cpu_usage() / cores;
        cpu += load;
        bytes += p.memory();
    }
    s["memory"] = json!(size(bytes));
    s["cpu"] = json!(format!("{cpu:.1}%"));
    Ok(s)
}
fn render(ui: &Monitor, all: &RefCell<Vec<Profile>>, s: Value) {
    let data = |k: &str| s[k].as_array().map(Vec::as_slice).unwrap_or_default();
    let mut items = data("environments").iter().map(profile).collect::<Vec<_>>();
    items.sort_by_key(|p| (!p.primary, !p.running, p.label.to_string()));
    ui.set_total(items.len() as i32);
    ui.set_running(items.iter().filter(|p| p.running).count() as i32);

    *all.borrow_mut() = items;
    filter(ui, &all.borrow());
    ui.set_connected(data("clients").len() as i32);
    ui.set_memory(field(&s, "memory", "—").into());
    ui.set_cpu(field(&s, "cpu", "—").into());
    ui.set_disk(field(&s, "disk", "—").into());
    ui.set_clients(model(
        data("clients")
            .iter()
            .map(|p| Entry {
                label: "MCP 服务进程".into(),
                info: format!("PID  {}", p["pid"]).into(),
                value: "已连接".into(),
                note: clock(&p["connected"]),
                ..Default::default()
            })
            .collect(),
    ));
    ui.set_stats(model(
        data("stats")
            .iter()
            .map(|p| Entry {
                label: field(p, "tool", "").into(),
                value: format!("{} 次", p["count"]).into(),
                note: clock(&p["last"]),
                ..Default::default()
            })
            .collect(),
    ));
    ui.set_logs(model(
        data("log")
            .iter()
            .map(|p| {
                let bad = p["result"]["isError"] == true
                    || p["result"].get("error").is_some_and(|v| !v.is_null());
                Entry {
                    label: field(p, "tool", "").into(),
                    info: format!("ID  {}", field(p, "id", "—")).into(),
                    value: if bad { "失败" } else { "成功" }.into(),
                    note: clock(&p["at"]),
                    bad,
                    detail: serde_json::to_string_pretty(p).unwrap_or_default().into(),
                }
            })
            .collect(),
    ));
    if let Some(id) = s["changed"].as_i64() {
        let running = data("environments")
            .iter()
            .any(|e| e["id"] == id && !e["owner"].is_null());
        ui.set_toast(
            format!(
                "{id} 指纹已更新{}",
                if running { "，下次启动生效" } else { "" }
            )
            .into(),
        );
        let hide = ui.as_weak();
        slint::Timer::single_shot(Duration::from_secs(3), move || {
            if let Some(w) = hide.upgrade() {
                w.set_toast("".into())
            }
        });
    }
    ui.set_ready(true);
    ui.set_updated(chrono::Local::now().format("%H:%M:%S").to_string().into());
    ui.set_message("".into());
}

pub fn gui() -> Result<()> {
    let ui = Monitor::new()?;
    let exe = env::current_exe()?;
    let weak = ui.as_weak();
    ui.on_move_by(move |x, y| {
        if let Some(w) = weak.upgrade() {
            let window = w.window();
            let pos = window.position();
            let scale = window.scale_factor();
            window.set_position(slint::PhysicalPosition::new(
                pos.x + (x * scale).round() as i32,
                pos.y + (y * scale).round() as i32,
            ));
        }
    });
    let weak = ui.as_weak();
    ui.on_resize_by(move |x, y| {
        if let Some(w) = weak.upgrade() {
            let window = w.window();
            let size = window.size().to_logical(window.scale_factor());
            window.set_size(slint::LogicalSize::new(
                (size.width + x).max(760.),
                (size.height + y).max(462.),
            ));
        }
    });
    ui.on_close_window(|| {
        let _ = slint::quit_event_loop();
    });
    let path = exe.to_string_lossy();
    ui.set_codex(
        format!(
            "[mcp_servers.BrowserLite]\ncommand = {}\nargs = [\"--mcp\"]",
            json!(path)
        )
        .into(),
    );
    ui.set_claude(
        serde_json::to_string_pretty(
            &json!({"mcpServers":{"BrowserLite":{"command":path,"args":["--mcp"]}}}),
        )?
        .into(),
    );
    let profiles = Rc::new(RefCell::new(Vec::new()));
    let weak = ui.as_weak();
    let all = profiles.clone();
    ui.on_apply_filter(move || {
        if let Some(w) = weak.upgrade() {
            filter(&w, &all.borrow())
        }
    });
    let weak = ui.as_weak();
    let toast = slint::Timer::default();
    ui.on_copy(move |s| {
        if let Some(w) = weak.upgrade() {
            let ok = arboard::Clipboard::new()
                .and_then(|mut cb| cb.set_text(s.to_string()))
                .is_ok();
            w.set_toast(
                if ok {
                    "已复制"
                } else {
                    "剪贴板正忙，请重试"
                }
                .into(),
            );
            let hide = w.as_weak();
            toast.start(
                slint::TimerMode::SingleShot,
                Duration::from_secs(2),
                move || {
                    if let Some(w) = hide.upgrade() {
                        w.set_toast("".into())
                    }
                },
            );
        }
    });
    let (tx, rx) = mpsc::sync_channel(1);
    let random_tx = tx.clone();
    let weak = ui.as_weak();
    ui.on_regenerate(move |key| {
        if let Some(w) = weak.upgrade() {
            if let Ok(id) = key.parse::<i64>() {
                if random_tx.try_send(Some(id)).is_err() {
                    w.set_message("刷新中，请稍候".into());
                }
            }
        }
    });
    ui.on_refresh(move || {
        let _ = tx.try_send(None);
    });
    let weak = ui.as_weak();
    let (out, updates) = mpsc::channel();
    std::thread::spawn(move || {
        let mut sys = System::new();
        let mut disk = String::new();
        let mut at = std::time::Instant::now();
        let mut prepared = false;
        let mut requested = None;
        loop {
            let result = (|| -> Result<Value> {
                if !prepared {
                    bundle::prepare()?;
                    prepared = true;
                }
                let changed = requested.take();
                if let Some(id) = changed {
                    let mut c = db(&root())?;
                    let tx =
                        c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    let args = json!({"action":"regenerate","id":id});
                    if select(&tx, &args)?.is_none() {
                        return Err("所选环境已不存在".into());
                    }
                    manage(&tx, &root(), &args)?;
                    tx.execute(
                        "INSERT INTO log(id,tool,args,result) VALUES(?,'browserlite',?,?)",
                        params![
                            id,
                            args.to_string(),
                            json!({"action":"regenerate","source":"GUI","isError":false})
                                .to_string()
                        ],
                    )?;
                    tx.commit()?;
                }
                let mut s = snapshot(&mut sys, &exe)?;
                if let Some(id) = changed {
                    s["changed"] = json!(id);
                }
                if disk.is_empty() || at.elapsed().as_secs() >= 60 {
                    disk = size(disk_usage(&root()));
                    at = std::time::Instant::now();
                }
                s["disk"] = json!(disk);
                Ok(s)
            })()
            .map_err(|e| e.to_string());
            if out.send(result).is_err() {
                break;
            }
            match rx.recv_timeout(Duration::from_secs(5)) {
                Ok(id) => requested = id,
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }
    });
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(250),
        move || {
            if let (Some(w), Ok(result)) = (weak.upgrade(), updates.try_recv()) {
                match result {
                    Ok(s) => render(&w, &profiles, s),
                    Err(e) => w.set_message(format!("读取失败 · {e}").into()),
                }
            }
        },
    );
    ui.run()?;
    Ok(())
}
