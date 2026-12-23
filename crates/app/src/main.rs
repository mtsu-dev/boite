#![cfg_attr(windows, windows_subsystem = "windows")]

use app::{App, Words, folder};
use eframe::{NativeOptions, Renderer, egui::ViewportBuilder};

fn main() -> eframe::Result {
    let options = NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("Boite")
            .with_app_id("boite")
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([720.0, 480.0]),
        renderer: Renderer::Glow,
        ..NativeOptions::default()
    };
    eframe::run_native(
        "boite",
        options,
        Box::new(|cc| Ok(Box::new(App::new(&cc.egui_ctx, folder()?, Words::of_system())?))),
    )
}
