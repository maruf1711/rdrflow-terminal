#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#![allow(unknown_lints, float_literal_f32_fallback)]
// the saved workspace is one large `json!`
#![recursion_limit = "256"]

mod alltick;
mod app;
mod binance;
mod bookstore;
mod brand;
mod calendar;
mod chart;
mod data;
mod exness;
mod feeds;
mod fmt;
mod icons;
mod indicators;
mod options;
mod panels;
mod pb;
mod rithmic;
mod secrets;
mod sessions;
mod telegram;
mod theme;
mod trade;
mod ui;
mod premindi;

const MIN_W: f32 = 1040.0;
const MIN_H: f32 = 640.0;

fn main() -> eframe::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let shot = args.iter().position(|a| a == "--screenshot").and_then(|i| args.get(i + 1)).map(std::path::PathBuf::from);

    let mut viewport = egui::ViewportBuilder::default().with_title(brand::APP_NAME).with_icon(std::sync::Arc::new(brand::window_icon())).with_inner_size([1600.0, 900.0]).with_min_inner_size([MIN_W, MIN_H]).with_decorations(false);
    if shot.is_some() {
        viewport = viewport.with_active(false);
        #[cfg(target_os = "windows")]
        {
            viewport = viewport.with_window_level(egui::WindowLevel::AlwaysOnBottom);
        }
    }
    #[allow(unused_mut)]
    let mut options = eframe::NativeOptions { viewport, ..Default::default() };
    #[cfg(target_os = "macos")]
    if shot.is_some() {
        use winit::platform::macos::EventLoopBuilderExtMacOS;
        options.event_loop_builder = Some(Box::new(|b| {
            b.with_activate_ignoring_other_apps(false);
        }));
    }
    eframe::run_native(brand::APP_NAME, options, Box::new(move |cc| Ok(Box::new(app::App::new(cc, shot)))))
}
