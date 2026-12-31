//! Where the window begins on a phone, what it keeps there, and what the system tells it: that it is put away, what the
//! bars and the keyboard take of the screen, and the step back.

use super::{ORIGIN, TOKEN, java, keys, push, reader, sealed::Own, ways};
use crate::{App, Desk, Words, app::Shown, desk::far::CORE, kept::On, notices::system};
use eframe::NativeOptions;
use egui::{
    Color32, Context, Event, Popup, RawInput, Rect, SafeAreaInsets, Theme, TouchPhase, Ui, UiBuilder, epaint::MarginF32,
};
use std::{
    cell::Cell,
    collections::BTreeMap,
    ffi::{CString, c_char, c_int},
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{
        Condvar, Mutex, OnceLock,
        atomic::{
            AtomicBool,
            Ordering::{Relaxed, SeqCst},
        },
    },
    time::{Duration, Instant},
};
use tokio::sync::Notify;
use winit::platform::android::activity::AndroidApp;

/// How long the system waits for the window to begin to write down what is in it, before it is put away. A frame
/// that lasts is waited for, or what was typed during it would go with the process.
const LEAVES: Duration = Duration::from_secs(2);

static CTX: OnceLock<Context> = OnceLock::new();
static HIDDEN: AtomicBool = AtomicBool::new(false);
/// Whether the person came back to the window since this was looked at.
static BACK_NOW: AtomicBool = AtomicBool::new(false);
static WENT: AtomicBool = AtomicBool::new(false);
static TYPED: AtomicBool = AtomicBool::new(false);
/// Whether what was chosen in the list shows.
static INSIDE: AtomicBool = AtomicBool::new(false);
static DARK: AtomicBool = AtomicBool::new(false);
static SIDES: Mutex<[i32; 4]> = Mutex::new([0; 4]);
static BACK: Notify = Notify::const_new();
/// Whether what is in the window is to be written down, and who waits for it.
static LEFT: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
/// Whether a frame began since all of it was written down.
static DREW: AtomicBool = AtomicBool::new(false);
/// Whether a link, or the way back from it, leads to a machine that was not looked for yet.
static LED: AtomicBool = AtomicBool::new(false);
static DOWNLOADS: OnceLock<PathBuf> = OnceLock::new();

/// Says something in the log of the system.
#[expect(unsafe_code, reason = "the log of the system is written through a pointer")]
pub fn say(what: &str) {
    #[link(name = "log")]
    unsafe extern "C" {
        fn __android_log_write(level: c_int, tag: *const c_char, text: *const c_char) -> c_int;
    }
    let what = CString::new(what.replace('\0', "")).unwrap_or_default();
    // SAFETY: both end with a zero, and outlive the call. 5 is a warning.
    unsafe { __android_log_write(5, c"boite".as_ptr(), what.as_ptr()) };
}

/// What Android calls once its activity is there, on a thread for the window.
#[expect(unsafe_code, reason = "Android finds it by its name")]
#[unsafe(no_mangle)]
fn android_main(app: AndroidApp) {
    std::panic::set_hook(Box::new(|why| say(&why.to_string())));
    if let Err(error) = open(app) {
        say(&format!("the window did not open: {error}"));
    }
}

fn open(app: AndroidApp) -> eframe::Result {
    if let Err(error) = java::begin(&app) {
        say(&format!("no activity: {error}"));
    }
    let folder = app.internal_data_path().unwrap_or_default();
    let _ = DOWNLOADS.set(folder.join("saved"));
    KEPT.lock().iter_mut().for_each(|kept| kept.begin(folder.clone()));
    let options = NativeOptions { android_app: Some(app), ..NativeOptions::default() };
    eframe::run_native(
        "boite",
        options,
        Box::new(move |cc| {
            let _ = CTX.set(cc.egui_ctx.clone());
            reader::begin(&cc.egui_ctx);
            // What a finger that rests does comes as soon as elsewhere on a phone.
            cc.egui_ctx.options_mut(|options| options.input_options.max_click_duration = 0.5);
            let app = App::on(&cc.egui_ctx, Desk::plain(folder), Words::of_system())?.telling(system::desk());
            Ok(Box::new(app))
        }),
    )
}

