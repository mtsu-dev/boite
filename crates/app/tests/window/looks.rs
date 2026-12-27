//! What a person chooses of how the window looks: its fonts, its grain, what stands behind a new conversation.

use super::{Core, Window, speed::left_alone};
use egui::accesskit::Role;
use egui_kittest::kittest::Queryable;
use std::{fs, path::Path};

/// Our font for code under another name, which is as long: a font keeps its place in its file.
fn font(folder: &Path, name: &str, whole: bool) {
    let mut bytes = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("fonts/GeistMono-latin.ttf")).unwrap();
    for wide in [false, true] {
        let written = |text: &str| -> Vec<u8> {
            text.bytes().flat_map(|letter| if wide { vec![0, letter] } else { vec![letter] }).collect()
        };
        let (from, to) = (written("Geist Mono"), written(name));
        assert_eq!(from.len(), to.len());
        for at in 0..bytes.len() - from.len() {
            if bytes[at..].starts_with(&from) {
                bytes[at..at + to.len()].copy_from_slice(&to);
            }
        }
    }
    bytes.truncate(if whole { bytes.len() } else { bytes.len() / 2 });
    fs::create_dir_all(folder).unwrap();
    fs::write(folder.join(format!("{name}.ttf")), bytes).unwrap();
}

impl Window<'_> {
    /// Whether a font of the computer is before ours.
    fn is_lettered(&self) -> bool {
        self.harness.ctx.fonts(|fonts| fonts.definitions().font_data.contains_key("chosen-0"))
    }
}

#[test]
fn a_person_reads_in_a_font_of_their_computer() {
    let Some(core) = Core::paced("fonts", 0) else { return };
    let folder = core.folder.join("fonts");
    fs::create_dir(&folder).unwrap();
    let mut window = core.window_of(|app| app.lettered(folder.clone()));
    window.page("Appearance");
    window.see("Text font: Inter");
    // What comes now is there: nothing was read before the list opens.
    font(&folder, "Bikes Mono", true);
    font(&folder, "Wreck Mono", false);
    window.reach("Text font: Inter");
    window.take(Role::RadioButton, "Bikes Mono");
    window.until("the text in it", |window| window.query_by_label("Text font: Bikes Mono").is_some());
    window
        .until("its faces", |window| window.ctx.fonts(|fonts| fonts.definitions().font_data.contains_key("chosen-3")));
    assert_eq!(core.kept()["look"]["font"], "Bikes Mono");
    window.reach("Code font: Geist Mono");
    window.until("the list", |window| window.query_by_role_and_label(Role::RadioButton, "Bikes Mono").is_some());
    assert!(window.harness.query_by_label("Wreck Mono").is_none(), "one that is broken is offered");
    window.key(egui::Modifiers::NONE, egui::Key::Escape);
    drop(window);

    // It is gone the next time: ours is there, and the page says why.
    fs::remove_dir_all(&folder).unwrap();
    let mut window = core.window_of(|app| app.lettered(folder));
    window.see("Bikes Mono is not on this computer");
    assert!(!window.is_lettered());
    window.reach("Text font: Bikes Mono");
    // Those that come with the window are there on every computer.
    window.take(Role::RadioButton, "Source Sans 3");
    window.until("its faces", |window| window.query_by_label("Text font: Source Sans 3").is_some());
    window.until("its rarer letters too", |window| {
        window.ctx.fonts(|fonts| fonts.definitions().font_data.contains_key("chosen-7"))
    });
    window.until("no word of the other", |window| {
        window.query_all_by_label_contains("is not on this computer").next().is_none()
    });
    window.reach("Text font: Source Sans 3");
    window.take(Role::RadioButton, "Inter");
    window.until("ours", |window| window.query_by_label("Text font: Inter").is_some());
    assert!(core.kept()["look"]["font"].is_null());
    window.until("no word of the other", |window| window.query_all_by_label_contains("Bikes Mono").next().is_none());
}

#[test]
fn the_grain_is_above_all_of_the_window_and_stands_still() {
    let Some(core) = Core::paced("grain", 0) else { return };
    let mut window = core.window();
    window.page("Appearance");
    window.take(Role::RadioButton, "Grain");
    window.see("Dark, over a soft grain from light to black.");
    window.until("the choice kept", |_| core.kept()["look"]["theme"] == "grain");
    window.wait();
    let all = window.harness.ctx.content_rect();
    let shapes = window.harness.output().shapes.clone();
    let last = window.harness.ctx.tessellate(shapes, 1.0).pop().unwrap();
    let egui::epaint::Primitive::Mesh(grain) = last.primitive else { panic!("the last thing drawn is no mesh") };
    assert_eq!((grain.vertices.len(), grain.calc_bounds()), (4, all), "one picture, on the whole window");
    assert_ne!(grain.texture_id, egui::TextureId::default());
    // It is no obstacle to the pointer, and asks for no frame.
    window.take(Role::RadioButton, "Light");
    window.until("the light one", |_| core.kept()["look"]["theme"] == "light");
}

impl Window<'_> {
    /// How many pictures of the size of a page are drawn.
    fn scenes(&self) -> usize {
        let is_large = |shape: &&egui::epaint::ClippedShape| match &shape.shape {
            egui::Shape::Rect(rect) => rect.brush.is_some() && rect.rect.width() > 600.0,
            _ => false,
        };
        self.harness.output().shapes.iter().filter(is_large).count()
    }
}

