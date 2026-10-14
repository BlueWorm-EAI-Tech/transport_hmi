#![forbid(unsafe_code)]
#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

mod model;
mod network;
mod protocol;
mod ui;

fn main() -> eframe::Result {
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_title("搬运机器人 控制端")
            .with_app_id("transport_hmi")
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size(ui::MIN_WINDOW_SIZE),
        renderer: eframe::Renderer::Glow,
        ..Default::default()
    };
    eframe::run_native(
        "transport_hmi",
        options,
        Box::new(|cc| Ok(Box::new(ui::HmiApp::new(cc)?))),
    )
}
