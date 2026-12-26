use slint::{ComponentHandle, ModelRc, VecModel};
slint::include_modules!();

fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let ui = Monitor::new()?;
    ui.set_ready(true);
    ui.set_connected(1);
    ui.set_cpu("0.1%".into());
    ui.set_memory("43.0 MiB".into());
    ui.set_disk("998.2 MiB".into());
    let path = r"C:\Tools\BrowserLite.exe";
    ui.set_path(path.into());
    ui.set_clients(model(
        ["Codex", "Claude Code", "Antigravity"]
            .iter()
            .enumerate()
            .map(|(i, name)| Client {
                name: (*name).into(),
                connected: i == 0,
                command: format!(
                    "{} mcp add BrowserLite -- '{path}' --mcp",
                    ["codex", "claude", "agy"][i]
                )
                .into(),
            })
            .collect(),
    ));
    let groups=[
        vec![("操作系统","Windows"),("用户代理","Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36"),("系统平台","Win32")],
        vec![("屏幕像素","1920 × 1080"),("可用区域","1920 × 1032"),("像素倍率","1")],
        vec![("核心数量","8"),("运行内存","8 GiB"),("图形厂商","Google Inc. (NVIDIA)"),("图形渲染","ANGLE (NVIDIA, NVIDIA GeForce RTX 3060 Direct3D11 vs_5_0 ps_5_0, D3D11)")],
        vec![("所在地区","中国"),("系统时区","Asia/Shanghai"),("系统语言","zh-CN")],
    ].into_iter().enumerate().map(|(i,rows)|Group{kind:i as i32, rows:model(rows.into_iter().map(|(k,v)|Fact{caption:k.into(),content:v.into(),long:v.len()>32}).collect())}).collect();
    let flag = image::load_from_memory(include_bytes!("../ui/art/flags.png"))?
        .crop_imm(2098, 0, 40, 28)
        .to_rgba8();
    let pixels =
        slint::SharedPixelBuffer::<slint::Rgba8Pixel>::clone_from_slice(flag.as_raw(), 40, 28);
    ui.set_profiles(model(vec![Profile {
        region: Region {
            code: "CN".into(),
            label: "中国".into(),
            flag: slint::Image::from_rgba8(pixels),
        },
        key: "121639".into(),
        label: "环境 01".into(),
        seed: "216573909".into(),
        kernel: "159.0.8154.58".into(),
        groups: model(groups),
        ..Default::default()
    }]));
    ui.set_logs(model(vec![Entry {
        time: "09:54:39".into(),
        tool: "agent_browser_close".into(),
        bad: false,
    }]));
    std::fs::create_dir_all("preview")?;
    ui.show()?;
    let weak = ui.as_weak();
    let mut i = 0;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        std::time::Duration::from_millis(350),
        move || {
            let ui = weak.unwrap();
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
            match i {
                1 => ui.set_selection(0),
                2 => ui.set_page(1),
                3 => ui.set_page(2),
                4 => {
                    ui.set_page(0);
                    ui.set_dialog(1);
                    ui.set_name("环境 02".into());
                    ui.set_target("757599".into());
                    ui.set_seed("3576314130".into());
                }
                5 => ui.set_dialog(2),
                6 => {
                    ui.set_dialog(0);
                    ui.window().set_size(slint::LogicalSize::new(820., 560.));
                }
                _ => slint::quit_event_loop().unwrap(),
            }
        },
    );
    slint::run_event_loop()?;
    Ok(())
}