#[test]
fn a_scene_is_behind_a_new_conversation_once_a_person_chose_it() {
    let Some(core) = Core::paced("scene", 0) else { return };
    core.rests(core.conversation("Bikes", "Hello"));
    let mut window = core.window();
    window.click("New conversation");
    window.wait();
    assert_eq!(window.scenes(), 0, "there is one before anybody wants it");
    window.page("Appearance");
    window.see("Theme");
    assert!(window.harness.query_by_label("Lake").is_none());
    window.reach("Experiments");
    window.flip("New conversation background");
    window.reach("Appearance");
    window.until("the scenes", |window| window.query_by_role_and_label(Role::RadioButton, "Swell").is_some());
    window.harness.get_by_role_and_label(Role::RadioButton, "Swell").scroll_to_me();
    window.harness.run_steps(30);
    window.take(Role::RadioButton, "Swell");
    window.until("the choice kept", |_| core.kept()["look"]["backdrop"] == "swell");
    window.click("Back to conversations");
    window.click("New conversation");
    let start = std::time::Instant::now();
    while window.scenes() == 0 {
        assert!(start.elapsed() < super::STUCK, "the scene never comes");
        window.wait();
    }
    // Nobody looks: it stands still, and no frame is asked for.
    window.harness.input_mut().focused = false;
    window.harness.event(egui::Event::WindowFocused(false));
    window.wait();
    assert!(left_alone(&mut window, std::time::Duration::from_secs(3)) <= 1, "it moves for nobody");
    assert_eq!(window.scenes(), 1);
    window.click("Bikes");
    window.see("Hello");
    assert_eq!(window.scenes(), 0, "it is behind a conversation that began");
}

/// A chat app of this computer, and the activities it is told.
#[cfg(unix)]
fn chat(folder: &Path) -> std::sync::mpsc::Receiver<serde_json::Value> {
    use serde_json::{Value, json};
    use std::{
        io::{Read, Write},
        os::unix::net::UnixListener,
        sync::mpsc::channel,
        thread,
    };
    let listener = UnixListener::bind(folder.join("discord-ipc-0")).unwrap();
    let (told, tells) = channel();
    thread::spawn(move || {
        // Whoever comes back is let in again, as by the real one.
        for core in listener.incoming() {
            let (mut core, told) = (core.unwrap(), told.clone());
            thread::spawn(move || {
                loop {
                    let mut head = [0; 8];
                    if core.read_exact(&mut head).is_err() {
                        return;
                    }
                    let mut body = vec![0; u32::from_le_bytes(head[4..].try_into().unwrap()) as usize];
                    core.read_exact(&mut body).unwrap();
                    let heard: Value = serde_json::from_slice(&body).unwrap();
                    let answer = match &heard["cmd"] {
                        Value::Null => json!({ "evt": "READY", "data": { "user": { "username": "robin" } } }),
                        _ => {
                            let _ = told.send(heard["args"]["activity"].clone());
                            json!({ "cmd": "SET_ACTIVITY", "evt": null })
                        }
                    };
                    let answer = answer.to_string();
                    let head = [1_u32.to_le_bytes(), (answer.len() as u32).to_le_bytes()].concat();
                    core.write_all(&[&head, answer.as_bytes()].concat()).unwrap();
                }
            });
        }
    });
    tells
}

#[cfg(unix)]
#[test]
fn friends_see_that_a_person_works_with_boite_once_they_want_it() {
    let mut told = None;
    let started = Core::among("friends", 400, |folder| {
        told = Some(chat(folder));
        vec![("XDG_RUNTIME_DIR", folder.display().to_string())]
    });
    let (Some(core), Some(told)) = (started, told) else { return };
    let patience = std::time::Duration::from_secs(30);
    let mut window = core.window();
    window.page("General");
    assert!(!window.is_named(Role::Switch, "Show project names"), "nothing is shared before it is asked for");
    window.flip("Show in Discord");
    window.see("Shown in robin");
    window.see("Idle");
    let first = told.recv_timeout(patience).expect("an activity");
    assert_eq!((&first["details"], &first["timestamps"]), (&"Idle".into(), &serde_json::Value::Null));

    core.conversation("Bikes", &"word ".repeat(200));
    window.see("1 agent");
    window.see("elapsed");
    window.flip("Show project names");
    window.see("1 agent on site");
    let named =
        std::iter::from_fn(|| told.recv_timeout(patience).ok()).find(|said| said["details"] == "1 agent on site");
    assert!(named.expect("the project").get("timestamps").is_some(), "the timer runs");
    assert_eq!(core.kept()["presence"], serde_json::json!({ "projects": true, "whips": false }));

    window.flip("Show in Discord");
    let gone = std::iter::from_fn(|| told.recv_timeout(patience).ok()).any(|said| said.is_null());
    assert!(gone, "it stays on the profile of the person");
    window.gone("1 agent on site");
}

#[cfg(unix)]
#[test]
fn friends_see_the_work_of_every_machine() {
    let mut told = None;
    let started = Core::among("friends-of-two", 400, |folder| {
        told = Some(chat(folder));
        vec![("XDG_RUNTIME_DIR", folder.display().to_string())]
    });
    let (Some(core), Some(told)) = (started, told) else { return };
    let Some(mut other) = Core::paced("friends-of-two-other", 400) else { return };
    core.joins(&other);
    core.calls(&other, "Attic");
    let long = "word ".repeat(300);
    core.conversation("Bikes", &long);
    other.conversation("Boats", &long);
    let mut window = core.window();
    window.page("General");
    window.flip("Show in Discord");
    window.see("2 agents");
    let patience = std::time::Duration::from_secs(30);
    let mut said = std::iter::from_fn(|| told.recv_timeout(patience).ok());
    assert!(said.any(|said| said["details"] == "2 agents"), "both are at work");
    // One that is away has nothing to add.
    other.stop();
    window.see("1 agent");
    assert!(said.any(|said| said["details"] == "1 agent"), "one is out of reach");
}
