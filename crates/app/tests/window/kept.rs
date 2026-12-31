//! What an answer brings stays within reach: a page once it is saved, what a plan is written over, and what did not come
//! while the core was away.

use super::{
    Core, STUCK, Window,
    read::{OPENS, apart},
};
use api::{
    threads,
    turns::{self, StartParams},
};
use app::App;
use egui::{Key, Modifiers, accesskit::Role, vec2};
use egui_kittest::{
    Harness,
    kittest::{self, Queryable},
};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::copy,
    net::{Shutdown, TcpListener, TcpStream},
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The core would give it the rules of a view, without sounds of elsewhere, a memory or a look of its own.
#[test]
fn a_page_opens_as_any_other_file() {
    // The programs that open it here are scripts.
    if cfg!(windows) || !apart("kept::a_page_opens_as_any_other_file") {
        return;
    }
    let Some(core) = Core::paced("page", 0) else { return };
    fs::write(core.folder.join("site/bikes.html"), "<title>Bikes</title>Eleven").unwrap();
    core.conversation("What it built", "/run boite attach bikes.html\nHere it is.");
    let mut window = core.window();
    window.click("What it built");
    // The end of the turn draws its files again, somewhere else.
    window.see("Worked for");
    let home = env::home_dir().unwrap();
    let saved = home.join("Downloads/bikes.html");
    for times in 1..=2 {
        window.press("Open bikes.html");
        window.until("the page, in the browser", |_| {
            let said = fs::read_to_string(home.join(OPENS).join("said")).unwrap_or_default();
            said == format!("{}\n", saved.display()).repeat(times)
        });
        window.see("Saved in Downloads");
    }
    assert_eq!(fs::read_to_string(saved).unwrap(), "<title>Bikes</title>Eleven");
    // One that is live in its answer has a button of its own for that, the last.
    if cfg!(target_os = "linux") && app::web::draws() {
        fs::write(core.folder.join("site/wheels.html"), "<title>Wheels</title>Two").unwrap();
        core.conversation("What it drew", "/run boite view wheels.html\nHere it is.");
        window.click("What it drew");
        window.see("Worked for");
        window.finds_button("Wheels", vec2(-20.0, 20.0));
        window.until("the page, saved", |_| home.join("Downloads/wheels.html").exists());
    }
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
            for near in listener.incoming().map_while(Result::ok) {
                // Those that part them wait for the one that comes in now, and end it with the others.
                let mut known = known.lock().unwrap();
                if !is_open.load(Ordering::SeqCst) {
                    continue;
                }
                let Ok(far) = TcpStream::connect(&address) else { return };
                for (from, to) in [(&near, &far), (&far, &near)] {
                    let (mut from, mut to) = (from.try_clone().unwrap(), to.try_clone().unwrap());
                    thread::spawn(move || {
                        let _ = copy(&mut from, &mut to);
                        let _ = to.shutdown(Shutdown::Both);
                    });
                }
                known.extend([near, far]);
            }
        });
        Self { open, ways }
    }

    /// Leaves those that are there, and lets no other in.
    fn shut(&self) {
        self.open.store(false, Ordering::SeqCst);
    }

    pub(super) fn part(&self) {
        self.shut();
        self.ways.lock().unwrap().drain(..).for_each(|way| drop(way.shutdown(Shutdown::Both)));
    }

    pub(super) fn join(&self) {
        self.open.store(true, Ordering::SeqCst);
    }
}

impl Window<'_> {
    /// Goes up a page at a time until that is so.
    fn climb(&mut self, what: &str, done: impl Fn(&Window) -> bool) {
        self.pages_until(Key::PageUp, what, done);
    }

    /// Goes a page at a time, up or down by that key, until that is so.
    pub(super) fn pages_until(&mut self, key: Key, what: &str, done: impl Fn(&Window) -> bool) {
        let start = Instant::now();
        while !done(self) {
            assert!(start.elapsed() < STUCK, "never seen: {what}, in {:#?}", self.harness.root());
            self.key(Modifiers::NONE, key);
            let _ = self.woken.recv_timeout(Duration::from_millis(50));
            self.harness.step();
        }
    }

    pub(super) fn says(&self, text: &str) -> bool {
        says(&self.harness, text)
    }
}