/// Has the window draw, from whichever thread.
pub fn wakes() {
    if let Some(ctx) = CTX.get() {
        ctx.request_repaint();
    }
}

/// What a page keeps in its browser, in a file that only this app reads.
struct Kept {
    folder: PathBuf,
    all: BTreeMap<String, String>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept { folder: PathBuf::new(), all: BTreeMap::new() });
const FILE: &str = "phone.json";
/// It is there while the person is in what they chose. It changes too often to write the keys of the phone again with it.
const IN: &str = "in";

impl Kept {
    fn begin(&mut self, folder: PathBuf) {
        let path = folder.join(FILE);
        let read = fs::read(&path).and_then(|text| Ok(serde_json::from_slice(&text)?));
        if let Err(error) = &read
            && error.kind() != io::ErrorKind::NotFound
        {
            say(&format!("what this phone kept was not read, and is set aside: {error}"));
            let _ = fs::rename(path, folder.join("phone.unread.json"));
        }
        INSIDE.store(folder.join(IN).exists(), Relaxed);
        *self = Self { folder, all: read.unwrap_or_default() };
    }

    /// All of it or nothing, even if the phone stops at once.
    fn write(&self) -> io::Result<()> {
        let new = self.folder.join("phone.new");
        let mut file = fs::File::create(&new)?;
        file.write_all(&serde_json::to_vec(&self.all)?)?;
        file.sync_all()?;
        fs::rename(new, self.folder.join(FILE))
    }
}

/// What was kept under this name.
pub fn kept(name: &str) -> Option<String> {
    KEPT.lock().ok()?.all.get(name).cloned()
}

/// Keeps it, or nothing any more.
pub fn keep_as(name: &str, value: Option<&str>) {
    turns(|all| {
        match value {
            Some(value) => all.insert(name.into(), value.into()),
            None => all.remove(name),
        };
    });
}

/// The language that the person chose here, when it is not that of the phone.
const SPEAKS: &str = "speaks";

pub fn speaks(chosen: Option<&Words>) {
    keep_as(SPEAKS, chosen.map(Words::code));
}

/// The language of the window, for what is said outside of a frame.
pub fn words() -> &'static Words {
    kept(SPEAKS).map_or_else(Words::of_system, |chosen| Words::of(&chosen))
}

/// What is kept for the notifications that have this name, and the language they are said in. Google wakes the app for one
/// without its window, so this looks for them in the file.
pub fn own(folder: &Path, name: &str) -> Option<(Own, &'static Words)> {
    let all: BTreeMap<String, String> = serde_json::from_slice(&fs::read(folder.join(FILE)).ok()?).ok()?;
    let own = push::all(&all).into_iter().find(|own| own.name == name)?;
    Some((own, all.get(SPEAKS).map_or_else(Words::of_system, |chosen| Words::of(chosen))))
}

/// Where what a person saves is until all of it is there, and the phone has it.
pub fn downloads() -> Option<PathBuf> {
    DOWNLOADS.get().cloned()
}

const GRANT: &str = "grant";

/// What a pairing link gave, and the secret that says that it is the same phone that asks again. It is good for one
/// device, so it stays until the core answers, whatever the network does.
pub fn grant() -> Option<(String, String)> {
    kept(GRANT)?.split_once(' ').map(|(grant, secret)| (grant.into(), secret.into()))
}

/// Changes several of them at once.
fn turns(change: impl FnOnce(&mut BTreeMap<String, String>)) {
    let Ok(mut kept) = KEPT.lock() else { return };
    let had = kept.all.clone();
    change(&mut kept.all);
    if kept.all == had {
        return;
    }
    if let Err(error) = kept.write() {
        say(&format!("this phone keeps nothing: {error}"));
    }
    let now = push::all(&kept.all);
    std::mem::drop(kept);
    // Whoever sends to what is let go of is told by Google that nobody is there.
    let gone = push::all(&had).into_iter().filter(|own| now.iter().all(|now| now.name != own.name));
    gone.for_each(|own| java::reaches(&own.sender, &own.name, true));
}

