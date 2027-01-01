// A window, and no console beside it.
#![cfg_attr(windows, windows_subsystem = "windows")]

use app::{
    App, Desk, Words,
    desk::{bar::Frame, failure, login::ALONE, material, opening},
    folder,
    notices::system,
};
use eframe::NativeOptions;
#[cfg(not(windows))]
use eframe::Renderer;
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
    let opens = |renderer, tuned: fn(NativeOptions) -> NativeOptions| {
        let viewport = opening::window(last).with_active(!alone);
        let options = tuned(material::opens(NativeOptions { viewport, renderer, ..NativeOptions::default() }));
        let (mut own, is_there) = (desk.clone(), &is_there);
        eframe::run_native(
            "boite",
            options,
            Box::new(move |cc| {
                #[cfg(windows)]
                {
                    app::desk::rows::keep();
                    app::desk::dragged::follow();
                    app::desk::card::note(&own.folder, cc);
                }
                if let Some(window) = cc.winit_window() {
                    // Under Wayland its first frame waits until it is asked for: nobody sees it come and go.
                    #[cfg(target_os = "linux")]
                    if alone {
                        window.set_visible(false);
                    }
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
        #[cfg(windows)]
        let shown = app::desk::card::draws(&desk.folder, &is_there, opens);
        #[cfg(not(windows))]
        let shown = opens(Renderer::Glow, std::convert::identity);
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
