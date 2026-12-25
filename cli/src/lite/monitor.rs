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
fn pair(left: &str, right: &str) -> String {
    [left, right]
        .into_iter()
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("  /  ")
}
fn profile(e: &Value) -> Profile {
    let c = &e["config"];
    let net = &e["network"];
    let key = e["id"].to_string();
    let group = field(c, "group", "");
    let mut subtitle = format!("ID  {key}");
    if !group.is_empty() {
        subtitle.push_str(&format!("  ·  {group}"));
    }
    if let Some(tags) = c["tags"].as_array() {
        for tag in tags.iter().filter_map(Value::as_str).take(3) {
            subtitle.push_str(&format!("  #{tag}"));
        }
    }
    let observed = if e["pendingRestart"] == 1 {
        &Value::Null
    } else {
        &net["observed"]
    };
    let brief = |key: &str| match &observed[key] {
        Value::String(v) if matches!(v.trim(), "未设置" | "不可用" | "未提供" | "待采集") => {
            String::new()
        }
        Value::String(_) | Value::Number(_) | Value::Bool(_) => field(observed, key, ""),
        _ => String::new(),
    };
    let cores = brief("cores");
    let mode = match c["mode"].as_str() {
        Some("random") => "随机指纹",
        Some("custom") => "自定义",
        _ => "默认指纹",
    };
    let kernel = field(c, "kernel", "—");
    let platform = brief("system");
    let window = brief("window");
    let scale = observed["scale"]
        .as_f64()
        .map(|s| format!("{:.0}%", s * 100.))
        .unwrap_or_default();
    let viewport = pair(&window, &scale);
    let proxy = field(c, "proxy", "直连");
    let ip = field(net, "ip", "");
    let location = field(net, "region", "");
    let language = pair(&brief("language"), &brief("timezone"));
    let mut facts = Vec::new();
    let mut details = String::new();
    let mut add = |caption: &str, content: &str| {
        let section = content.is_empty();
        details.push_str(&if section {
            format!("\n{caption}\n")
        } else {
            format!("{caption}    {content}\n")
        });
        facts.push(Fact {
            caption: caption.into(),
            content: content.into(),
            section,
        });
    };
    add("指纹概览", "");
    add("指纹模式", mode);
    if c["seed"].is_number() {
        add("指纹种子", &field(c, "seed", ""));
    }
    add("内核版本", &kernel);
    let mut measured = Vec::new();
    let brand = format!("{} {}", brief("brand"), brief("brandVersion"));
    for (label, value) in [
        ("系统平台", &platform),
        ("浏览器", &brand),
        ("逻辑处理器", &cores),
        ("窗口", &window),
        ("缩放", &scale),
        ("首选语言", &brief("language")),
    ] {
        if !value.trim().is_empty() {
            measured.push((label.to_string(), value.trim().to_string()));
        }
    }
    for (label, first, second) in [
        ("UA", "userAgent", ""),
        ("平台 / 系统版本", "platform", "platformVersion"),
        ("架构 / 位数", "architecture", "bits"),
        ("设备 / 型号", "mobile", "model"),
        ("内存 (GiB) / 触控点", "memory", "touch"),
        ("WoW64", "wow64", ""),
        ("显卡厂商", "vendor", ""),
        ("渲染器", "renderer", ""),
        ("WebGL", "webgl", ""),
        ("屏幕 / 方向", "screen", "orientation"),
        ("可用区域 / 视口", "available", "viewport"),
        ("色深 / 像素深度", "color", "pixelDepth"),
        ("配色偏好", "colorScheme", ""),
        ("语言列表 / 时区", "languages", "timezone"),
        ("WebRTC / Cookie", "rtc", "cookies"),
        ("PDF / 禁止追踪", "pdf", "dnt"),
    ] {
        let left = brief(first);
        let right = brief(second);
        let value = pair(&left, &right);
        if value.is_empty() {
            continue;
        }
        let caption = match label.split_once(" / ") {
            Some((_, b)) if left.is_empty() => b,
            Some((a, _)) if right.is_empty() => a,
            _ => label,
        };
        measured.push((caption.to_string(), value));
    }
    if !measured.is_empty() {
        add("页面实测", "");
        if let Some(at) = net["observedAt"].as_str().filter(|s| !s.is_empty()) {
            add("采集时间", at);
        }
        for (caption, value) in measured {
            add(&caption, &value);
        }
    }
    add("网络与地区", "");
    add("代理", &proxy);
    for (label, key) in [
        ("出口 IP", "ip"),
        ("地区", "region"),
        ("检测结果", "status"),
    ] {
        if let Some(value) = net[key].as_str().filter(|v| !v.trim().is_empty()) {
            add(label, value);
        }
    }
    let mut section = false;
    for (label, key) in [("分组", "group"), ("标签", "tags"), ("备注", "notes")] {
        let value = field(c, key, "");
        if !value.is_empty() && value != "[]" {
            if !section {
                add("环境信息", "");
                section = true;
            }
            add(label, &value);
        }
    }
    let status = field(net, "status", "启动时按出口 IP 自动检测。");
    let state = if status.contains("失败") {
        "失败"
    } else if status.contains("超时") {
        "超时"
    } else if status.contains("未完成") {
        "未完成"
    } else if net["ip"].is_string() {
        "已匹配"
    } else {
        "待检测"
    };
    Profile {
        key: key.into(),
        label: field(c, "name", "未命名").into(),
        subtitle: subtitle.into(),
        group_name: group.into(),
        running: !e["owner"].is_null(),
        primary: e["default"] == 1,
        pending: e["pendingRestart"] == 1,
        mode: mode.into(),
        proxy: proxy.into(),
        recent: clock(&e["last"]),
        kernel: kernel.into(),
        cores: cores.into(),
        platform: platform.into(),
        viewport_label: match (window.is_empty(), scale.is_empty()) {
            (false, false) => "窗口与缩放",
            (false, true) => "窗口",
            _ => "缩放",
        }
        .into(),
        language_label: match (brief("language").is_empty(), brief("timezone").is_empty()) {
            (false, false) => "语言与时区",
            (false, true) => "语言",
            _ => "时区",
        }
        .into(),
        language: language.into(),
        viewport: viewport.into(),
        facts: model(facts),
        details: details.into(),
        address: ip.into(),
        region: location.into(),
        network: status.into(),
        network_state: state.into(),
        checked: field(net, "checked", "").into(),
    }
}
#[test]
fn profile_uses_only_observed_fingerprint_fields() {
    let mut e = json!({"id":123456,"config":{"kernel":"150","cores":42,"brand":"Custom","width":1024,"height":768}});
    let blank = profile(&e);
    assert!(blank.cores.is_empty() && blank.viewport.is_empty() && blank.language.is_empty());
    assert!(!blank.details.contains("页面实测"));
    e["network"] = json!({"observed":{"model":"","touch":0,"pdf":false,"vendor":null,"architecture":"x86","timezone":"Asia/Tokyo","scale":1.25}});
    let shown = profile(&e);
    assert_eq!(shown.viewport_label.as_str(), "缩放");
    assert_eq!(shown.language_label.as_str(), "时区");
    for value in ["触控点    0", "PDF    否", "架构    x86", "缩放    125%"] {
        assert!(shown.details.contains(value));
    }
    for missing in [
        "未提供",
        "待采集",
        "型号",
        "内存",
        "显卡",
        "WebGL",
        "位数",
        "Custom",
        "逻辑处理器",
        "窗口",
    ] {
        assert!(!shown.details.contains(missing));
    }
    e["pendingRestart"] = json!(1);
    assert!(!profile(&e).details.contains("页面实测"));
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
            let f = ui.get_filter();
            (f == 0 || (f == 1) == p.running)
                && (needle.is_empty()
                    || [
                        &p.label,
                        &p.key,
                        &p.subtitle,
                        &p.proxy,
                        &p.address,
                        &p.region,
                    ]
                    .iter()
                    .any(|s| s.to_lowercase().contains(&needle)))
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
    let mut processes = Vec::new();
    let dir = root().join("kernels");
    let cores = std::thread::available_parallelism().map_or(1, usize::from) as f32;
    for (pid, p) in sys.processes() {
        if !p
            .exe()
            .is_some_and(|path| path == exe || path.starts_with(&dir))
        {
            continue;
        }
        let load = p.cpu_usage() / cores;
        cpu += load;
        bytes += p.memory();
        processes.push(json!({"label":p.name().to_string_lossy(),"pid":pid.as_u32(),"cpu":format!("{load:.1}% CPU"),"memory":size(p.memory())}));
    }
    processes.sort_by_key(|p| p["pid"].as_u64());
    s["processes"] = json!(processes);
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
    ui.set_limit(s["settings"]["maxSessions"].as_i64().unwrap_or(1) as i32);
    *all.borrow_mut() = items;
    filter(ui, &all.borrow());
    ui.set_connected(data("clients").len() as i32);
    ui.set_memory(field(&s, "memory", "—").into());
    ui.set_cpu(field(&s, "cpu", "—").into());
    ui.set_disk(field(&s, "disk", "—").into());
    ui.set_processes(model(
        data("processes")
            .iter()
            .map(|p| Entry {
                label: field(p, "label", "").into(),
                info: format!("PID  {}", p["pid"]).into(),
                value: field(p, "cpu", "").into(),
                note: field(p, "memory", "").into(),
                ..Default::default()
            })
            .collect(),
    ));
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
    ui.set_kernel(bundle::VERSION.into());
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
