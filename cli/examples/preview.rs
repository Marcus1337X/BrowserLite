use slint::{ComponentHandle, ModelRc, VecModel};
slint::include_modules!();

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = Monitor::new()?;
    ui.set_ready(true);
    ui.set_message("".into());

    ui.set_total(4);
    ui.set_running(1);

    ui.set_connected(1);
    ui.set_updated("16:28:03".into());
    ui.set_cpu("2.8%".into());
    ui.set_memory("386 MiB".into());
    ui.set_disk("1.2 GiB".into());
    ui.set_codex(
        "[mcp_servers.BrowserLite]\ncommand = 'C:\\Tools\\BrowserLite.exe'\nargs = ['--mcp']"
            .into(),
    );
    let profiles = ["默认环境", "页面测试", "资料检索", "开发调试"]
        .iter().enumerate().map(|(i,label)| {
            let key=(120785+i).to_string();
            let mut left=vec![];
            let mut right=vec![];
            let mut details=String::new();
            let mut add=|kind:i32,heading:&str, fields:&[(&str,&str)]|{
                let mut rows=vec![];
                details.push_str(&format!("{heading}\n"));
                for &(caption,content) in fields {
                    details.push_str(&format!("{caption}    {content}\n"));
                    rows.push(Fact{caption:caption.into(),content:content.into()});
                }
                let side=if kind%2==0 {&mut left} else {&mut right};
                side.push(Group{kind,heading:heading.into(),rows:ModelRc::new(VecModel::from(rows))});
            };
            add(0,"基础信息",&[("环境编号",&key),("指纹种子","1037915489"),("内核版本","159.0.8154.58")]);
            add(1,"系统",&[("操作系统","Windows"),("User-Agent","Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"),("平台","Win32")]);
            add(2,"硬件",&[("CPU 核心数","8"),("设备内存","8 GiB")]);
            add(3,"显示",&[("屏幕分辨率","1920 × 1080"),("可用区域","1920 × 1040"),("DPR","1")]);
            add(4,"GPU",&[("WebGL Vendor","Google Inc. (Intel)"),("Renderer","Intel UHD Graphics 630")]);
            add(5,"音频",&[("采样率","48000 Hz"),("通道数量","2")]);
            add(6,"区域",&[("时区","Asia/Singapore"),("语言","en-SG")]);
            if i==0 { add(7,"运行环境",&[("Headless","是"),("启动时间","2026-12-25 16:28:03")]); }
            Profile{key:key.into(),label:(*label).into(),primary:i==0,running:i==0,pending:false,left_groups:ModelRc::new(VecModel::from(left)),right_groups:ModelRc::new(VecModel::from(right)),details:details.into()}
        }).collect::<Vec<_>>();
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
                ui.set_showing_profile(true);
                ui.set_dialog_body(first.details.clone());
                ui.set_dialog_title("默认环境   /   120785".into());
            } else if i == 4 {
                ui.set_page(0);
                ui.set_selection(0);
                ui.set_show_logs(false);
                ui.set_total(1);
                ui.set_profiles(ModelRc::new(VecModel::from(vec![first.clone()])));
                ui.window().set_size(slint::LogicalSize::new(760., 462.));
            } else {
                ui.set_page(if i == 2 { 1 } else { 0 });
                ui.set_show_logs(i == 3);
                if i == 1 {
                    ui.set_selection(1);
                }
            }
        },
    );
    slint::run_event_loop()?;
    Ok(())
}
