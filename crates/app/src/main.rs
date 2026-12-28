// A window, and no console beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use app::{
    App, Desk, Words,
    desk::{bar::Frame, failure, login::ALONE, material, opening},
    folder,
    notices::system,
};
#[cfg(windows)]
use eframe::Error;
use eframe::{NativeOptions, Renderer};
use std::{
    cell::Cell,
    env,
    panic::{AssertUnwindSafe, catch_unwind},
};

fn main() -> anyhow::Result<()> {
    let alone = env::args_os().any(|given| given == ALONE);
    // Another window has this folder, and shows itself.
    let Some(desk) = Desk::open(folder()?, alone) else { return Ok(()) };
    #[cfg(target_os = "linux")]
    app::desk::keyboard::bring();
    let last = opening::Place::last(&desk.folder);
    // Whether a window was there, whichever of the two drew it: that one comes back, and has what was being written.
    let is_there = Cell::new(false);
    let opens = |renderer| {
        let viewport = opening::window(last).with_active(!alone);
        let options = material::opens(NativeOptions { viewport, renderer, ..NativeOptions::default() });
        let (mut own, is_there) = (desk.clone(), &is_there);
        eframe::run_native(
            "boite",
            options,
            Box::new(move |cc| {
                #[cfg(windows)]
                app::desk::rows::keep();
                if let Some(window) = cc.winit_window() {
                    opening::fit(window, last);
                    own.glass = material::Glass::of(window, renderer);
                    if own.frame == Frame::Ours && window.is_decorated() {
                        // The desktop insists on its own.
                        own.frame = Frame::System;
                    }
                }
                #[cfg(target_os = "linux")]
                app::desk::shade::follow(&cc.egui_ctx, zbus::blocking::connection::Builder::session());
                let app = App::on(&cc.egui_ctx, own, Words::of_system())?.telling(system::desk());
                is_there.set(true);
                Ok(Box::new(app))
            }),
        )
    };
    // What breaks in a frame leaves the loop of the window, which cannot begin a second time here.
    let shown = catch_unwind(AssertUnwindSafe(|| {
        let shown = opens(Renderer::Glow);
        // Windows alone has an OpenGL too old to draw with: the driver of a graphics card brings another, which a virtual
        // machine and many remote sessions lack. Its Direct3D draws anywhere, by the processor if it has to.
        #[cfg(windows)]
        let shown = shown.or_else(|error| match error {
            Error::Glutin(_) | Error::NoGlutinConfigs(..) | Error::OpenGL(_) => opens(Renderer::Wgpu),
            error => Err(error),
        });
        shown
    }));
    let Ok(shown) = shown else {
        desk.comes_back();
        return Ok(());
    };
    if let Err(error) = &shown
        && is_there.get()
    {
        // The graphics card took its surface away: another process has a new one.
        failure::write(&desk.folder, &format!("the window could not go on: {error}"));
        desk.comes_back();
        return Ok(());
    }
    // Nobody reads what a window prints.
    shown.map_err(|error| desk.fails(error))?;
    desk.hand_over();
    Ok(())
}
