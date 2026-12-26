use super::*;
use slint::{ComponentHandle, Model, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, rc::Rc, sync::mpsc, time::Duration};
use sysinfo::{ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};
slint::include_modules!();
mod client_setup;
mod preview;

fn model<T: 'static + Clone>(rows: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(rows))
}
fn regions() -> Result<Vec<Region>> {
    let sprites = image::load_from_memory(include_bytes!("../../ui/art/flags.png"))?;
    include_str!("../../ui/art/regions.json")
        .lines()
        .map(|line| {
            let (code, data) = line
                .trim_matches(['{', '}', ','])
                .split_once(':')
                .ok_or("地区数据错误")?;
            let (label, x, w, h): (String, u32, u32, u32) = serde_json::from_str(data)?;
            let img = sprites.crop_imm(x, 0, w, h).to_rgba8();
            let pixels =
                slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(img.as_raw(), w, h);
            Ok(Region {
                code: code.trim_matches('"').into(),
                label: label.into(),
                flag: slint::Image::from_rgba8(pixels),
            })
        })
        .collect()
}
fn string(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_owned(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}
fn profile(e: &Value, regions: &[Region]) -> Profile {
    let cfg = &e["config"];
    let net = &e["network"];
    let pending = e["pendingRestart"] == 1;
    // Edits that change fingerprint inputs invalidate observations at the source.
    let data = &net["observed"];
    let code = net["region"]
        .as_str()
        .and_then(|s| s.split_whitespace().next())
        .unwrap_or("");
    let region = regions
        .iter()
        .find(|r| r.code.eq_ignore_ascii_case(code))
        .cloned()
        .unwrap_or_default();
    let mut groups = Vec::new();
    let mut add = |kind, fields: &[(&str, String)]| {
        let rows: Vec<Fact> = fields
            .iter()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| Fact {
                caption: (*k).into(),
                content: v.as_str().into(),
                long: v.chars().count() > 32,
            })
            .collect();
        if !rows.is_empty() {
            groups.push(Group {
                kind,
                rows: model(rows),
            })
        }
    };
    add(
        0,
        &[
            ("操作系统", string(&data["system"])),
            ("用户代理", string(&data["userAgent"])),
            ("系统平台", string(&data["platform"])),
        ],
    );
    add(
        1,
        &[
            ("屏幕像素", string(&data["screen"])),
            ("可用区域", string(&data["available"])),
            ("像素倍率", string(&data["scale"])),
        ],
    );
    add(
        2,
        &[
            ("核心数量", string(&data["cores"])),
            (
                "运行内存",
                if data["memory"].is_number() {
                    format!("{} GiB", data["memory"])
                } else {
                    String::new()
                },
            ),
            ("图形厂商", string(&data["vendor"])),
            ("图形渲染", string(&data["renderer"])),
        ],
    );
    add(
        3,
        &[
            (
                "所在地区",
                if region.code.is_empty() {
                    "跟随出口IP".into()
                } else {
                    region.label.to_string()
                },
            ),
            ("系统时区", string(&net["timezone"])),
            ("系统语言", string(&net["language"])),
        ],
    );
    Profile {
        key: string(&e["id"]).into(),
        label: cfg["name"].as_str().unwrap_or("未命名").into(),
        kernel: string(&cfg["kernel"]).into(),
        seed: string(&cfg["seed"]).into(),
        region,
        pending,
        running: !e["owner"].is_null(),
        groups: model(groups),
    }
}
fn executable_path(path: &str) -> Option<String> {
    let path = path.trim().trim_matches('"').replace('/', "\\");
    let valid = Path::new(&path).is_absolute()
        && path.to_ascii_lowercase().ends_with(".exe")
        && !path.contains(['\r', '\n', '"', '<', '>', '|', '?', '*', '‘', '’', '“', '”']);
    valid.then_some(path)
}
fn commands(ui: &Monitor, path: &str, states: &[bool; 3]) {
    let path = executable_path(path);
    ui.set_clients(model(
        [
            ("Codex", "codex mcp add BrowserLite --"),
            (
                "Claude Code",
                "claude mcp add --scope user --transport stdio BrowserLite --",
            ),
            ("Antigravity", "agy mcp add BrowserLite --"),
        ]
        .into_iter()
        .enumerate()
        .map(|(i, (name, cmd))| Client {
            name: name.into(),
            connected: states[i],
            command: if let Some(path) = &path {
                format!("{cmd} '{}' --mcp", path.replace('\'', "''")).into()
            } else {
                SharedString::default()
            },
        })
        .collect(),
    ));
}
fn toast(ui: &Monitor, message: &str) {
    ui.set_toast_error(false);
    ui.set_toast(message.into());
    let weak = ui.as_weak();
    let msg = message.to_string();
    slint::Timer::single_shot(Duration::from_millis(1600), move || {
        if let Some(ui) = weak.upgrade() {
            if ui.get_toast().as_str() == msg {
                ui.set_toast("".into())
            }
        }
    });
}
fn set_address(ui: &Monitor, p: proxy::Address) {
    ui.set_protocol(match p.protocol.as_str() {
        "http" => 1,
        "https" => 2,
        _ => 0,
    });
    ui.set_host(p.host.into());
    ui.set_port(p.port.into());
    ui.set_user(p.user.into());
    ui.set_password(p.password.into());
}
fn address(ui: &Monitor) -> Result<proxy::Address> {
    if !ui.get_raw().trim().is_empty() {
        return proxy::Address::parse(&ui.get_raw());
    }
    let p = proxy::Address {
        protocol: ["socks5", "http", "https"][ui.get_protocol().clamp(0, 2) as usize].to_owned(),
        host: ui.get_host().trim().to_string(),
        port: ui.get_port().trim().to_string(),
        user: ui.get_user().to_string(),
        password: ui.get_password().to_string(),
    };
    p.server()?;
    Ok(p)
}
fn revision(id: i64, cfg: &Value) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::new()
        .chain_update(id.to_le_bytes())
        .chain_update(cfg.to_string())
        .finalize()
        .into()
}
fn stop_revision(c: &Connection, id: i64, cfg: &Value) -> Result<[u8; 32]> {
    let owner = c.query_row("SELECT owner FROM env WHERE id=?", [id], |r| {
        r.get::<_, Option<u32>>(0)
    })?.ok_or("环境未运行")?;
    let pid = runtime::daemon_pid(id)
        .filter(|pid| crate::connection::is_pid_alive(*pid))
        .ok_or("环境未就绪，请稍后重试")?;
    Ok(revision(id, &json!([cfg, owner, pid])))
}

