//! The browser of the agent: its tabs, which a person opens and closes too, and the page as the core draws it, in which
//! they click and write.

pub(super) mod address;
mod deeds;
mod display;
mod hands;
mod line;
mod over;
mod report;
mod stream;
mod strip;
mod takes;
mod tools;
mod view;

pub use hands::is_in_page;
pub use over::{ground, paused};
pub use takes::Film;

use super::{
    Asks, Layout, Pane, Wish,
    cover::lifted,
    page::{Page, Writes},
};
use crate::{
    app::{Order, View},
    pictures,
};
use api::{
    ThreadId,
    browser::{
        self, Action, Changed, ColorScheme, Command, Frame, FrameAnswer, FrameParams, Status, Stream, StreamParams,
        StreamPath, Tab, Tabs,
    },
    threads::ThreadParams,
};
use client::Told;
use deeds::{Deed, command};
use egui::{ColorImage, Id, TextureHandle, Ui, Vec2};
use over::Choice;
use std::{
    rc::Rc,
    thread,
    time::{Duration, Instant},
};

/// No picture is drawn from more points than this on its longest side.
const LARGEST: u32 = 2048;
/// The core makes no narrower one.
const NARROWEST: u32 = 160;
/// For how long after they did something in a page an agent does not take a person to another one.
const HOLD: Duration = Duration::from_secs(15);
/// For how long after a click a tab that comes is of that one.
const LEADS: Duration = Duration::from_secs(5);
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
    edits: Writes,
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
    /// When they did last what may open a tab.
    led: Option<Instant>,
    /// Why the last thing was not done, and whether it was in the page, whose next picture says that it is past.
    failed: Option<(String, bool)>,
    /// What of that shows over the page, and until when.
    told: Option<(String, f64)>,
    /// The list that a click in the page opened.
    choice: Option<Choice>,
    /// What to put on the clipboard, and whether that is not all of it.
    copied: Option<(String, bool)>,
    hand: hands::Hand,
    line: line::Line,
    /// The tab the strip was moved to last.
    strip: Option<String>,
    /// Whether the person asked to see the pages. Not read yet without one.
    seen: Option<bool>,
    /// The last picture stays, and nothing is done in it.
    paused: bool,
    /// How many points of the screen a page has across.
    wide: u32,
    /// What the page in view said, in its place.
    report: Option<report::Report>,
    takes: takes::Takes,
    film: Film,
    /// The size a person writes for a page.
    size: [String; 2],
    /// The colours a tab was given last from here: the core does not say them.
    scheme: Option<(String, ColorScheme)>,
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

    /// Has the pictures of the tab in view come, each once the page changed, as long as somebody looks at them.
    fn next(&mut self, asks: &Asks) {
        let wants = self.seen == Some(true) && !self.paused && self.report.is_none() && !self.asked;
        let Some(tab) = self.watched().filter(|_| wants) else { return };
        let (tab_id, run) = (Some(tab.tab_id.clone()), self.run);
        self.asked = true;
        let wide = self.wide.max(NARROWEST);
        let params = StreamParams { thread_id: asks.thread, tab_id, max_width: Some(wide), quality: None };
        asks.ask::<Self, Stream>(params, move |pane, answer, asks| {
            if pane.run != run {
                return;
            }
            match answer {
                Ok(StreamPath::Open { path }) => pane.stream = stream::follow(path, (run, wide), asks),
                Ok(StreamPath::Pull { .. }) => pane.pull(asks),
                Err(problem) => {
                    pane.failed = Some((problem, true));
                    pane.again(asks);
                }
            }
        });
    }

    /// The pictures are as dense as the screen, once the panel has its size.
    fn widen(&mut self, ui: &Ui) {
        let shown = self.zoom.zip(self.frame.as_ref()).map(|(zoom, frame)| frame.width as f32 * zoom);
        let wide = shown.unwrap_or_else(|| ui.max_rect().width()) * ui.ctx().pixels_per_point();
        if self.wide == 0 || !ui.input(|input| input.pointer.any_down()) {
            self.wide = (wide as u32).clamp(NARROWEST, LARGEST);
            self.stream.iter().for_each(|stream| stream.widen(self.wide));
        }
    }

    /// Asks for one picture of a tab that has no stream, and for the next after a while.
    fn pull(&mut self, asks: &Asks) {
        let (tab_id, run) = (self.watched().map(|tab| tab.tab_id.clone()), self.run);
        let after = self.frame.as_ref().map(|page| page.id.clone());
        let max_width = Some(self.wide.max(NARROWEST));
        let params = FrameParams { thread_id: asks.thread, tab_id, max_width, quality: None, after };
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
                pane.frames(Some(image), page, asks);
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
    fn frames(&mut self, image: Option<ColorImage>, page: browser::Page, asks: &Asks) {
        let before = self.frame.as_ref();
        // Who writes another one there goes on.
        if !self.edits.on && before.is_none_or(|before| before.url != page.url) {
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
        self.goes(asks);
    }

    /// Begins with the pictures of the tab in view, if that is another one than `before`.
    fn turns(&mut self, before: Option<String>, asks: &Asks) {
        if before != self.watched().map(|tab| tab.tab_id.clone()) {
            (self.frame, self.fits, self.choice, self.report, self.paused) = (None, None, None, None, false);
            self.line.anew();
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
}

impl Pane for Browser {
    fn ask(&mut self, asks: &Asks) {
        self.thread = Some(asks.thread);
        // It asks again whenever an answer ends: what a person is doing in the page goes on.
        self.anew();
        // What came of the page that was opening was said while another surface was in front. The core has it as the
        // current one: it shows, unless a person chose another tab since.
        if std::mem::take(&mut self.draft.opens) && self.draft.on {
            self.look(None, asks);
        }
        asks.ask::<Self, Status>(ThreadParams { thread_id: asks.thread }, |pane, tabs, asks| pane.put(tabs, asks));
    }

    /// Opens the page that the core serves in a tab of its own.
    fn aim(&mut self, url: &str, asks: &Asks) {
        let action = Action::Open { url: url.into(), profile: None, reuse: false, manual: false };
        self.seen = Some(true);
        asks.ask::<Self, Command>(command(asks.thread, None, action), |pane, opened, asks| match opened {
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
            let is_new = |tab: &&Tab| self.live().iter().all(|one| one.tab_id != tab.tab_id);
            let came = tabs.iter().find(is_new).map(|tab| tab.tab_id.clone());
            self.put(Ok(Tabs { live, tabs, available, reason }), asks);
            // What a click of theirs opens is in front, as in any browser. Not over the address they write since.
            let led = !self.draft.on && self.led.is_some_and(|at| at.elapsed() < LEADS);
            if came.is_some() && !show && led {
                self.led = None;
                self.look(came, asks);
            }
        }
    }

    fn heed(&mut self, layout: &Layout) {
        self.film = layout.film;
    }

    /// Nobody looks at it any more: no picture comes until it asks again.
    fn leave(&mut self) {
        self.anew();
        self.line.anew();
    }

    /// What was done in the page and has no answer yet holds back the rest.
    fn is_patient(&self) -> bool {
        self.line.is_held()
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if let Some(report) = self.report.as_mut().filter(|_| key != DO) {
            report.page.flip(key);
        }
        for deed in std::mem::take(&mut self.deeds) {
            self.act(deed, asks);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        // That of a mochi is only watched: it opens the pages itself.
        let is_ready = matches!(&self.tabs, Some(Ok(tabs)) if tabs.available);
        if is_ready && view.mochi().is_some() && self.live().is_empty() {
            return over::dark(ui, view.set);
        }
        self.widen(ui);
        // From a browser of this computer nothing goes anywhere: there is no cover to lift.
        let lifted = lifted(ui.ctx(), Id::unique("browser seen").with(self.thread), self.seen) || !view.store.afar;
        if self.seen.is_none() {
            self.seen = Some(lifted);
            if lifted {
                self.does(Deed::Watch(true), orders);
            }
        }
        self.takes = takes::Takes::of(ui.ctx());
        if let (Some(Ok(tabs)), Some(thread)) = (&self.tabs, self.thread) {
            self.takes.lose(thread, |tab| tabs.tabs.iter().any(|one| one.tab_id == *tab));
        }
        let said = match &self.tabs {
            Some(Ok(tabs)) if tabs.available => return self.browse(ui, view, orders),
            Some(Ok(tabs)) => Some(over::unavailable(view, tabs)),
            Some(Err(problem)) => Some(problem.clone()),
            None => None,
        };
        self.page.show(ui, view, self.revision, orders, |rows| rows.missing(said.as_ref()));
    }
}
