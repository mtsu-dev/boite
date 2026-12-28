//! What an answer brings stays within reach: a page once it is saved, what a plan is written over, and what did not come
//! while the core was away.

use super::{Core, STUCK, Window, read::apart};
use api::{
    threads,
    turns::{self, StartParams},
};
use egui::{Key, Modifiers, OutputCommand, accesskit::Role, vec2};
use egui_kittest::kittest::{self, Queryable};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::copy,
    net::{Shutdown, TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

#[test]
fn a_page_is_never_read_from_the_disk() {
    if !apart("kept::a_page_is_never_read_from_the_disk") {
        return;
    }
    let Some(core) = Core::paced("page", 0) else { return };
    fs::write(core.folder.join("site/bikes.html"), "<title>Bikes</title>Eleven").unwrap();
    core.conversation("What it built", "/run boite view bikes.html\nHere it is.");
    let mut window = core.window();
    window.click("What it built");
    let saved = env::home_dir().unwrap().join("Downloads/bikes.html");
    if cfg!(target_os = "linux") && app::web::draws() {
        // It is live in the answer there, and the last of its buttons saves it.
        window.finds_button("Bikes", vec2(-20.0, 20.0));
        return window.until("the page, saved", |_| saved.exists());
    }
    let address = format!("http://{}/", core.address);
    let opens = |window: &mut Window| {
        window.press("Open bikes.html");
        window.until("the page, from the core", |window| {
            let commands = &window.output().platform_output.commands;
            commands.iter().any(|it| matches!(it, OutputCommand::OpenUrl(open) if open.url.starts_with(&address)))
        });
    };
    opens(&mut window);
    window.press("Download");
    window.see("Saved in Downloads");
    assert!(saved.exists());
    opens(&mut window);
    window.see("Saved in Downloads");
}

#[test]
fn a_plan_is_written_over_no_file() {
    let Some(core) = Core::paced("untaken", 0) else { return };
    let site = core.folder.join("site");
    // More than the core lists of a folder: the last ones are not said.
    (0..2_000).for_each(|at| fs::write(site.join(format!("bike-{at}.txt")), "").unwrap());
    fs::write(site.join("plan-plan.md"), "that of a person").unwrap();
    core.conversation("What it plans", "/alive\n# Plan\n\n- [ ] Count the bikes");
    let mut window = core.window();
    window.click("What it plans");
    window.click("Save to folder");
    window.see("Saved as plan-plan-2.md");
    assert_eq!(fs::read_to_string(site.join("plan-plan.md")).unwrap(), "that of a person");
    assert!(fs::read_to_string(site.join("plan-plan-2.md")).unwrap().starts_with("# Plan"));
}

/// Stands between the window and the core, and can part them.
pub(super) struct Road {
    open: Arc<AtomicBool>,
    ways: Arc<Mutex<Vec<TcpStream>>>,
}

impl Road {
    /// The windows that open from here on take it.
    pub(super) fn of(core: &Core) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let path = core.folder.join("data/core.json");
        let mut record: Value = serde_json::from_slice(&fs::read(&path).unwrap()).unwrap();
        record["port"] = json!(listener.local_addr().unwrap().port());
        fs::write(&path, record.to_string()).unwrap();
        let (open, ways) = (Arc::new(AtomicBool::new(true)), Arc::<Mutex<Vec<TcpStream>>>::default());
        let (is_open, known, address) = (open.clone(), ways.clone(), core.address.clone());
        thread::spawn(move || {
            for near in listener.incoming().map_while(Result::ok).filter(|_| is_open.load(Ordering::SeqCst)) {
                let Ok(far) = TcpStream::connect(&address) else { return };
                for (from, to) in [(&near, &far), (&far, &near)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    thread::spawn(move || {
                        let _ = copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
                known.lock().unwrap().extend([near, far]);
            }
        });
        Self { open, ways }
    }

    pub(super) fn part(&self) {
        self.open.store(false, Ordering::SeqCst);
        self.ways.lock().unwrap().drain(..).for_each(|way| drop(way.shutdown(Shutdown::Both)));
    }

    pub(super) fn join(&self) {
        self.open.store(true, Ordering::SeqCst);
    }
}

impl Window<'_> {
    /// Goes up a page at a time until that is so.
    fn climb(&mut self, what: &str, done: impl Fn(&Window) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < STUCK, "never seen: {what}, in {:#?}", self.harness.root());
            self.key(Modifiers::NONE, Key::PageUp);
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
            self.harness.step();
        }
    }

    /// Whether the conversation says this: the rail of the prompts does on a button.
    fn says(&self, text: &str) -> bool {
        let said = kittest::By::new().role(Role::Label).label_contains(text);
        self.harness.query_all(said).next().is_some()
    }
}

#[test]
fn older_messages_come_after_the_core_was_away() {
    let Some(core) = Core::paced("earlier", 0) else { return };
    let thread = core.conversation("A long one", "Station 100 of all");
    for at in 101..130 {
        core.rests(thread);
        let next: StartParams =
            serde_json::from_value(json!({ "threadId": thread, "prompt": format!("Station {at} of all") })).unwrap();
        core.runtime.block_on(core.client.call::<turns::Start>(&next)).unwrap();
    }
    core.rests(thread);
    // It opens at its end only once it is read.
    let read = serde_json::from_value(json!({ "threadId": thread })).unwrap();
    core.runtime.block_on(core.client.call::<threads::MarkRead>(&read)).unwrap();
    let road = Road::of(&core);
    let mut window = core.window();
    window.click("A long one");
    window.see("Station 129 of all");
    road.part();
    window.see("Station 129 of all");
    // Those before it are on the next page, which nobody gives now.
    window.climb("the first of its page", |window| window.says("Station 110 of all"));
    window.wait();
    assert!(!window.says("Station 109 of all"));
    road.join();
    window.climb("the very first", |window| window.says("Station 100 of all"));
}

#[test]
fn a_picture_comes_after_the_core_was_away() {
    let Some(core) = Core::paced("grey", 0) else { return };
    image::RgbImage::from_pixel(200, 60, image::Rgb([40, 90, 160])).save(core.folder.join("site/street.png")).unwrap();
    core.conversation("What it saw", "/run boite attach street.png\nHere it is.");
    let road = Road::of(&core);
    let mut window = core.window();
    window.click("What it saw");
    window.until("the picture", |window| {
        window.query_all(kittest::By::new().role(Role::Button).label("street.png")).next().is_some()
    });
    road.part();
    window.hit("the picture", |window| {
        let all = window.query_all(kittest::By::new().role(Role::Button).label("street.png"));
        all.map(|button| button.rect()).max_by(|one, other| one.area().total_cmp(&other.area()))
    });
    window.see("This media could not be previewed");
    window.click("Retry");
    window.see("This media could not be previewed");
    road.join();
    window.see("200 × 60");
}