fn editor(ui: &Monitor, dialog: i32, index: i32) -> Result<[u8; 32]> {
    ui.set_notice("".into());
    ui.set_raw("".into());
    set_address(ui, proxy::Address::default());
    let c = db(&root())?;
    let item = ui
        .get_profiles()
        .row_data(index as usize)
        .filter(|p| p.key == ui.get_target())
        .ok_or("环境已变更")?;
    if dialog == 4 && item.running {
        return Err("请先停止运行，再删除此环境".into());
    }
    let (id, cfg) = select(&c, &json!({"id":item.key.as_str()}))?.ok_or("环境不存在")?;
    ui.set_name(cfg["name"].as_str().unwrap_or("未命名").into());
    ui.set_seed(string(&cfg["seed"]).into());
    if dialog == 2 {
        if let Some(p) = cfg["proxy"].as_str() {
            match proxy::Address::parse(p) {
                Ok(p) => set_address(ui, p),
                Err(_) => {
                    ui.set_raw(p.into());
                    ui.set_notice("请检查原代理格式".into());
                }
            }
        }
    }
    let version = if dialog == 3 {
        stop_revision(&c, id, &cfg)?
    } else {
        revision(id, &cfg)
    };
    ui.set_dialog(dialog);
    Ok(version)
}
fn request(ui: &Monitor) -> Result<Value> {
    let id = ui.get_target().parse::<i64>()?;
    let mut cfg = json!({});
    let action = match ui.get_dialog() {
        1 => {
            let name = ui.get_name().trim().to_owned();
            if name.is_empty() {
                return Err("请填写环境名称".into());
            }
            cfg["name"] = json!(name);
            let seed = ui.get_seed();
            if !seed.trim().is_empty() {
                let seed = seed
                    .trim()
                    .parse::<u32>()
                    .ok()
                    .filter(|v| *v > 0)
                    .ok_or("种子范围为 1 至 4294967295")?;
                cfg["seed"] = json!(seed);
            }
            "edit"
        }
        2 => {
            if [
                ui.get_host(),
                ui.get_port(),
                ui.get_user(),
                ui.get_password(),
                ui.get_raw(),
            ]
            .iter()
            .all(|s| s.is_empty())
            {
                cfg["proxy"] = Value::Null;
            } else {
                cfg["proxy"] = json!(address(ui)?.encoded()?);
            }
            "edit"
        }
        3 => "stop",
        4 => "delete",
        _ => return Err("操作无效".into()),
    };
    Ok(json!({"id":id,"action":action,"config":cfg}))
}
fn store(mut a: Value, expected: [u8; 32]) -> Result<()> {
    let id = a["id"].as_i64().ok_or("编号无效")?;
    let mut c = db(&root())?;
    if a["action"] == "stop" {
        let (_, cfg) = select(&c, &a)?.ok_or("环境不存在")?;
        if expected != stop_revision(&c, id, &cfg)? {
            return Err("环境已变更，请重新确认".into());
        }
        // Send only to the existing session. The daemon releases its own slot
        // on exit, so never hold a database write lock while waiting for it.
        let cmd = json!({"id":uuid::Uuid::new_v4().to_string(),"action":"close"});
        let response = crate::connection::send_command(cmd, &id.to_string())
            .map_err(|_| "停止失败，请重试")?;
        if !response.success || !response.data.is_some_and(|data| data["closed"] == true) {
            return Err("停止失败，请重试".into());
        }
        return log_gui(&c, id, &a);
    }
    let verified = provision::prepare_proxy(&mut c, &a)?;
    let tx = c.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    {
        let (_, cfg) = select(&tx, &a)?.ok_or("所选环境已不存在")?;
        if expected != revision(id, &cfg) {
            return Err("配置已变更，请重新打开".into());
        }
        if let Some(patch) = a["config"].as_object_mut() {
            if patch.contains_key("name") && !patch.contains_key("seed") && cfg["mode"] != "default"
            {
                return Err("请填写指纹种子".into());
            }
            patch.retain(|k, v| cfg[k] != *v);
        }
        if a["action"] == "delete" {
            let owner = tx.query_row("SELECT owner FROM env WHERE id=?", [id], |r| {
                r.get::<_, Option<u32>>(0)
            })?;
            if let Some(pid) = owner {
                if runtime::slot_busy(id, pid) {
                    return Err("请先停止运行，再删除此环境".into());
                }
                tx.execute("UPDATE env SET owner=NULL,active=NULL WHERE id=?", [id])?;
            }
        }
    }
    manage(&tx, &root(), &a, verified.as_ref())?;
    if a["action"] != "delete" {
        log_gui(&tx, id, &a)?;
    }
    tx.commit()?;
    Ok(())
}

