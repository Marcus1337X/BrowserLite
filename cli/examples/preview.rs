use slint::{ComponentHandle, ModelRc, VecModel};
slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = Monitor::new()?;
    ui.set_ready(true);
    ui.set_message("".into());
    ui.set_kernel("150.0.7871.186".into());
    ui.set_total(4);
    ui.set_running(1);
    ui.set_limit(1);
    ui.set_connected(1);
    ui.set_updated("16:28:03".into());
    ui.set_cpu("2.8%".into());
    ui.set_memory("386 MiB".into());
    ui.set_disk("1.2 GiB".into());
    ui.set_codex(
        "[mcp_servers.BrowserLite]\ncommand = 'C:\\Tools\\BrowserLite.exe'\nargs = ['--mcp']"
            .into(),
    );
    let profiles = ["默认环境", "页面兼容性测试", "资料检索", "开发调试"]
        .iter()
        .enumerate()
        .map(|(i, label)| Profile {
            key: (120785 + i).to_string().into(),
            label: (*label).into(),
            subtitle: format!(
                "ID  {}   ·   {}",
                120785 + i,
                ["个人", "测试", "工作", "测试"][i]
            )
            .into(),
            address: "203.0.113.20".into(),
            region: "新加坡".into(),
            network: "自动匹配成功".into(),
            network_state: "已匹配".into(),
            checked: "12-25 16:28".into(),
            primary: i == 0,
            running: i == 0,
            proxy: if i == 1 { "127.0.0.1:8080" } else { "直连" }.into(),
            mode: ["随机指纹", "自定义", "默认", "随机指纹"][i].into(),
            cores: "8".into(),
            kernel: "150.0.7871.186".into(),
            platform: "Windows 11".into(),
            viewport_label: "窗口与缩放".into(),
            language_label: "语言与时区".into(),
            viewport: "1440 × 900  /  100%".into(),
            language: "en-SG  /  Asia/Singapore".into(),
            recent: ["12-25 16:28", "12-25 09:52", "12-23 18:06", "尚未使用"][i].into(),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let first = profiles[0].clone();
    ui.set_profiles(ModelRc::new(VecModel::from(profiles)));
    let entries = |rows: Vec<(&str, &str, &str, &str)>| {
        ModelRc::new(VecModel::from(
            rows.into_iter()
                .map(|(label, info, value, note)| Entry {
                    label: label.into(),
                    info: info.into(),
                    value: value.into(),
                    note: note.into(),
                    ..Default::default()
                })
                .collect::<Vec<_>>(),
        ))
    };
    ui.set_processes(entries(vec![
        ("BrowserLite.exe", "PID  4120", "0.1% CPU", "26 MiB"),
        ("chrome.exe", "PID  7120", "2.7% CPU", "360 MiB"),
    ]));
    ui.set_stats(entries(vec![(
        "agent_browser_open",
        "",
        "12 次",
        "12-25 16:28",
    )]));
    ui.set_clients(entries(vec![(
        "MCP 客户端",
        "PID  4120",
        "已连接",
        "12-25 16:27",
    )]));
    ui.set_logs(entries(vec![(
        "agent_browser_open",
        "ID  120785",
        "成功",
        "12-25 16:28",
    )]));
    std::fs::create_dir_all("preview")?;
    ui.show()?;
    let weak = ui.as_weak();
    let mut i = 0;
    let mut entered = None::<std::time::Instant>;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(500),
        move || {
            let ui = weak.unwrap();
            if i == 6 {
                let start = entered.get_or_insert_with(|| {
                    ui.window()
                        .dispatch_event(slint::platform::WindowEvent::PointerMoved {
                            position: slint::LogicalPosition::new(652., 27.),
                        });
                    std::time::Instant::now()
                });
                let elapsed = start.elapsed().as_millis();
                if elapsed < 2900 {
                    assert!(ui.get_active_tip().is_empty(), "hint appeared too early");
                }
                if elapsed < 3300 {
                    return;
                }
                assert!(ui.get_active_tip().contains("种子"), "missing delayed hint");
            }
            if i == 7 {
                assert!(
                    ui.get_active_tip().is_empty(),
                    "hint persisted after pointer exit"
                );
                println!("Delayed hint verified before, during, and after hover");
                slint::quit_event_loop().unwrap();
                return;
            }
            let pixels = ui.window().take_snapshot().unwrap();
            image::save_buffer(
                format!("preview/{i}.png"),
                pixels.as_bytes(),
                pixels.width(),
                pixels.height(),
                image::ColorType::Rgba8,
            )
            .unwrap();
            i += 1;
            if i == 7 {
                ui.window()
                    .dispatch_event(slint::platform::WindowEvent::PointerExited);
            } else if i == 6 {
                ui.set_dialog_title("".into());
            } else if i == 5 {
                ui.set_facts(ModelRc::new(VecModel::from(
                    [
                        ("指纹概览", ""),
                        ("指纹模式", "随机指纹"),
                        ("指纹种子", "1037915489"),
                        ("内核版本", "150.0.7871.186"),
                        ("页面实测", ""),
                        ("采集时间", "12-25 16:28"),
                        ("系统平台", "Windows"),
                        ("浏览器", "Chromium 150"),
                        ("逻辑处理器", "8"),
                        ("窗口", "1440 × 900"),
                        ("缩放", "100%"),
                        ("首选语言", "en-SG"),
                        ("UA", "Chrome 150 · Windows"),
                        ("平台 / 系统版本", "Win32  /  15"),
                        ("架构 / 位数", "x86  /  64"),
                        ("设备", "桌面设备"),
                        ("内存 (GiB) / 触控点", "8  /  0"),
                        ("WoW64", "否"),
                        ("显卡厂商", "Intel"),
                        ("渲染器", "Intel UHD Graphics"),
                        ("WebGL", "WebGL 2.0"),
                        ("屏幕 / 方向", "1920 × 1080  /  横屏"),
                        ("可用区域 / 视口", "1920 × 1040  /  1440 × 812"),
                        ("色深 / 像素深度", "24  /  24"),
                        ("配色偏好", "浅色"),
                        ("语言列表 / 时区", "en-SG  /  Asia/Singapore"),
                        ("WebRTC / Cookie", "可用  /  允许"),
                        ("PDF", "是"),
                        ("网络与地区", ""),
                        ("代理", "直连"),
                        ("出口 IP", "203.0.113.20"),
                        ("地区", "新加坡"),
                        ("检测结果", "自动匹配成功"),
                        ("环境信息", ""),
                        ("分组", "个人"),
                        ("标签", "工作"),
                        ("备注", "默认环境"),
                    ]
                    .into_iter()
                    .map(|(k, v)| Fact {
                        caption: k.into(),
                        content: v.into(),
                        section: v.is_empty(),
                    })
                    .collect::<Vec<_>>(),
                )));
                ui.set_dialog_title("默认环境   /   120785".into());
            } else if i == 4 {
                ui.set_page(0);
                ui.set_total(1);
                ui.set_profiles(ModelRc::new(VecModel::from(vec![first.clone()])));
                ui.window().set_size(slint::LogicalSize::new(760., 462.));
            } else {
                ui.set_page(i);
            }
        },
    );
    slint::run_event_loop()?;
    Ok(())
}