/// Goes to the machine of a link with what lets it in there.
pub fn goes_to(origin: &str, grant: &str) {
    let secret = api::random::<32>("non_");
    turns(|all| {
        ways::goes_to(all, origin);
        all.insert(GRANT.into(), format!("{grant} {}", String::from_utf8_lossy(&secret)));
    });
    LED.store(true, Relaxed);
    looks();
}

/// Whether another machine let this phone in before the one of the last link, which did not yet.
pub fn has_before() -> bool {
    KEPT.lock().is_ok_and(|kept| ways::has_before(&kept.all))
}

/// Leaves that link, for the machine before.
pub fn goes_back() {
    if has_before() {
        turns(|all| {
            all.remove(GRANT);
            ways::goes_back(all);
        });
        LED.store(true, Relaxed);
        looks();
    }
}

/// Whether the way leads to another machine than the last time that this was asked.
pub fn is_led() -> bool {
    LED.swap(false, Relaxed)
}

/// Lets go of this one: the core answered. A newer link may have come meanwhile.
pub fn granted(given: &str) {
    turns(|all| {
        if all.get(GRANT).and_then(|kept| kept.split_once(' ')).is_some_and(|(grant, _)| grant == given) {
            all.remove(GRANT);
        }
    });
}

/// Where the notification that opened the window leads, and the machine it is of when that is another one.
pub fn pressed() -> Option<(Option<String>, On)> {
    let (core, to) = system::pressed()?;
    let on = match to {
        Shown::Thread(thread) => On::Thread(thread),
        Shown::Settings(page) => On::Settings(page),
        _ => On::Home,
    };
    Some((core.filter(|core| kept(CORE).as_ref() != Some(core)), on))
}

pub fn is_in(now: bool) {
    if INSIDE.swap(now, Relaxed) == now {
        return;
    }
    let Ok(file) = KEPT.lock().map(|kept| kept.folder.join(IN)) else { return };
    let done = if now { fs::write(file, "") } else { fs::remove_file(file) };
    if let Err(error) = done {
        say(&format!("where the person is was not kept: {error}"));
    }
}

pub fn was_in() -> bool {
    INSIDE.load(Relaxed)
}

pub fn is_hidden() -> bool {
    HIDDEN.load(Relaxed)
}

/// Until the window is seen again, or its phone has a network again.
pub async fn is_back() {
    BACK.notified().await;
}

/// Has what waits for the core look for it at once.
pub fn looks() {
    BACK.notify_waiters();
}

fn of(core: &str) -> String {
    format!("{TOKEN}.{core}")
}

/// The other machines that gave this phone a key.
pub fn cores() -> Vec<String> {
    let Ok(kept) = KEPT.lock() else { return Vec::new() };
    kept.all.keys().filter_map(|name| Some(name.strip_prefix(TOKEN)?.strip_prefix('.')?.into())).collect()
}

/// Keeps what lets this phone in at this address from now on, unless it went to another one. There is no way back to the
/// machine before, which `is_same` says that this one is, at another address.
pub fn keep(origin: &str, token: &str, is_same: bool) {
    turns(|all| {
        if all.get(ORIGIN).is_some_and(|now| now == origin) {
            ways::stays(all, is_same);
            all.insert(TOKEN.into(), token.into());
        }
    });
}

/// Lets go of this one, which lets nobody in any more.
pub fn lose(token: Option<&str>) {
    turns(|all| {
        if token.is_some() && all.get(TOKEN).map(String::as_str) == token {
            all.remove(TOKEN);
        }
    });
}

