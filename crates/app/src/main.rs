// A window, and no console beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use app::{
    App, Desk, Words,
    desk::{bar::Frame, login::ALONE, opening},
    folder,
    notices::system,
};
#[cfg(windows)]
use eframe::Error;
use eframe::{NativeOptions, Renderer};
use std::env;

fn main() -> anyhow::Result<()> {
    let alone = env::args_os().any(|given| given == ALONE);
    // Another window has this folder, and shows itself.
    let Some(desk) = Desk::open(folder()?, alone) else { return Ok(()) };
    #[cfg(target_os = "linux")]
    app::desk::keyboard::bring();
    let last = opening::Place::last(&desk.folder);
    let opens = |renderer| {
        let viewport = opening::window(last).with_active(!alone);
        let options = NativeOptions { viewport, renderer, ..NativeOptions::default() };
        let mut own = desk.clone();
        eframe::run_native(
            "boite",
            options,
            Box::new(move |cc| {
                if let Some(window) = cc.winit_window() {
                    opening::fit(window, last);
                    if own.frame == Frame::Ours && window.is_decorated() {
                        // The desktop insists on its own.
                        own.frame = Frame::System;
                    }
                }
                #[cfg(target_os = "linux")]
                app::desk::shade::follow(&cc.egui_ctx, zbus::blocking::connection::Builder::session());
                Ok(Box::new(App::on(&cc.egui_ctx, own, Words::of_system())?.telling(system::desk())))
            }),
        )
    };
    let shown = opens(Renderer::Glow);
    // Windows alone has an OpenGL too old to draw with: the driver of a graphics card brings another, which a virtual
    // machine and many remote sessions lack. Its Direct3D draws anywhere, by the processor if it has to.
    #[cfg(windows)]
    let shown = shown.or_else(|error| match error {
        Error::Glutin(_) | Error::NoGlutinConfigs(..) | Error::OpenGL(_) => opens(Renderer::Wgpu),
        error => Err(error),
    });
    // Nobody reads what a window prints.
    shown.map_err(|error| desk.fails(error))?;
    desk.hand_over();
    Ok(())
}
