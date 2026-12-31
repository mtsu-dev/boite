//! Where a page begins: what `page/window.html` calls once the program is there.

use super::{location, reader, storage};
use crate::{App, Desk, Words, dialogs, kept::On, notices::system, pages::Page};
use eframe::{WebOptions, WebRunner};
use egui::{Context, Popup};
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};
use tokio::sync::Notify;
use wasm_bindgen::{JsCast, JsValue, closure::Closure, prelude::wasm_bindgen};
use web_sys::{HtmlCanvasElement, Storage};

/// Draws the window in this canvas until the page is closed.
#[wasm_bindgen]
pub async fn open(canvas: HtmlCanvasElement) -> Result<(), JsValue> {
    let options = WebOptions { max_fps: None, ..WebOptions::default() };
    let runner = WebRunner::new();
    let same = runner.clone();
    let app = |cc: &eframe::CreationContext| {
        // What a finger that rests does comes as soon as elsewhere on a phone.
        cc.egui_ctx.options_mut(|options| options.input_options.max_click_duration = 0.5);
        reader::begin(&cc.egui_ctx);
        dialogs::begin(&cc.egui_ctx);
        leaves(same, cc.egui_ctx.clone());
        let app = App::on(&cc.egui_ctx, Desk::plain("".into()), Words::of_system())?.telling(system::desk());
        Ok(Box::new(app) as Box<dyn eframe::App>)
    };
    runner.start(canvas, options, Box::new(app)).await
}

/// Has the window write down what is in it each time the page is put away. A phone may end it then without a word.
fn leaves(runner: WebRunner, ctx: Context) -> Option<()> {
    let hears = Closure::<dyn FnMut(_)>::new(move |event: web_sys::Event| {
        if (event.type_() == "pagehide" || is_hidden())
            && let Some(mut app) = runner.app_mut::<App>()
        {
            app.leaves(&ctx);
        }
    });
    let hears = hears.into_js_value();
    let window = web_sys::window()?;
    window.add_event_listener_with_callback("pagehide", hears.unchecked_ref()).ok()?;
    window.document()?.add_event_listener_with_callback("visibilitychange", hears.unchecked_ref()).ok()
}

/// What the browser holds of a step that goes back to the list.
const INSIDE: &str = "inside";
/// Whether what was chosen in the list showed, for a page that is loaded again.
const IN: &str = "boite.window.in";

/// What the button and the gesture that go back do here: the first of them leaves what was chosen for the list.
struct Back {
    went: Rc<Cell<bool>>,
    /// How many times the window went back itself, which the browser says later in the same way.
    own: Rc<Cell<u32>>,
    inside: bool,
}

impl Back {
    fn new(ctx: &Context) -> Option<Self> {
        let (went, own) = (Rc::new(Cell::new(false)), Rc::new(Cell::new(0_u32)));
        let (goes, mine, wakes) = (went.clone(), own.clone(), ctx.clone());
        let hears = Closure::<dyn FnMut()>::new(move || {
            if let Some(left) = mine.get().checked_sub(1) {
                return mine.set(left);
            }
            goes.set(true);
            wakes.request_repaint();
        });
        web_sys::window()?.add_event_listener_with_callback("popstate", hears.as_ref().unchecked_ref()).ok()?;
        // It lives as long as the page does.
        hears.forget();
        // One that is loaded again keeps the steps that it had.
        let history = web_sys::window()?.history().ok()?;
        let inside = history.state().is_ok_and(|state| state.as_string().as_deref() == Some(INSIDE));
        Some(Self { went, own, inside })
    }

    /// Whether the person went back to the list, given whether something of it shows.
    fn tend(&mut self, inside: bool) -> bool {
        let went = self.went.take();
        self.inside &= !went;
        if inside != self.inside && !went {
            self.inside = inside;
            if let Some(history) = web_sys::window().and_then(|window| window.history().ok()) {
                if inside {
                    let _ = history.push_state(&INSIDE.into(), "");
                } else if history.back().is_ok() {
                    self.own.set(self.own.get() + 1);
                }
            }
            return false;
        }
        went && inside
    }
}

thread_local! {
    static BACK: RefCell<Option<Back>> = const { RefCell::new(None) };
}

/// Whether the person went back to the list from what was chosen in it, given whether that shows.
pub fn back(ctx: &Context, inside: bool) -> bool {
    BACK.with_borrow_mut(|back| {
        if back.is_none() {
            *back = Back::new(ctx);
        }
        let went = back.as_mut().is_some_and(|back| back.tend(inside));
        if went && Popup::is_any_open(ctx) {
            // What is over it goes first, and the next one is for the list.
            Popup::close_all(ctx);
            ctx.request_repaint();
            return false;
        }
        went
    })
}

/// What the address of this page says of something.
fn said(name: &str) -> Option<String> {
    let query = location()?.search().ok()?;
    let parts = query.trim_start_matches('?').split('&').filter_map(|part| part.split_once('='));
    parts.filter(|(of, _)| *of == name).map(|(_, said)| said.into()).next()
}

