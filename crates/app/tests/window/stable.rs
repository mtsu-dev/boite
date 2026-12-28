//! The window holds, whatever happens to it: it is never a black hole, and what breaks takes nothing away.

use super::{Core, Window, eyes::Seen, unlost::types};
use app::{App, desk::Wish};
use egui::{Plugin, Ui, ViewportId, accesskit::Role};
use egui_kittest::{Harness, kittest::Queryable};
use rusqlite::Connection;
use serde_json::{Value, json};
use std::{
    fs,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};

/// Has the window open in the light theme, where black is nobody's colour.
pub(super) fn light(folder: &Path) -> Vec<(&'static str, String)> {
    fs::create_dir_all(folder.join("data")).unwrap();
    fs::write(folder.join("data/window.json"), json!({ "look": { "theme": "light" }, "hushed": true }).to_string())
        .unwrap();
    Vec::new()
}

/// The window by day, whatever the harness begins with.
pub(super) fn by_day(core: &Core) -> Window<'_> {
    let mut window = core.window();
    window.harness.ctx.set_theme(egui::Theme::Light);
    window.harness.step();
    window
}

impl Window<'_> {
    fn minimized(&mut self, is: bool) {
        self.harness.input_mut().viewports.entry(ViewportId::ROOT).or_default().minimized = Some(is);
        self.harness.step();
    }
}

#[test]
fn the_window_is_not_black_while_the_accounts_are_looked_at_over_its_icon() {
    let Some(core) = Core::among("glance-alone", 0, light) else { return };
    let mut window = by_day(&core);
    window.see("Start a conversation in");
    assert!(Seen::of(&window).is_whole(), "{:?}", Seen::of(&window));
    window.minimized(true);
    window.harness.state_mut().wished(Wish::Hover(Some([1000, 780, 1024, 800])));
    window.harness.step();
    // It opens a moment after the pointer came.
    thread::sleep(Duration::from_millis(150));
    for _ in 0..3 {
        window.harness.step();
        assert!(Seen::of(&window).is_whole(), "a hole is what the system shows of it: {:?}", Seen::of(&window));
    }
}

#[test]
fn a_window_where_nothing_is_drawn_yet_has_the_colour_of_its_ground() {
    let Some(core) = Core::among("ground", 0, light) else { return };
    let mut window = by_day(&core);
    window.see("Start a conversation in");
    let visuals = window.harness.ctx.global_style().visuals.clone();
    let clear = eframe::App::clear_color(window.harness.state(), &visuals).map(|part| (part * 255.0).round() as u8);
    // Its edge is the frame around the page.
    assert_eq!(clear, visuals.panel_fill.to_array());
    assert!(clear[..3].iter().all(|part| *part > 200) && clear[3] == 255, "{clear:?}");
}

#[test]
fn what_is_written_when_a_frame_breaks_is_there_when_the_window_comes_back() {
    breaks("breaks", Duration::ZERO);
}

#[test]
fn a_window_that_breaks_waits_for_a_core_that_is_slow_to_write() {
    breaks("slow", Duration::from_secs(3));
}

/// Whether the window draws right now. What asks for another frame meanwhile is a part of it.
struct Draws(Arc<AtomicBool>);

impl Plugin for Draws {
    fn debug_name(&self) -> &'static str {
        "draws"
    }

    fn on_begin_pass(&mut self, _: &mut Ui) {
        self.0.store(true, Ordering::Relaxed);
    }

    fn on_end_pass(&mut self, _: &mut Ui) {
        self.0.store(false, Ordering::Relaxed);
    }
}

/// Breaks a frame while a person writes, and has the core wait `held` for its journal from then on.
fn breaks(name: &str, held: Duration) {
    let Some(core) = Core::paced(name, 0) else { return };
    let thread = core.conversation("Bake", "Bread");
    core.rests(thread);
    let mut window = core.window();
    window.click("Bake");
    window.see("Bread");
    window.until("the box", |window| window.query_by_role(Role::MultilineTextInput).is_some());
    window.wait();
    types(&mut window, "Half a sentence");
    let armed = Arc::new(AtomicBool::new(true));
    let breaks = armed.clone();
    let journal = core.folder.join("data/boite.db");
    let held_one = journal.clone();
    let (draws, here) = (Arc::new(AtomicBool::new(false)), thread::current().id());
    window.harness.ctx.add_plugin(Draws(draws.clone()));
    // What waits for a pause in the writing asks for a frame while it draws one.
    window.harness.ctx.set_request_repaint_callback(move |_| {
        let is_drawn = draws.load(Ordering::Relaxed) && thread::current().id() == here;
        if is_drawn && breaks.swap(false, Ordering::Relaxed) {
            if !held.is_zero() {
                let holder = Connection::open(&held_one).unwrap();
                holder.busy_timeout(Duration::from_secs(5)).unwrap();
                holder.execute_batch("BEGIN IMMEDIATE").unwrap();
                thread::spawn(move || {
                    thread::sleep(held);
                    drop(holder);
                });
            }
            panic!("on purpose, in a frame");
        }
    });
    let broke = catch_unwind(AssertUnwindSafe(|| {
        types(&mut window, " and more");
        window.wait();
    }));
    assert!(broke.is_err() && !armed.load(Ordering::Relaxed), "no frame broke");
    // Read beside the core, which answers only once it has written.
    let kept = "SELECT count(*) FROM drafts WHERE instr(data, 'Half a sentence') > 0";
    let kept: i64 = Connection::open(&journal).unwrap().query_row(kept, [], |row| row.get(0)).unwrap();
    assert!(kept > 0, "it was only in the window");
    drop(window);
    let mut next = core.window();
    // It may have opened there, and says that name twice.
    let first = |window: &Harness<App>| Some(window.query_all_by_role_and_label(Role::Button, "Bake").next()?.rect());
    next.hit("Bake", first);
    next.until("the text", |window| {
        let field = window.query_by_role(Role::MultilineTextInput);
        field.is_some_and(|field| field.value().unwrap_or_default().starts_with("Half a sentence"))
    });
}

#[test]
fn what_the_disk_refuses_for_a_moment_is_written_after_it() {
    let Some(core) = Core::paced("refused", 0) else { return };
    let mut window = core.window();
    window.see("Start a conversation in");
    let kept = core.folder.join("data/window.json");
    fs::remove_file(&kept).unwrap();
    // Nothing can take the place of a folder that has something in it.
    fs::create_dir_all(kept.join("held")).unwrap();
    window.page("Appearance");
    window.take(Role::RadioButton, "Light");
    window.wait();
    assert!(kept.is_dir());
    fs::remove_dir_all(&kept).unwrap();
    window.until("the choice, written down", |_| {
        let kept: Option<Value> = fs::read(&kept).ok().and_then(|kept| serde_json::from_slice(&kept).ok());
        kept.is_some_and(|kept| kept["look"]["theme"] == "light")
    });
}
