#![windows_subsystem = "windows"]

mod app;
mod driver;
mod font;
mod hotkey;
mod inject;
mod keys;
mod model;
mod player;
mod theme;
mod widgets;
mod window;

// 1ms 系统定时器精度：Sleep 不再被 15.6ms 粒度拖长，长延时也准
#[link(name = "winmm")]
extern "system" {
    fn timeBeginPeriod(period: u32) -> u32;
}

fn main() -> eframe::Result<()> {
    unsafe {
        timeBeginPeriod(1);
    }
    // 提权后的自身进程只做驱动启停，然后退出
    if let Some(code) = driver::run_cli() {
        std::process::exit(code);
    }
    // 内置的 interception.dll 释放到本地目录
    let _ = inject::bundled_dll();

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([505.0, 172.0])
            .with_min_inner_size([505.0, 172.0])
            .with_max_inner_size([505.0, 172.0])
            .with_resizable(false)
            .with_decorations(false)
            .with_title("RocoPilot · 点击模块"),
        ..Default::default()
    };

    eframe::run_native(
        "RocoPilot",
        options,
        Box::new(|cc| Ok(Box::new(app::App::new(cc)))),
    )
}