fn log_gui(c: &Connection, id: i64, a: &Value) -> Result<()> {
    c.execute(
        "INSERT INTO log(id,tool,args,result) VALUES(?,'browserlite',?,?)",
        params![
            id,
            json!({"action":a["action"],"source":"GUI"}).to_string(),
            json!({"isError":false}).to_string()
        ],
    )?;
    Ok(())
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
fn sample_processes(sys: &mut System) {
    sys.refresh_processes_specifics(
        ProcessesToUpdate::All,
        true,
        ProcessRefreshKind::nothing()
            .with_memory()
            .with_cpu()
            .with_exe(UpdateKind::OnlyIfNotSet),
    );
}

fn cached_disk() -> String {
    thread_local! {
        static DISK: RefCell<Option<(std::time::Instant, String)>> = const { RefCell::new(None) };
    }
    DISK.with(|cache| {
        let mut cache = cache.borrow_mut();
        if let Some((at, value)) = cache.as_ref() {
            if at.elapsed().as_secs() < 60 {
                return value.clone();
            }
        }
        let value = size(disk_usage(&root()));
        *cache = Some((std::time::Instant::now(), value.clone()));
        value
    })
}

pub(super) fn resources() -> Result<Value> {
    let mut sys = System::new();
    sample_processes(&mut sys);
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL);
    let s = snapshot(&mut sys, &env::current_exe()?, 0)?;
    let envs = s["environments"].as_array().ok_or("环境列表不可用")?;
    let running = envs.iter().find(|e| !e["owner"].is_null());
    Ok(json!({
        "cpu":s["cpu"],"memory":s["memory"],"disk":s["disk"],
        "clients":s["clients"],"environmentCount":envs.len(),
        "running":running.map(|e| json!({"id":e["id"],"name":e["config"]["name"],
            "pendingRestart":e["pendingRestart"]==1})),
        "maxSessions":1
    }))
}