/// The key that another machine of the group gave this phone.
pub fn key(core: &str) -> Option<String> {
    kept(&of(core)).filter(|key| !key.is_empty())
}

pub fn keep_of(core: &str, key: &str) {
    keep_as(&of(core), Some(key));
}

pub fn drop(core: &str) {
    keep_as(&of(core), None);
}

/// Hears what is taken of each side, in pixels, and whether the keyboard is there or on its way.
pub fn around(sides: [i32; 4], typed: bool) {
    if let Ok(mut kept) = SIDES.lock() {
        *kept = sides;
    }
    TYPED.store(typed, Relaxed);
    wakes();
}

/// Whether the keyboard takes a part of the screen.
pub fn typed() -> bool {
    TYPED.load(Relaxed)
}

pub fn is_dark(dark: bool) {
    DARK.store(dark, Relaxed);
    wakes();
}

/// Hears that the window is put away, and comes back once it wrote down what is in it: the system may end it then
/// without a word, and has it draw nothing more.
pub fn hides() {
    HIDDEN.store(true, SeqCst);
    let Some(ctx) = CTX.get() else { return };
    let Ok(mut due) = LEFT.0.lock() else { return };
    // The person left in the instant they came back: there is no frame to wait for, and nothing new to write down.
    if keys::is_heard() && !DREW.load(SeqCst) {
        return;
    }
    *due = true;
    ctx.request_repaint();
    let _ = LEFT.1.wait_timeout_while(due, LEAVES, |due| *due);
}

/// Has it written down when that is due, after the frame that heard the last of the keys.
pub fn goes(writes: impl FnOnce()) {
    // A frame that began before says still that the person is there: there is another one.
    if !AWAY.get() || !keys::is_heard() {
        return;
    }
    // Held until all of it is written: once that began, the system waits for its end.
    let Ok(mut due) = LEFT.0.lock() else { return };
    if *due {
        writes();
        *due = false;
        DREW.store(false, Relaxed);
        LEFT.1.notify_all();
    }
}

/// Whether the person came back since this was asked last.
pub fn came_back() -> bool {
    BACK_NOW.swap(false, Relaxed)
}

pub fn returns() {
    if HIDDEN.swap(false, Relaxed) {
        BACK_NOW.store(true, Relaxed);
    }
    looks();
    wakes();
}

pub fn went() {
    WENT.store(true, Relaxed);
    wakes();
}

// Whether that is for this frame: one that comes while it is drawn is for the next one.
thread_local!(static STEP: Cell<bool> = const { Cell::new(false) });
// Whether the window was put away before this frame.
thread_local!(static AWAY: Cell<bool> = const { Cell::new(false) });

/// Whether the person went back to the list from what was chosen in it, given whether that shows.
pub fn back(ctx: &Context, inside: bool) -> bool {
    if !inside || !STEP.replace(false) {
        return false;
    }
    if Popup::is_any_open(ctx) {
        // What is over it goes first, and the next one is for the list.
        Popup::close_all(ctx);
        ctx.request_repaint();
        return false;
    }
    true
}

/// What the sides leave of this, in points.
fn margin(ctx: &Context) -> MarginF32 {
    let [left, top, right, bottom] = SIDES.lock().map_or([0; 4], |sides| *sides);
    let points = |side: i32| side as f32 / ctx.pixels_per_point();
    MarginF32 { left: points(left), right: points(right), top: points(top), bottom: points(bottom) }
}

/// Where the window is drawn: all of the screen has its ground, and the bars and the keyboard are over that alone.
pub fn inside(ui: &mut Ui, ground: Color32) -> Ui {
    let all = ui.max_rect();
    ui.painter().rect_filled(all, 0, ground);
    ui.new_child(UiBuilder::new().max_rect(all - margin(ui.ctx())))
}

