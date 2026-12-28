//! What a person does with a film of a conversation: it plays where it stands, and large.

use super::{Core, STUCK, Window, read::apart};
use egui::{Event, Key, Modifiers, Rect, Vec2, accesskit::Role, pos2, vec2};
use egui_kittest::kittest::{self, NodeT, Queryable};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};

/// What the card says where the system reads no films.
const UNREAD: &str = "This computer cannot play this video here. Open it in another app.";
const LINE: &str = "Position in clip.mp4";

fn film(core: &Core, name: &str) {
    // A minute, so that no step of the test is late for the next.
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/films/minute.mp4");
    fs::copy(from, core.folder.join("site").join(name)).unwrap();
}

/// Where the last line of a film is: the one that is large is drawn after the other.
fn line(window: &egui_kittest::Harness<app::App>) -> Option<(f64, Rect)> {
    let line = window.query_all_by_role_and_label(Role::Slider, LINE).last()?;
    Some((line.accesskit_node().numeric_value()?, line.rect()))
}

fn second(window: &Window) -> f64 {
    line(&window.harness).expect("its line is there").0
}

/// Watches it go on until it is there, with a pointer that moves: under one that stands still its line goes away.
fn goes(window: &mut Window, what: &str, is_there: impl Fn(f64) -> bool) {
    let start = Instant::now();
    for nth in 0.. {
        if line(&window.harness).is_some_and(|(second, _)| is_there(second)) {
            return;
        }
        assert!(start.elapsed() < STUCK, "never seen: {what}");
        let film = window.harness.query_all_by_role_and_label(Role::Button, "Pause: clip.mp4").last();
        let at = film.map(|film| film.rect().center() + vec2((nth % 2) as f32, 0.0));
        if let Some(at) = at {
            window.harness.event(Event::PointerMoved(at));
        }
        window.harness.step();
        std::thread::sleep(Duration::from_millis(20));
    }
}

/// Whether the film shows its first picture, or why the system reads none.
fn opens(window: &mut Window) -> bool {
    window.until("its first picture, or a word on why not", |window| {
        line(window).is_some() || window.query_all_by_label_contains(UNREAD).next().is_some()
    });
    let plays = line(&window.harness).is_some();
    assert!(plays || !cfg!(windows), "Windows reads this film");
    if !plays {
        eprintln!("NOT TESTED, this system reads no films here: only its card");
    }
    plays
}

#[test]
fn a_person_plays_a_film_where_it_stands() {
    if !apart("films::a_person_plays_a_film_where_it_stands") {
        return;
    }
    let Some(core) = Core::paced("film", 0) else { return };
    film(&core, "clip.mp4");
    core.conversation("The film", "/run boite attach clip.mp4\nHere it is.");
    let mut window = core.window();
    window.click("The film");
    if !opens(&mut window) {
        // The card of any file is there, with a way to see it elsewhere.
        window.see("Open clip.mp4");
        assert!(window.harness.query_by_role_and_label(Role::Button, "Open").is_some());
        return;
    }
    assert!(second(&window) < 0.01, "it waits for the person");
    window.click("Play: clip.mp4");
    goes(&mut window, "half a second of it", |second| second > 0.5);
    window.click("Pause: clip.mp4");
    window.see("Play: clip.mp4");
    let stands = second(&window);
    std::thread::sleep(Duration::from_millis(300));
    window.harness.step();
    assert!((second(&window) - stands).abs() < 0.001, "it waits where it was");

    // Its middle, by its line.
    window.hit("its middle", |window| line(window).map(|(_, line)| line));
    window.until("half of it", |window| line(window).is_some_and(|(second, _)| (second - 30.0).abs() < 1.0));

    // To its end, then again from its start.
    window.hit("near its end", |window| {
        line(window).map(|(_, line)| {
            Rect::from_center_size(pos2(line.left() + line.width() * 0.97, line.center().y), Vec2::ZERO)
        })
    });
    window.until("a place near its end", |window| line(window).is_some_and(|(second, _)| second > 55.0));
    window.click("Play: clip.mp4");
    window.until("its end", |window| {
        window.query_by_role_and_label(Role::Button, "Play: clip.mp4").is_some()
            && line(window).is_some_and(|(second, _)| second > 59.8)
    });
    window.click("Play: clip.mp4");
    goes(&mut window, "its start again", |second| second < 30.0);
    window.click("Pause: clip.mp4");

    window.click("View clip.mp4 at full size");
    window.see("320 × 180");
    window.until("its large line", |window| window.query_all_by_role_and_label(Role::Slider, LINE).count() == 1);
    let before = second(&window);
    window.key(Modifiers::NONE, Key::Space);
    goes(&mut window, "it goes on, large", |second| second > before + 0.3);
    window.key(Modifiers::NONE, Key::Space);
    window.key(Modifiers::NONE, Key::ArrowLeft);
    for _ in 0..4 {
        window.key(Modifiers::NONE, Key::J);
    }
    window.until("its start, by the keys", |window| line(window).is_some_and(|(second, _)| second < 0.01));
    window.key(Modifiers::NONE, Key::M);
    window.see("Unmute");
    window.key(Modifiers::COMMAND, Key::S);
    window.see("Saved in Downloads");
    window.key(Modifiers::NONE, Key::Escape);
    window.gone("Media actions");
    window.see("Play: clip.mp4");
}

#[test]
fn a_film_that_is_none_keeps_its_card() {
    if !apart("films::a_film_that_is_none_keeps_its_card") {
        return;
    }
    let Some(core) = Core::paced("nofilm", 0) else { return };
    fs::write(core.folder.join("site/broken.mp4"), "This is no film. ".repeat(80)).unwrap();
    core.conversation("The broken one", "/run boite attach broken.mp4\nHere it is.");
    let mut window = core.window();
    window.click("The broken one");
    window.until("why it does not play", |window| window.query_all_by_label_contains(UNREAD).next().is_some());
    window.see("Open broken.mp4");
    let open = kittest::By::new().role(Role::Button).label("Open");
    assert!(window.harness.query_all(open).next().is_some());
    window.gone("Play: broken.mp4");
}
