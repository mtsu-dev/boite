//! What is behind the window, where its system has something to put there. The compositor of a test only says what it was
//! asked for.

use super::{Core, Window, desk::window};
use app::{
    Desk,
    desk::material::{Glass, Material},
};
use eframe::App as _;
use egui::{Color32, Shape, accesskit::Role};
use egui_kittest::kittest::Queryable;
use serde_json::{Value, json};
use std::{
    fs,
    sync::{Arc, Mutex},
};

/// What the compositor was asked for: each material, and whether the window was dark.
type Asked = Arc<Mutex<Vec<(Material, bool)>>>;

/// A window on this build of Windows, whose compositor takes what this says.
fn glazed(core: &Core, build: u32, takes: fn(Material) -> bool) -> (Window<'static>, Asked) {
    let asked = Asked::default();
    let hears = asked.clone();
    let glass = Glass::new(build, move |material, dark| {
        hears.lock().unwrap().push((material, dark));
        if takes(material) { Ok(()) } else { Err("it has another".into()) }
    });
    (window(Desk { glass, ..Desk::plain(core.folder.join("data")) }, "en"), asked)
}

impl Window<'_> {
    /// How much each of the grounds that are as large as a page hides, and how much of a frame is there before them.
    fn grounds(&self) -> (Vec<u8>, f32) {
        let large = |shape: &egui::epaint::ClippedShape| match &shape.shape {
            Shape::Rect(rect) if rect.rect.width() > 700.0 && rect.rect.height() > 600.0 => Some(rect.fill.a()),
            _ => None,
        };
        let shapes = self.harness.output().shapes.iter().filter_map(large).filter(|ink| *ink > 0).take(2).collect();
        let visuals = self.harness.ctx.global_style().visuals.clone();
        (shapes, self.harness.state().clear_color(&visuals)[3])
    }
}

const CLEAR: (&[u8], f32) = (&[204, 230], 0.0);
const OPAQUE: (&[u8], f32) = (&[255, 255], 1.0);

#[track_caller]
fn has(window: &mut Window, (grounds, before): (&[u8], f32)) {
    // A choice is kept at the end of a frame, and drawn in the one after.
    window.harness.step();
    let found = window.grounds();
    assert_eq!((&*found.0, found.1), (grounds, before));
}

#[test]
fn a_person_chooses_what_is_behind_the_window() {
    let Some(core) = Core::paced("glass", 0) else { return };
    let (mut window, asked) = glazed(&core, 26300, |_| true);
    window.page("Appearance");
    window.see("The desktop shows through the window, blurred.");
    window.picks(Role::RadioButton, "Dark");
    core.keeps(|kept| kept["look"]["theme"] == "dark");
    window.wait();
    has(&mut window, CLEAR);
    window.picks(Role::RadioButton, "Solid");
    core.keeps(|kept| kept["look"]["glass"] == "solid");
    window.see("One flat color, the lightest on the computer.");
    has(&mut window, OPAQUE);
    // The window draws itself again by itself until then.
    window.until("nothing behind it", |_| asked.lock().unwrap().last() == Some(&(Material::Solid, true)));
    window.picks(Role::RadioButton, "Mica");
    core.keeps(|kept| kept["look"]["glass"] == "mica");
    window.see("The window takes a tint of your wallpaper.");
    has(&mut window, CLEAR);
    // The backdrop is as light as the window over it.
    window.picks(Role::RadioButton, "Light");
    core.keeps(|kept| kept["look"]["theme"] == "light");
    window.wait();
    has(&mut window, CLEAR);
    let asked = asked.lock().unwrap();
    assert_eq!(asked[0].0, Material::Acrylic, "that of a person who chose none");
    assert_eq!(asked[asked.len() - 3..], [(Material::Solid, true), (Material::Mica, true), (Material::Mica, false)]);
}

/// A menu is read on its own ground: nothing of the desktop is behind its words.
#[test]
fn what_is_over_the_page_hides_it() {
    let Some(core) = Core::paced("glass-menu", 0) else { return };
    let (window, _) = glazed(&core, 26300, |_| true);
    let fill = window.harness.ctx.global_style().visuals.window_fill;
    assert_eq!(fill.a(), 255);
    let plain = core.window();
    assert_ne!(fill, plain.harness.ctx.global_style().visuals.window_fill);
}

#[test]
fn a_system_without_a_material_has_no_choice_and_an_opaque_window() {
    let Some(core) = Core::paced("no-glass", 0) else { return };
    for (build, refuses) in [(19045, false), (26300, true)] {
        let (mut window, asked) = glazed(&core, build, |_| false);
        window.page("Appearance");
        window.see("Chat width");
        has(&mut window, OPAQUE);
        assert_eq!(window.harness.query_by_label("Window material").is_some(), refuses, "{build}");
        assert_eq!(asked.lock().unwrap().is_empty(), !refuses, "{build}");
    }
    let diary = fs::read_to_string(core.folder.join("data/logs/shell.0.ndjson")).unwrap();
    assert!(diary.contains("no material is behind the window: it has another"), "{diary}");
}

#[test]
fn the_choice_that_waited_for_the_window_is_taken_once() {
    let Some(core) = Core::paced("glass-carried", 0) else { return };
    let data = core.folder.join("data");
    let waits = data.join("window-carried.json");
    fs::write(&waits, json!({ "boite.glass": "mica", "boite.core": "a core" }).to_string()).unwrap();
    assert!(data.join("window.json").exists(), "it opened before");

    let (mut window, asked) = glazed(&core, 26300, |_| true);
    assert_eq!(asked.lock().unwrap()[0].0, Material::Mica);
    assert_eq!(core.kept()["look"]["glass"], "mica");
    let left: Value = serde_json::from_slice(&fs::read(&waits).unwrap()).unwrap();
    assert_eq!(left, json!({ "boite.core": "a core" }), "the rest waits on");
    window.page("Appearance");
    window.picks(Role::RadioButton, "Solid");
    core.keeps(|kept| kept["look"]["glass"] == "solid");
    drop(window);

    let (mut window, asked) = glazed(&core, 26300, |_| true);
    assert_eq!(asked.lock().unwrap()[0].0, Material::Solid, "what the person chose since stays");
    has(&mut window, OPAQUE);
    assert_ne!(window.harness.ctx.global_style().visuals.panel_fill, Color32::TRANSPARENT);
}