fn snapshot(sys: &mut System, exe: &Path, selected: i64) -> Result<Value> {
    let mut s = monitor_status(Some(selected))?;
    sample_processes(sys);
    // Older MCP processes may have connected before handshake names were stored.
    for client in s["clients"].as_array_mut().into_iter().flatten() {
        if !string(&client["name"]).is_empty() {
            continue;
        }
        let mut pid = client["pid"]
            .as_u64()
            .map(|n| sysinfo::Pid::from_u32(n as u32));
        for _ in 0..4 {
            let Some(proc) = pid.and_then(|p| sys.process(p)) else {
                break;
            };
            let name = proc.name().to_string_lossy().to_lowercase();
            if ["codex", "claude", "antigravity", "agy"]
                .iter()
                .any(|key| name.starts_with(*key))
            {
                client["name"] = json!(name);
                break;
            }
            pid = proc.parent();
        }
    }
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
    s["disk"] = json!(cached_disk());
    s["memory"] = json!(size(bytes));
    s["cpu"] = json!(format!("{cpu:.1}%"));
    Ok(s)
}
fn mcp_creating(c: &Connection) -> Result<bool> {
    let pid: Option<u32> = c
        .query_row(
            "SELECT e.owner FROM mcp_creation m JOIN env e ON e.id=m.id
             WHERE e.cfg IS NULL AND e.owner IS NOT NULL LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;
    Ok(pid.is_some_and(crate::connection::is_pid_alive))
}

#[test]
fn progress_requires_a_live_unpublished_mcp_creation() {
    let dir = tempfile::tempdir().unwrap();
    let c = db(dir.path()).unwrap();
    c.execute(
        "INSERT INTO env(id,owner) VALUES(123456,?)",
        [std::process::id()],
    )
    .unwrap();
    assert!(!mcp_creating(&c).unwrap());
    c.execute("INSERT INTO mcp_creation VALUES(123456)", []).unwrap();
    assert!(mcp_creating(&c).unwrap());
    c.execute("DELETE FROM env WHERE id=123456", []).unwrap();
    assert!(!mcp_creating(&c).unwrap());
    assert_eq!(
        c.query_row("SELECT count(*) FROM mcp_creation", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        0
    );
}

pub fn gui() -> Result<()> {
    let ui = Monitor::new()?;
    let preview = preview::install(&ui);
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
                (size.width + x).max(820.),
                (size.height + y).max(560.),
            ));
        }
    });
    ui.on_close_window(|| {
        let _ = slint::quit_event_loop();
    });

    let regions = regions()?;
    let states = Rc::new(RefCell::new([false; 3]));
    let online = states.clone();
    ui.set_path(exe.to_string_lossy().as_ref().into());
    let weak = ui.as_weak();
    ui.on_update_path(move |path| commands(&weak.unwrap(), &path, &online.borrow()));
    let weak = ui.as_weak();
    ui.on_configure_client(move |index| {
        let w = weak.unwrap();
        if w.get_configuring() >= 0 {
            return;
        }
        let Some(path) = executable_path(&w.get_path()) else {
            toast(&w, "请检查软件路径");
            w.set_toast_error(true);
            return;
        };
        w.set_configuring(index);
        let weak = w.as_weak();
        std::thread::spawn(move || {
            let result = client_setup::install(index, &path);
            let _ = weak.upgrade_in_event_loop(move |w| {
                w.set_configuring(-1);
                match result {
                    Ok(message) => toast(&w, message),
                    Err(message) => {
                        toast(&w, message);
                        w.set_toast_error(true);
                    }
                }
            });
        });
    });
    let weak = ui.as_weak();
    ui.on_copy(move |s, label| {
        let ok = arboard::Clipboard::new()
            .and_then(|mut cb| cb.set_text(s.to_string()))
            .is_ok();
        let message = if ok {
            format!("已复制{label}")
        } else {
            "剪贴板正忙，请重试".to_owned()
        };
        let w = weak.unwrap();
        toast(&w, &message);
        w.set_toast_error(!ok);
    });
    let weak = ui.as_weak();
    ui.on_new_seed(move || {
        let ui = weak.unwrap();
        match db(&root()).and_then(|c| fresh_seed(&c)) {
            Ok(value) => {
                ui.set_seed(value.to_string().into());
                ui.set_notice("".into());
            }
            Err(e) => ui.set_notice(e.to_string().into()),
        }
    });
    let baseline = Rc::new(std::cell::Cell::new(None));
    let opened = baseline.clone();
    let weak = ui.as_weak();
    ui.on_open_editor(move |d, i| {
        let w = weak.unwrap();
        match editor(&w, d, i) {
            Ok(version) => opened.set(Some(version)),
            Err(e) => {
                opened.set(None);
                w.set_dialog(0);
                toast(&w, &e.to_string());
                w.set_toast_error(true);
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_parse_proxy(move |s| {
        let w = weak.unwrap();
        if s.trim().is_empty() {
            w.set_notice("".into());
            return;
        }
        match proxy::Address::parse(&s) {
            Ok(p) => {
                set_address(&w, p);
                w.set_notice("已解析，可手动调整后保存。".into());
            }
            Err(e) => {
                set_address(&w, proxy::Address::default());
                w.set_notice(e.to_string().into());
            }
        }
    });
    let weak = ui.as_weak();
    ui.on_test_proxy(move || {
        let w = weak.unwrap();
        match address(&w) {
            Err(e) => w.set_notice(e.to_string().into()),
            Ok(p) => {
                let target = w.get_target().to_string();
                let weak = w.as_weak();
                w.set_testing(true);
                w.set_notice("".into());
                std::thread::spawn(move || {
                    let msg = match p.test() {
                        Ok(v) => format!("出口 IP  {}", string(&v["ip"])),
                        Err(e) => e.to_string(),
                    };
                    let _ = weak.upgrade_in_event_loop(move |w| {
                        w.set_testing(false);
                        if w.get_dialog() == 2
                            && w.get_target().as_str() == target
                            && address(&w).is_ok_and(|a| a.encoded().ok() == p.encoded().ok())
                        {
                            w.set_notice(msg.into());
                        }
                    });
                });
            }
        }
    });
    enum Task {
        Create,
        Start(i64),
        Select(i64),
        Save(Value, [u8; 32]),
    }
    let (tx, rx) = mpsc::channel();
    let create = tx.clone();
    let weak = ui.as_weak();
    ui.on_create_profile(move || {
        let w = weak.unwrap();
        if !w.get_saving() && create.send(Task::Create).is_ok() {
            w.set_toast("".into());
            w.set_saving(true);
        }
    });
    let start = tx.clone();
    let weak = ui.as_weak();
    ui.on_start_profile(move |key| {
        let w = weak.unwrap();
        if w.get_saving() || w.get_target() != key {
            return;
        }
        let Ok(id) = key.parse::<i64>() else { return };
        if start.send(Task::Start(id)).is_ok() {
            w.set_toast("".into());
            w.set_dialog(6);
            w.set_saving(true);
        }
    });
    let choose = tx.clone();
    let weak = ui.as_weak();
    ui.on_choose(move |i| {
        let w = weak.unwrap();
        w.set_selection(i);
        w.set_logs(model(vec![]));
        let id = w
            .get_profiles()
            .row_data(i as usize)
            .and_then(|p| p.key.parse().ok())
            .unwrap_or_default();
        let _ = choose.send(Task::Select(id));
    });
    let weak = ui.as_weak();
    ui.on_save(move || {
        let w = weak.unwrap();
        if w.get_saving() || w.get_testing() {
            return;
        }
        let Some(version) = baseline.get() else { return };
        match request(&w) {
            Ok(a) => {
                if tx.send(Task::Save(a, version)).is_ok() {
                    if w.get_dialog() == 2 {
                        w.set_notice("正在检测出口 IP…".into());
                    }
                    w.set_saving(true);
                }
            }
            Err(e) => w.set_notice(e.to_string().into()),
        }
    });
    let (out, updates) = mpsc::channel();
    let (progress, changes) = mpsc::channel();
    std::thread::spawn(move || {
        let mut sys = System::new();
        let mut watcher = None;
        let mut creating = false;
        let mut selected = 0;
        let mut prepared = false;
        let mut task = None;
        loop {
            let mut saved = false;
            let writing = matches!(&task, Some(Task::Create | Task::Start(_) | Task::Save(_, _)));
            let result = (|| -> Result<Value> {
                if !prepared {
                    bundle::prepare()?;
                    let c = Connection::open_with_flags(
                        root().join("browser.db"),
                        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
                    )?;
                    c.busy_timeout(Duration::from_millis(25))?;
                    watcher = Some(c);
                    prepared = true;
                }
                match task.take() {
                    Some(Task::Select(id)) => selected = id,
                    Some(Task::Start(id)) => {
                        runtime::start_gui(&mut db(&root())?, id)?;
                        selected = id;
                        saved = true;
                    }
                    Some(Task::Create) => {
                        let mut c = db(&root())?;
                        let (id, _) = provision::create(&mut c, &Value::Null)?;
                        selected = id;
                        saved = true;
                    }
                    Some(Task::Save(a, version)) => {
                        let id = a["id"].as_i64().unwrap_or_default();
                        let delete = a["action"] == "delete";
                        store(a, version)?;
                        if delete && selected == id {
                            selected = 0
                        } else if !delete {
                            selected = id
                        }
                        saved = true;
                    }
                    None => {}
                }
                snapshot(&mut sys, &exe, selected)
            })()
            .map_err(|e| e.to_string());
            if out.send((result, selected, saved, writing)).is_err() {
                break;
            }
            // Check only the indexed marker between normal four-second snapshots.
            let deadline = std::time::Instant::now() + Duration::from_secs(4);
            loop {
                if let Some(active) = watcher.as_ref().and_then(|c| mcp_creating(c).ok()) {
                    if active != creating {
                        creating = active;
                        if progress.send(active).is_err() {
                            return;
                        }
                        if !active {
                            break; // Refresh the environment list immediately.
                        }
                    }
                }
                let left = deadline.saturating_duration_since(std::time::Instant::now());
                if left.is_zero() {
                    break;
                }
                match rx.recv_timeout(left.min(Duration::from_millis(250))) {
                    Ok(t) => {
                        task = Some(t);
                        break;
                    }
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(_) => return,
                }
            }
        }
    });
    let weak = ui.as_weak();
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(180),
        move || {
            preview();
            if let Some(active) = changes.try_iter().last() {
                weak.unwrap().set_mcp_creating(active);
            }
            let Ok((result, selected, saved, writing)) = updates.try_recv() else {
                return;
            };
            let key: SharedString = selected.to_string().into();
            let w = weak.unwrap();
            let s = match result {
                Ok(s) => s,
                Err(e) => {
                    // An older refresh error must not unlock an in-flight save.
                    if w.get_saving() && !writing {
                        return;
                    }
                    w.set_saving(false);
                    if w.get_dialog() == 6 {
                        w.set_dialog(0);
                    }
                    if saved {
                        w.set_dialog(0);
                        w.set_raw("".into());
                        w.set_password("".into());
                        toast(&w, "已保存，界面刷新失败");
                        w.set_toast_error(true);
                        return;
                    }
                    let e = e.as_str();
                    if w.get_dialog() == 0 {
                        toast(&w, e);
                        w.set_toast_error(true);
                    } else {
                        w.set_notice(e.into());
                    }
                    return;
                }
            };
            let old = w
                .get_profiles()
                .row_data(w.get_selection() as usize)
                .map(|p| p.key)
                .unwrap_or_default();
            let desired = if saved { key.clone() } else { old };
            let data = |k: &str| s[k].as_array().map(Vec::as_slice).unwrap_or_default();
            let profiles: Vec<_> = data("environments")
                .iter()
                .map(|e| profile(e, &regions))
                .collect();
            let index = profiles
                .iter()
                .position(|p| p.key == desired)
                .map_or(-1, |i| i as i32);
            w.set_profiles(model(profiles));
            w.set_selection(index);
            if desired == key || index < 0 {
                w.set_logs(model(
                    data("log")
                        .iter()
                        .map(|e| Entry {
                            time: string(&e["at"])
                                .split_whitespace()
                                .last()
                                .unwrap_or("")
                                .into(),
                            tool: string(&e["tool"]).into(),
                            bad: e["bad"] == 1,
                        })
                        .collect(),
                ));
            }
            w.set_connected(data("clients").len() as i32);
            let mut active = [false; 3];
            for client in data("clients") {
                let n = string(&client["name"]).to_lowercase();
                active[0] |= n.contains("codex");
                active[1] |= n.contains("claude");
                active[2] |= n.contains("antigravity") || n == "agy" || n == "agy.exe";
            }
            *states.borrow_mut() = active;
            commands(&w, &w.get_path(), &active);
            w.set_cpu(string(&s["cpu"]).into());
            w.set_memory(string(&s["memory"]).into());
            w.set_disk(string(&s["disk"]).into());
            if saved {
                let message = match w.get_dialog() {
                    6 => Some("已运行环境"),
                    3 => Some("已停止环境"),
                    4 => Some("已删除环境"),
                    2 if index >= 0 && w.get_profiles().row_data(index as usize)
                        .is_some_and(|p| p.pending) => Some("已保存，重启环境生效"),
                    2 => Some("已保存代理"),
                    0 => {
                        w.set_page(0);
                        None
                    }
                    _ => Some("已保存环境"),
                };
                w.set_saving(false);
                w.set_dialog(0);
                w.set_password("".into());
                w.set_raw("".into());
                if let Some(message) = message {
                    toast(&w, message);
                }
            }
            w.set_ready(true);
        },
    );
    ui.run()?;
    Ok(())
}