/// Has the address say no more than where this page is.
fn plain() -> Option<()> {
    let history = web_sys::window()?.history().ok()?;
    history.replace_state_with_url(&JsValue::NULL, "", Some(&location()?.pathname().ok()?)).ok()
}

/// What this page holds until it is let in.
const GRANT: &str = "boite.window.grant";

fn session() -> Option<Storage> {
    web_sys::window()?.session_storage().ok()?
}

/// What a pairing link gave this page, and the secret that says that it is the same one that asks again. It is good for
/// one device, so it stays until the core answers, whatever the network does. It leaves the address, where a person would
/// share it.
pub fn grant() -> Option<(String, String)> {
    let kept = session()?;
    if let Some(grant) = said("grant") {
        let secret = api::random::<32>("non_");
        kept.set_item(GRANT, &format!("{grant} {}", String::from_utf8_lossy(&secret))).ok()?;
        plain();
    }
    let kept = kept.get_item(GRANT).ok()??;
    kept.split_once(' ').map(|(grant, secret)| (grant.into(), secret.into()))
}

/// Whether a link brought it to another machine: that of a page is the one it came from.
pub const fn is_led() -> bool {
    false
}

/// Lets go of it: the core answered.
pub fn granted(given: &str) {
    if grant().is_some_and(|(grant, _)| grant == given)
        && let Some(kept) = session()
    {
        let _ = kept.remove_item(GRANT);
    }
}

/// Where the notification that opened this page leads, and the machine it is of when that is another one.
pub fn pressed() -> Option<(Option<String>, On)> {
    let to = if said("limits").is_some() {
        Some(On::Settings(Page::Limits))
    } else {
        said("thread")?.parse().ok().map(On::Thread)
    };
    let machine = said("member");
    plain();
    Some((machine, to?))
}

/// Says whether what was chosen in the list shows.
pub fn is_in(now: bool) {
    thread_local!(static SAID: Cell<Option<bool>> = const { Cell::new(None) });
    if SAID.replace(Some(now)) != Some(now)
        && let Some(kept) = session()
    {
        let _ = if now { kept.set_item(IN, "yes") } else { kept.remove_item(IN) };
    }
}

/// Whether it did when this page was loaded before.
pub fn was_in() -> bool {
    session().and_then(|kept| kept.get_item(IN).ok()?).is_some()
}

/// Whether nobody sees this page.
pub fn is_hidden() -> bool {
    web_sys::window().and_then(|window| window.document()).is_some_and(|document| document.hidden())
}

/// Until this page is seen again, or its device has a network again.
pub async fn is_back() {
    thread_local!(static BACK: Rc<Notify> = {
        let back = Rc::new(Notify::new());
        let tells = back.clone();
        let hears = Closure::<dyn FnMut()>::new(move || {
            if !is_hidden() {
                tells.notify_waiters();
            }
        });
        let hears = hears.into_js_value();
        if let Some(window) = web_sys::window() {
            for event in ["online", "pageshow"] {
                let _ = window.add_event_listener_with_callback(event, hears.unchecked_ref());
            }
            if let Some(document) = window.document() {
                let _ = document.add_event_listener_with_callback("visibilitychange", hears.unchecked_ref());
            }
        }
        back
    });
    let back = BACK.with(Rc::clone);
    back.notified().await;
}

/// The other machines that gave this page a key.
pub fn cores() -> Vec<String> {
    let Some(storage) = storage() else { return Vec::new() };
    let names = (0..storage.length().unwrap_or_default()).filter_map(|at| storage.key(at).ok()?);
    names.filter_map(|name| Some(name.strip_prefix(super::TOKEN)?.strip_prefix('.')?.into())).collect()
}

/// Keeps what lets this page in from now on, at the one address it has.
pub fn keep(_: &str, token: &str, _: bool) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(super::TOKEN, token);
    }
}

/// Lets go of this one, which lets nobody in any more. Another tab may have been given a new one since.
pub fn lose(token: Option<&str>) {
    if let Some(storage) = storage().filter(|_| token.is_some() && super::token().as_deref() == token) {
        let _ = storage.remove_item(super::TOKEN);
    }
}

/// The key that another machine of the group gave this page.
pub fn key(core: &str) -> Option<String> {
    storage()?.get_item(&format!("{}.{core}", super::TOKEN)).ok()?.filter(|key| !key.is_empty())
}

pub fn keep_of(core: &str, key: &str) {
    if let Some(storage) = storage() {
        let _ = storage.set_item(&format!("{}.{core}", super::TOKEN), key);
    }
}

pub fn drop(core: &str) {
    if let Some(storage) = storage() {
        let _ = storage.remove_item(&format!("{}.{core}", super::TOKEN));
    }
}

/// Says that there is a screen to touch before the first finger comes, or that one would not scroll.
pub fn hears(input: &mut egui::RawInput, _: &str) {
    thread_local!(static SAID: Cell<bool> = const { Cell::new(false) });
    if super::is_touched() && !SAID.replace(true) {
        input.events.push(egui::Event::Touch {
            device_id: egui::TouchDeviceId(0),
            id: egui::TouchId(u64::MAX),
            phase: egui::TouchPhase::Cancel,
            pos: egui::Pos2::ZERO,
            force: None,
        });
    }
}