/// Gives the window what winit does not.
pub fn hears(input: &mut RawInput, own: &str) {
    AWAY.set(is_hidden());
    let Some(ctx) = CTX.get() else { return };
    thread_local!(static SAID: Cell<bool> = const { Cell::new(false) });
    if !SAID.replace(true) {
        // There is a screen to touch before the first finger comes, or that one would not scroll.
        input.events.push(Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(u64::MAX),
            phase: TouchPhase::Cancel,
            pos: egui::Pos2::ZERO,
            force: None,
        });
    }
    input.safe_area_insets = Some(SafeAreaInsets(margin(ctx)));
    input.system_theme = Some(if DARK.load(Relaxed) { Theme::Dark } else { Theme::Light });
    paces(input);
    STEP.set(WENT.swap(false, Relaxed));
    pastes(input);
    // Before the keys are taken: who leaves looks for them first.
    let says = |event: &Event| !matches!(event, Event::WindowFocused(_));
    // It is said first, for who leaves in between.
    let drew = DREW.swap(true, SeqCst);
    if HIDDEN.load(SeqCst) && keys::is_heard() && !input.events.iter().any(says) {
        DREW.store(drew, SeqCst);
    }
    keys::gives(ctx, input, own, super::pasting::given());
}

/// Says that a finger moves what is there, which stays said for longer than this waits to say it again.
fn paces(input: &RawInput) {
    const AGAIN: Duration = Duration::from_secs(1);
    thread_local!(static SAID: Cell<Option<Instant>> = const { Cell::new(None) });
    let is_finger = |event: &Event| matches!(event, Event::Touch { phase, .. } if *phase != TouchPhase::Cancel);
    if input.events.iter().any(is_finger) && SAID.get().is_none_or(|said| said.elapsed() >= AGAIN) {
        SAID.set(Some(Instant::now()));
        java::moves();
    }
}

/// Keeps for itself the finger that presses the word that pastes: no field is to lose the keyboard for it.
fn pastes(input: &mut RawInput) {
    thread_local!(static HOLDS: Cell<bool> = const { Cell::new(false) });
    let Ok(mut pastes) = super::PASTES.lock() else { return };
    // It is said as a page has it, whatever the size of the window is set to.
    let zoom = CTX.get().map_or(1.0, Context::zoom_factor);
    let place = pastes.0 / zoom;
    let is_on =
        |event: &Event| matches!(event, Event::PointerButton { pos, pressed: true, .. } if place.contains(*pos));
    if place != Rect::ZERO && place.is_positive() && input.events.iter().any(is_on) {
        HOLDS.set(true);
    }
    if HOLDS.get() {
        input.events.retain(|event| {
            match event {
                Event::PointerButton { pos, pressed: false, .. } if HOLDS.replace(false) => {
                    pastes.1 |= place.contains(*pos);
                }
                // The system took the finger for itself.
                Event::PointerGone => HOLDS.set(false),
                _ => {}
            }
            !matches!(
                event,
                Event::PointerButton { .. } | Event::PointerMoved(_) | Event::PointerGone | Event::Touch { .. }
            )
        });
    }
}

/// Ends a frame, given what is around the window.
pub fn rest(ctx: &Context, ground: Color32) {
    thread_local!(static GROUND: Cell<Option<bool>> = const { Cell::new(None) });
    let is_light = ground.intensity() > 0.5;
    if GROUND.replace(Some(is_light)) != Some(is_light) {
        java::bars(is_light);
    }
    // The first picture is on its way to the screen once the next one is drawn.
    thread_local!(static FIRST: Cell<Option<u64>> = const { Cell::new(None) });
    thread_local!(static DRAWN: Cell<bool> = const { Cell::new(false) });
    let frame = ctx.cumulative_frame_nr();
    match FIRST.get() {
        None => {
            FIRST.set(Some(frame));
            ctx.request_repaint();
        }
        // One frame can be drawn several times before any of it shows.
        Some(first) if frame > first && !DRAWN.replace(true) => java::drawn(),
        _ => {}
    }
    keys::rest(ctx);
    // Nothing in the window had a use for the step back.
    if STEP.replace(false) {
        java::goes();
    }
}