/// Whether the conversation says this: the rail of the prompts does on a button.
fn says(window: &Harness<App>, text: &str) -> bool {
    window.query_all(kittest::By::new().role(Role::Label).label_contains(text)).next().is_some()
}

/// A conversation of thirty prompts, the first ones on another page than the last ones.
fn long(core: &Core, prompts: Range<usize>) {
    let thread = core.conversation("A long one", &format!("Station {} of all", prompts.start));
    for at in prompts.skip(1) {
        core.rests(thread);
        let next: StartParams =
            serde_json::from_value(json!({ "threadId": thread, "prompt": format!("Station {at} of all") })).unwrap();
        core.runtime.block_on(core.client.call::<turns::Start>(&next)).unwrap();
    }
    core.rests(thread);
    // It opens at its end only once it is read.
    let read = serde_json::from_value(json!({ "threadId": thread })).unwrap();
    core.runtime.block_on(core.client.call::<threads::MarkRead>(&read)).unwrap();
}

#[test]
fn the_marks_are_those_of_the_last_prompts_and_an_arrow_goes_past_them() {
    let Some(core) = Core::paced("bars", 0) else { return };
    long(&core, 80..130);
    let mut window = core.window();
    window.click("A long one");
    // The page it opens on has the last twenty. They are there under the pointer, which moves none.
    window.see("Go to message 50: Station 129 of all");
    let marks: Vec<_> = (1..=20).map(|mark| window.mark(mark, 20).unwrap()).collect();
    for (at, mark) in marks.iter().enumerate() {
        window.points(mark.center(), None);
        window.see(&format!("Go to message {}: Station {} of all", at + 31, at + 110));
        assert_eq!(window.mark(at + 1, 20), Some(*mark));
    }
    // A press that goes along them says each, and only its release goes there.
    window.points(marks[19].center(), Some(true));
    window.points(marks[9].center(), None);
    window.see("Go to message 40: Station 119 of all");
    assert!(!window.says("Station 110 of all"));
    window.points(marks[0].center(), Some(false));
    window.until("the first of its page", |window| says(window, "Station 110 of all"));
    // The arrow goes on from there and stays under the pointer. What it leads to gets a mark, the first one, also when it
    // came with an earlier page, and when so many are closer to each other.
    let arrow = |window: &Window| window.harness.query_by_label("Previous prompt").map(|arrow| arrow.rect());
    let place = arrow(&window).unwrap();
    for station in (80..110).rev() {
        assert_eq!(arrow(&window), Some(place), "before {station}");
        window.points(place.center(), Some(true));
        window.points(place.center(), Some(false));
        window.until("the one before", |window| says(window, &format!("Station {station} of all")));
        window.wait();
        assert_eq!(window.mark(1, 2), Some(marks[0]), "at {station}");
        window.points(marks[0].center(), None);
        window.see(&format!("Go to message {}: Station {station} of all", station - 79));
        window.points(place.center(), None);
    }
    assert_eq!(arrow(&window), None, "there is nothing before the first one");
    // They go back to the middle once it left them.
    window.points(place.center() + vec2(400.0, 0.0), None);
    window.harness.step();
    assert!(window.mark(1, 50).unwrap().top() < marks[0].top());
    window.points(window.mark(1, 50).unwrap().center(), None);
    window.see("Go to message 1: Station 80 of all");
}

#[test]
fn older_messages_come_after_the_core_was_away() {
    let Some(core) = Core::paced("earlier", 0) else { return };
    long(&core, 100..130);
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
    window.see("What it saw");
    window.click("What it saw");
    window.until("the picture", |window| {
        window.query_all(kittest::By::new().role(Role::Button).label("street.png")).next().is_some()
    });
    road.part();
    // What says so comes over the conversation, which moves: a press on the way there would fall beside the picture.
    window.see("Boite on this computer stopped responding.");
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
