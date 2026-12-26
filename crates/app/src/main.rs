// A window, and no console beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use app::{
    App, Desk, Words,
    desk::{bar::Frame, login::ALONE, opening},
    folder,
    notices::system,
};
use eframe::{NativeOptions, Renderer};
use std::env;

fn main() -> anyhow::Result<()> {
    let alone = env::args_os().any(|given| given == ALONE);
    // Another window has this folder, and shows itself.
    let Some(desk) = Desk::open(folder()?, alone) else { return Ok(()) };
    let viewport = opening::window().with_active(!alone);
    let options = NativeOptions { viewport, renderer: Renderer::Glow, ..NativeOptions::default() };
    let mut own = desk.clone();
    let shown = eframe::run_native(
        "boite",
        options,
        Box::new(|cc| {
            if let Some(window) = cc.winit_window() {
                opening::fit(window);
                if own.frame == Frame::Ours && window.is_decorated() {
                    // The desktop insists on its own.
                    own.frame = Frame::System;
                }
            }
            Ok(Box::new(App::on(&cc.egui_ctx, own, Words::of_system())?.telling(system::desk())))
        }),
    );
    // Nobody reads what a window prints.
    shown.map_err(|error| desk.fails(error))
}
