//! The pictures that are written as shapes: a person sees them where they see any other, as sharp near as far.

use super::{Core, Window};
use app::App;
use egui::{Key, Modifiers, Rect, Shape, accesskit::Role, epaint::ClippedShape, vec2};
use egui_kittest::{Harness, kittest::Queryable};
use std::fs;

const UNSEEN: &str = "This picture cannot be shown here.";

/// A map of 400 by 200, and one that nobody can draw: its groups are 10,000 within one another.
fn maps(core: &Core) {
    let svg =
        |inside: &str| format!("<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"400\" height=\"200\">{inside}</svg>");
    let map = "<rect width=\"400\" height=\"200\" fill=\"#285aa0\"/><text x=\"20\" y=\"40\">Bikes</text>";
    let deep = format!("{}{}", "<g>".repeat(10_000), "</g>".repeat(10_000));
    for (name, inside) in [("map.svg", map), ("city.svg", map), ("deep.svg", &deep)] {
        fs::write(core.folder.join("site").join(name), svg(inside)).unwrap();
    }
}

/// Where a picture is, and not its tile under the answer.
fn place(window: &Harness<App>, name: &str) -> Option<Rect> {
    let all = window.query_all_by_role_and_label(Role::Button, name).map(|one| one.rect());
    all.max_by(|one, other| one.area().total_cmp(&other.area()))
}

/// Waits until what is in view of one is drawn again, for the pixels it has there.
fn sharp(window: &mut Window) {
    window.until("a part drawn again", |window| {
        let textures = window.ctx.tex_manager();
        textures.read().allocated().any(|(_, one)| one.name == "near")
    });
}

#[test]
fn a_picture_of_shapes_is_seen_in_its_answer() {
    let Some(core) = Core::paced("shapes", 0) else { return };
    maps(&core);
    let run = "/run boite attach map.svg\n/run boite attach deep.svg\n/tool ok";
    core.conversation("What it drew", &format!("{run}\nThe city:\n\n![The city](city.svg)\n\nThat is all."));
    core.conversation("What it wrote", "Nothing is drawn here.");
    let mut window = core.window();
    // Tall enough for all of it: one that nobody saw yet, over or under what is in view, is not drawn.
    window.harness.set_size(vec2(1280.0, 2000.0));
    // Who looks elsewhere for a moment finds all of it as it was.
    for _ in 0..3 {
        window.click("What it drew");
        for name in ["map.svg", "city.svg"] {
            // At its own size, which nothing said before it was drawn.
            window.until(name, |window| place(window, name).is_some_and(|place| place.size() == vec2(400.0, 200.0)));
        }
        // The other one is a file as any that is no picture, and says why.
        window.see(UNSEEN);
        window.see("Open deep.svg");
        window.see("Worked for");
        window.harness.set_size(vec2(1280.0, 800.0));
        window.click("What it wrote");
        window.see("Nothing is drawn here.");
        // Its pictures are let go meanwhile, and one that is out of view later is not asked for again.
        window.harness.run_steps(130);
    }
}

#[test]
fn a_picture_of_shapes_is_as_sharp_near() {
    let Some(core) = Core::paced("shapes-near", 0) else { return };
    maps(&core);
    // Once the turn is over, the map stays under the answer.
    core.rests(core.conversation("What it drew", "/run boite attach map.svg\nHere it is."));
    let mut window = core.window();
    window.click("What it drew");
    window.until("the map", |window| place(window, "map.svg").is_some_and(|place| place.size() == vec2(400.0, 200.0)));
    window.hit("the map", |window| place(window, "map.svg"));
    window.see("400 × 200");
    for _ in 0..4 {
        window.click("Zoom in");
    }
    sharp(&mut window);
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Zoom in");
}

#[test]
fn a_picture_of_shapes_is_seen_in_the_panel() {
    let Some(core) = Core::paced("shapes-panel", 0) else { return };
    maps(&core);
    core.conversation("Look at it", "Here");
    let mut window = core.window();
    window.click("Look at it");
    window.key(Modifiers::COMMAND | Modifiers::SHIFT, Key::F);
    window.click("map.svg");
    window.see("The picture of this file");
    // What can be seen through is on a board of squares.
    window.until("the board", |window| {
        let textures = window.ctx.tex_manager();
        textures.read().allocated().any(|(_, one)| one.name == "board")
    });
    window.until("its size", |window| {
        let is_it = |one: &ClippedShape| matches!(&one.shape, Shape::Text(one) if one.galley.text() == "400 x 200");
        window.output().shapes.iter().any(is_it)
    });
    // It fills the room, where another picture stays at its size, and is drawn again once it is nearer.
    window.click("1:1");
    for _ in 0..9 {
        window.click("Zoom in");
    }
    sharp(&mut window);
}
