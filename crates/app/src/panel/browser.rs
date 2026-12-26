//! The browser of the agent: its tabs, which a person opens and closes too, and the page as the core draws it, in which
//! they click and write.

mod address;
mod hands;
mod over;
mod stream;
mod strip;
mod view;

use super::{Asks, Pane, Wish, page::Page};
use crate::{
    app::{Order, View},
    pictures,
};
use api::{
    ThreadId,
    browser::{
        self, Action, Changed, Command, CommandParams, Frame, FrameAnswer, FrameParams, Gesture, Input, InputParams,
        PasskeyCancel, PasskeyCancelParams, Selection, SelectionParams, Status, Stream, StreamParams, StreamPath, Tab,
        Tabs,
    },
    threads::ThreadParams,
};
use client::Told;
use egui::{ColorImage, TextureHandle, Ui, Vec2};
use over::Choice;
use std::{
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

/// No picture is drawn from more points than this on its longest side.
const LARGEST: u32 = 2048;
/// For how long after they did something in a page an agent does not take a person to another one.
const HOLD: Duration = Duration::from_secs(15);
/// How long after a picture the next one is asked for, of a tab that has no stream: once it changed, and when it did not.
const APART: Duration = Duration::from_millis(150);
const STILL: Duration = Duration::from_millis(1500);
/// The first wait after pictures that did not come.
const AGAIN: Duration = Duration::from_millis(300);
/// What the surface is told once there is something to ask the core, by a name no tab has.
const DO: &str = "//do";

#[derive(Default)]
pub struct Browser {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    tabs: Option<Result<Rc<Tabs>, String>>,
    /// The tab a person chose to look at. Without one, that of the agent.
    tab: Option<String>,
    /// Another number each time the pictures begin anew: an answer to an older question asks for no more.
    run: u64,
    /// The pictures come, or will.
    asked: bool,
    stream: Option<stream::Held>,
    /// How many times in a row they did not come.
    failures: u32,
    frame: Option<browser::Page>,
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    address: String,
    /// The size the page was given to fill the panel.
    fits: Option<(u32, u32)>,
    /// How much larger than its points the page shows. As large as the panel without one.
    zoom: Option<f32>,
    /// What of the page is in the middle, from 0 to 1, and whether to bring it there.
    middle: (Vec2, bool),
    draft: Draft,
    /// What a person did since the core was last asked, in order.
    deeds: Vec<Deed>,
    /// When they last did something in the page.
    drove: Option<Instant>,
    /// Why the last thing was not done, and whether it was in the page, whose next picture says that it is past.
    failed: Option<(String, bool)>,
    /// What of that shows over the page, and until when.
    told: Option<(String, f64)>,
    /// The list that a click in the page opened.
    choice: Option<Choice>,
    /// What to put on the clipboard, and whether that is not all of it.
    copied: Option<(String, bool)>,
    /// The tab the strip was moved to last.
    strip: Option<String>,
}

/// A tab that has no page yet.
#[derive(Default)]
struct Draft {
    on: bool,
    /// It came just now: its field takes the keyboard.
    new: bool,
    address: String,
    opens: bool,
}

/// What a person asks of the browser.
enum Deed {
    Look(String),
    Open(String),
    Close(String),
    /// The sign-ins of another profile for a tab.
    Switch(String, String),
    /// Refuses the passkey a page asks for.
    Refuse(String),
    Did(Gesture),
    Copy {
        cut: bool,
    },
}

impl Browser {
    fn does(&mut self, deed: Deed, orders: &mut Vec<Order>) {
        self.deeds.push(deed);
        orders.push(Order::Panel(Wish::Flip(DO.into())));
    }

    fn live(&self) -> &[Tab] {
        match &self.tabs {
            Some(Ok(tabs)) if tabs.live => &tabs.tabs,
            _ => &[],
        }
    }

    /// The tab in view.
    fn watched(&self) -> Option<&Tab> {
        let tabs = self.live();
        let chosen = tabs.iter().find(|tab| self.tab.as_ref() == Some(&tab.tab_id));
        chosen.or_else(|| tabs.iter().find(|tab| tab.active)).or_else(|| tabs.first())
    }

    /// Whether a new tab shows: there is always one when there is no other.
    fn drafts(&self) -> bool {
        self.draft.on || self.live().is_empty()
    }

    /// Has the pictures of the tab in view come, each once the page changed.
    fn next(&mut self, asks: &Asks) {
        let Some(tab) = self.watched().filter(|_| !self.asked) else { return };
        let (tab_id, run) = (Some(tab.tab_id.clone()), self.run);
        self.asked = true;
        let params = StreamParams { thread_id: asks.thread, tab_id, max_width: None, quality: None };
        asks.ask::<Self, Stream>(params, move |pane, answer, asks| {
            if pane.run != run {
                return;
            }
            match answer {
                Ok(StreamPath::Open { path }) => pane.stream = stream::follow(path, run, asks),
                Ok(StreamPath::Pull { .. }) => pane.pull(asks),
                Err(problem) => {
                    pane.failed = Some((problem, true));
                    pane.again(asks);
                }
            }
        });
    }

    /// Asks for one picture of a tab that has no stream, and for the next after a while.
    fn pull(&mut self, asks: &Asks) {
        let (tab_id, run) = (self.watched().map(|tab| tab.tab_id.clone()), self.run);
        let after = self.frame.as_ref().map(|page| page.id.clone());
        let params = FrameParams { thread_id: asks.thread, tab_id, max_width: None, quality: None, after };
        let read = |answer: Result<FrameAnswer, String>| match answer.ok()? {
            FrameAnswer::New(picture) => Some(Some((pictures::decode(&picture.base64, LARGEST)?, picture.page))),
            FrameAnswer::Same { .. } => Some(None),
        };
        asks.read::<Self, Frame, _>(params, read, move |pane, answer, asks| {
            if pane.run != run {
                return;
            }
            let Some(answer) = answer else { return pane.again(asks) };
            let wait = if answer.is_some() { APART } else { STILL };
            if let Some((image, page)) = answer {
                pane.frames(Some(image), page);
            }
            pane.later(wait, asks, Self::pull);
        });
    }

    /// Begins anew after what went wrong, a little later each time.
    fn again(&mut self, asks: &Asks) {
        let wait = AGAIN * 2_u32.pow(self.failures.min(5));
        self.failures += 1;
        self.later(wait, asks, |pane, asks| {
            pane.asked = false;
            pane.next(asks);
        });
    }

    fn later(&self, wait: Duration, asks: &Asks, does: fn(&mut Self, &Asks)) {
        let run = self.run;
        asks.aside::<Self, _>(
            move || thread::sleep(wait),
            move |pane, (), asks| {
                if pane.run == run {
                    does(pane, asks);
                }
            },
        );
    }

    /// What is seen from now on. Without a picture, the last one stays, on a page that has another title.
    fn frames(&mut self, image: Option<ColorImage>, page: browser::Page) {
        let before = self.frame.as_ref();
        if before.is_none_or(|before| before.url != page.url) {
            self.address.clone_from(&page.url);
        }
        // A list belongs to the page it was opened on.
        if before.is_none_or(|before| (before.width, before.height) != (page.width, page.height)) {
            self.choice = None;
        }
        self.failed.take_if(|(_, within)| *within);
        self.failures = 0;
        self.came = image.or(self.came.take());
        self.frame = Some(page);
    }

    /// Begins with the pictures of the tab in view, if that is another one than `before`.
    fn turns(&mut self, before: Option<String>, asks: &Asks) {
        if before != self.watched().map(|tab| tab.tab_id.clone()) {
            (self.frame, self.fits, self.choice) = (None, None, None);
            self.anew();
        }
        self.next(asks);
    }

    /// Lets go of the pictures that come.
    fn anew(&mut self) {
        (self.stream, self.asked, self.failures, self.run) = (None, false, 0, self.run + 1);
    }

    fn look(&mut self, tab: Option<String>, asks: &Asks) {
        let before = self.watched().map(|tab| tab.tab_id.clone());
        (self.tab, self.draft.on) = (tab, false);
        self.turns(before, asks);
    }

    fn put(&mut self, tabs: Result<Tabs, String>, asks: &Asks) {
        let before = self.watched().map(|tab| tab.tab_id.clone());
        let known = |tab: &String| tabs.iter().flat_map(|tabs| &tabs.tabs).any(|one| one.tab_id == *tab);
        self.tab.take_if(|tab| !known(tab));
        self.tabs = Some(tabs.map(Rc::new));
        self.revision += 1;
        self.turns(before, asks);
    }

    fn act(&mut self, deed: Deed, asks: &Asks) {
        let thread_id = asks.thread;
        let command = |tab_id, action| CommandParams { thread_id, tab_id, script: None, action, boiteos: None };
        if !matches!(deed, Deed::Did(_) | Deed::Copy { .. }) {
            self.failed = None;
        }
        match deed {
            Deed::Look(tab) => self.look(Some(tab), asks),
            Deed::Open(url) => {
                self.draft.opens = true;
                // One that is chosen while the page opens stays in view.
                let before = self.tab.clone();
                let open = Action::Open { url, profile: None, reuse: false, manual: true };
                asks.ask::<Self, Command>(command(None, open), move |pane, answer, asks| {
                    pane.draft.opens = false;
                    match answer {
                        Ok(reply) if pane.tab == before => pane.look(reply.tab_id, asks),
                        Ok(_) => pane.draft.on = false,
                        Err(problem) => pane.failed = Some((problem, false)),
                    }
                });
            }
            Deed::Close(tab) => {
                let close = command(Some(tab.clone()), Action::Close { manual: true });
                asks.ask::<Self, Command>(close, move |_, answer, asks| {
                    if let Err(problem) = answer {
                        still(tab, problem, asks);
                    }
                });
            }
            Deed::Switch(tab, profile) => {
                let switch = command(Some(tab), Action::ProfileSwitch { profile });
                asks.ask::<Self, Command>(switch, |pane, answer, asks| {
                    pane.failed = answer.err().map(|problem| (problem, false));
                    pane.frame = None;
                    pane.anew();
                    pane.next(asks);
                });
            }
            Deed::Refuse(request_id) => {
                asks.ask::<Self, PasskeyCancel>(PasskeyCancelParams { thread_id, request_id }, |pane, answer, _| {
                    pane.failed = answer.err().map(|problem| (problem, false));
                });
            }
            Deed::Did(input) => self.input(input, asks),
            Deed::Copy { cut } => {
                let Some(frame_id) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
                asks.ask::<Self, Selection>(SelectionParams { thread_id, frame_id }, move |pane, answer, asks| {
                    match answer {
                        Ok(answer) if answer.text.is_empty() => {}
                        Ok(answer) => {
                            let whole = !answer.truncated;
                            pane.copied = Some((answer.text, answer.truncated));
                            // What was not copied is nowhere else.
                            if cut && whole {
                                pane.input(Gesture::Press { keys: vec!["Backspace".into()] }, asks);
                            }
                        }
                        Err(problem) => pane.failed = Some((problem, true)),
                    }
                });
            }
        }
    }

    fn input(&mut self, input: Gesture, asks: &Asks) {
        let Some(frame_id) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
        let fits = matches!(input, Gesture::Viewport { .. });
        if !fits {
            // The page is theirs for a while, in the tab they are in.
            (self.tab, self.drove) = (self.watched().map(|tab| tab.tab_id.clone()), Some(Instant::now()));
        }
        let tapped = if let Gesture::Tap { at, .. } = &input { Some(*at) } else { None };
        let params = InputParams { thread_id: asks.thread, frame_id, input };
        asks.ask::<Self, Input>(params, move |pane, answer, _| match answer {
            Ok(answer) => {
                pane.choice = answer.picker.zip(tapped).and_then(|(picker, at)| Choice::of(picker, at));
            }
            Err(problem) if !fits => pane.failed = Some((problem, true)),
            Err(_) => {}
        });
    }
}

/// A tab that did not close may be gone already, which is what was wanted.
fn still(tab: String, problem: String, asks: &Asks) {
    asks.ask::<Browser, Status>(ThreadParams { thread_id: asks.thread }, move |pane, tabs, asks| match tabs {
        Ok(tabs) if tabs.tabs.iter().all(|one| one.tab_id != tab) => pane.put(Ok(tabs), asks),
        _ => pane.failed = Some((problem, false)),
    });
}

impl Pane for Browser {
    fn ask(&mut self, asks: &Asks) {
        self.thread = Some(asks.thread);
        self.anew();
        // What came of the page that was opening was said while another surface was in front.
        if std::mem::take(&mut self.draft.opens) {
            self.draft.on = false;
        }
        asks.ask::<Self, Status>(ThreadParams { thread_id: asks.thread }, |pane, tabs, asks| pane.put(tabs, asks));
    }

    /// Opens the page that the core serves in a tab of its own.
    fn aim(&mut self, url: &str, asks: &Asks) {
        let action = Action::Open { url: url.into(), profile: None, reuse: false, manual: false };
        let open = CommandParams { thread_id: asks.thread, tab_id: None, script: None, action, boiteos: None };
        asks.ask::<Self, Command>(open, |pane, opened, asks| match opened {
            Ok(opened) => pane.look(opened.tab_id, asks),
            Err(problem) => pane.failed = Some((problem, false)),
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let Ok(changed) = told.read::<Changed>() else {
            return;
        };
        if changed.thread_id == asks.thread {
            let Changed { live, tabs, show, .. } = changed;
            // The agent shows a page: it comes, unless a person is busy in another.
            if show && live && self.drove.is_none_or(|at| at.elapsed() >= HOLD) {
                self.look(None, asks);
            }
            let known = self.tabs.as_ref().and_then(|tabs| tabs.as_ref().ok());
            let (available, reason) = known.map_or((true, None), |tabs| (tabs.available, tabs.reason.clone()));
            self.put(Ok(Tabs { live, tabs, available, reason }), asks);
        }
    }

    fn flip(&mut self, _: &str, asks: &Asks) {
        for deed in std::mem::take(&mut self.deeds) {
            self.act(deed, asks);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let said = match &self.tabs {
            Some(Ok(tabs)) if tabs.available => return self.browse(ui, view, orders),
            Some(Ok(tabs)) => Some(over::unavailable(view, tabs)),
            Some(Err(problem)) => Some(problem.clone()),
            None => None,
        };
        self.page.show(ui, view, self.revision, orders, |rows| rows.missing(said.as_ref()));
    }
}
