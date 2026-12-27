//! The phones and the emulators of the machine of the core: which there are, and the screen of those that are open here,
//! which a person touches and writes in.

mod acts;
mod picker;
mod touch;
mod view;

pub use touch::is_in_screen;

use super::{Asks, Pane, Wish, cover::lifted, page::Page};
use crate::{
    app::{Order, View},
    link::Again,
    pictures, shown,
    texts::Text,
    words::Words,
};
use acts::Todo;
use api::{
    ThreadId,
    mobiles::{
        Changed, Close, CloseParams, DeviceParams, Frame, FrameParams, Framed, List, Listed, MobileId, Open,
        OpenParams, Readiness, Screenshot, Sessions, Shot, Shown,
    },
    threads::ThreadParams,
};
use base64::prelude::{BASE64_STANDARD, Engine};
use client::Told;
use egui::{ColorImage, Id, TextureHandle, Ui, Vec2};
use std::{collections::VecDeque, path::PathBuf, rc::Rc, time::Duration};

/// The widest picture the core is asked for.
const LARGEST: u32 = 2048;
const NARROWEST: u32 = 160;
/// No event says that a screen changed. While it is in view it is looked at again this long after a picture that was
/// new, then later and later while it stays the same.
const MOVES: Duration = Duration::from_millis(250);
const STILL: [(u32, Duration); 2] = [(10, Duration::from_millis(1500)), (3, Duration::from_millis(800))];
/// The first wait after a picture that did not come, and the longest.
const AGAIN: Duration = Duration::from_millis(1200);
const LONGEST: Duration = Duration::from_secs(8);
/// What the surface is told once there is something to ask the core.
const DO: &str = "//do";
/// The same for the button of the cover.
const SHOWS: &str = "//show";
/// The same for a line of the list, before the name of its device.
const OPENS: &str = "//open ";

#[derive(Default)]
pub struct Devices {
    page: Page,
    revision: u64,
    thread: Option<ThreadId>,
    /// Those that are open here.
    open: Option<Result<Rc<Vec<Shown>>, String>>,
    /// All that the machine has, asked for when there is one to choose.
    list: Option<Result<Rc<Listed>, String>>,
    /// The person chooses one more.
    picks: bool,
    /// The one they are opening.
    opens: Option<MobileId>,
    /// The one in view, unless it is the first.
    device: Option<MobileId>,
    /// Whether the person asked to see them. Not read yet without one.
    seen: Option<bool>,
    paused: bool,
    /// Another number each time the pictures begin anew.
    run: u64,
    /// The next one, which was asked for.
    asked: Option<Again>,
    /// How long after the last one it is.
    wait: Duration,
    /// How many in a row did not come.
    failures: u32,
    wide: u32,
    /// The name of the last picture, and the size of the screen it is of.
    frame: Option<(String, Vec2)>,
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    /// Why the picture is not that of now.
    stale: Option<String>,
    /// Why the last thing was not done.
    problem: Option<Why>,
    saved: Option<PathBuf>,
    copied: Option<String>,
    deeds: Vec<Deed>,
    /// What waits for its turn on the device in view.
    todo: VecDeque<Todo>,
    busy: bool,
    touch: touch::Hand,
}

/// In the words of the core, or in those of the window.
enum Why {
    Said(String),
    Known(Text),
}

impl Why {
    fn say(&self, words: &Words) -> &str {
        match self {
            Self::Said(said) => said,
            Self::Known(text) => words.say(*text),
        }
    }
}

/// What a person asks of the surface.
enum Deed {
    Refresh,
    Pick(bool),
    Open(MobileId, String),
    Look(MobileId),
    /// Takes one away from here, and turns it off or not.
    Close(MobileId, bool),
    Watch(bool),
    Pause(bool),
    Next,
    Shot,
    Do(Todo),
}

impl Devices {
    fn does(&mut self, deed: Deed, orders: &mut Vec<Order>) {
        self.deeds.push(deed);
        orders.push(Order::Panel(Wish::Flip(DO.into())));
    }

    fn sessions(&self) -> &[Shown] {
        if let Some(Ok(open)) = &self.open { open } else { &[] }
    }

    fn watched(&self) -> Option<&Shown> {
        let all = self.sessions();
        all.iter().find(|one| Some(&one.device_id) == self.device.as_ref()).or_else(|| all.first())
    }

    fn put(&mut self, open: Result<Vec<Shown>, String>, asks: &Asks) {
        let before = self.watched().map(|one| (one.device_id.clone(), one.opened_at));
        if let Ok(open) = &open {
            let is_open = |id: &MobileId| open.iter().any(|one| one.device_id == *id);
            self.device.take_if(|id| !is_open(id));
            // The one that was asked for came.
            if self.opens.take_if(|id| is_open(id)).is_some() {
                self.picks = false;
            }
        }
        self.open = Some(open.map(Rc::new));
        self.revision += 1;
        if before != self.watched().map(|one| (one.device_id.clone(), one.opened_at)) {
            self.forget();
        }
        if self.sessions().is_empty() && self.list.is_none() {
            self.lists(asks);
        }
    }

    /// Begins with another screen.
    fn forget(&mut self) {
        (self.frame, self.came, self.shown, self.stale) = (None, None, None, None);
        (self.paused, self.problem, self.busy) = (false, None, false);
        self.todo.clear();
        self.anew();
    }

    fn anew(&mut self) {
        (self.asked, self.wait, self.failures, self.run) = (None, Duration::ZERO, 0, self.run + 1);
    }

    fn lists(&mut self, asks: &Asks) {
        self.list = None;
        self.revision += 1;
        asks.ask::<Self, List>(ThreadParams { thread_id: asks.thread }, |pane, listed, _| {
            pane.list = Some(listed.map(Rc::new));
            pane.revision += 1;
        });
    }

    /// Whether the screen in view has pictures to give, and somebody looks at them.
    fn wants(&self) -> bool {
        let is_ready = self.watched().is_some_and(|one| one.state == Readiness::Ready);
        self.seen == Some(true) && !self.paused && !self.picks && self.asked.is_none() && is_ready
    }

    fn next(&mut self, asks: &Asks) {
        let Some(device_id) = self.watched().filter(|_| self.wants()).map(|one| one.device_id.clone()) else { return };
        // One of before that did not come is not known to be the one of now.
        let previous = self.frame.as_ref().filter(|_| self.stale.is_none()).map(|(id, _)| id.clone());
        let max_width = Some(self.wide.clamp(NARROWEST, LARGEST));
        let params = FrameParams { thread_id: asks.thread, device_id, max_width, quality: Some(55), previous };
        let mut same = 0;
        let still = move |framed: &Framed| {
            same += 1;
            let wait = STILL.iter().find(|(count, _)| same >= *count).map_or(MOVES, |(_, wait)| *wait);
            framed.base64.is_none().then_some(wait)
        };
        let run = self.run;
        let then = asks.heard(move |pane: &mut Self, answer: Result<_, String>, _| {
            if pane.run == run {
                pane.gets(answer);
            }
        });
        let read = |framed: Framed| {
            let image = framed.base64.and_then(|data| pictures::decode(&data, LARGEST));
            (image, framed.id, egui::vec2(framed.width as f32, framed.height as f32))
        };
        self.asked = Some(asks.link.again::<Frame>((self.wait, params), still, move |answer| {
            then(answer.map(read).map_err(|problem| problem.message))
        }));
    }

    fn gets(&mut self, answer: Result<(Option<ColorImage>, String, Vec2), String>) {
        self.asked = None;
        match answer {
            Ok((image, id, size)) => {
                if image.is_some() {
                    (self.came, self.frame) = (image, Some((id, size)));
                }
                (self.wait, self.failures, self.stale) = (MOVES, 0, None);
            }
            Err(problem) => {
                self.stale = Some(problem);
                self.failures += 1;
                self.wait = (AGAIN * 2_u32.pow(self.failures.min(4) - 1)).min(LONGEST);
            }
        }
    }

    /// Another picture is as wide as this.
    fn widens(&mut self, wide: u32) {
        if std::mem::replace(&mut self.wide, wide) != wide && self.asked.take().is_some() {
            // Once it rests.
            (self.wait, self.run) = (MOVES, self.run + 1);
        }
    }

    /// What was done shows soon.
    fn hurries(&mut self) {
        if self.stale.is_none() {
            (self.asked, self.wait, self.run) = (None, Duration::ZERO, self.run + 1);
        }
    }

    fn act(&mut self, deed: Deed, asks: &Asks) {
        let thread_id = asks.thread;
        if !matches!(deed, Deed::Next | Deed::Do(_)) && self.problem.take().is_some() {
            self.revision += 1;
        }
        let which = |id| DeviceParams { thread_id, device_id: Some(id), host_id: None };
        match deed {
            Deed::Refresh => self.lists(asks),
            Deed::Pick(on) => {
                self.picks = on;
                if on {
                    self.lists(asks);
                }
            }
            Deed::Open(id, host) => {
                self.opens = Some(id.clone());
                // Who opens one wants to see it.
                (self.seen, self.revision) = (Some(true), self.revision + 1);
                let params = OpenParams { thread_id, device_id: Some(id.clone()), host_id: Some(host), platform: None };
                asks.ask::<Self, Open>(params, move |pane, answer, asks| {
                    pane.opens.take_if(|opens| *opens == id);
                    pane.revision += 1;
                    match answer {
                        Ok(_) => {
                            (pane.device, pane.picks) = (Some(id), false);
                            pane.reads(asks);
                        }
                        Err(problem) => pane.problem = Some(Why::Said(problem)),
                    }
                });
            }
            Deed::Look(id) => {
                if self.watched().is_none_or(|one| one.device_id != id) {
                    self.forget();
                }
                (self.device, self.picks) = (Some(id), false);
            }
            Deed::Close(id, off) => {
                let params = CloseParams { which: which(id), shutdown: off.then_some(true) };
                asks.ask::<Self, Close>(params, |pane, answer, asks| {
                    (pane.problem, pane.revision) = (answer.err().map(Why::Said), pane.revision + 1);
                    pane.reads(asks);
                });
            }
            Deed::Watch(on) => {
                self.forget();
                self.seen = Some(on);
            }
            Deed::Pause(on) => {
                self.anew();
                self.paused = on;
            }
            Deed::Next => self.next(asks),
            Deed::Shot => self.shoot(asks),
            Deed::Do(todo) => self.queue(todo, asks),
        }
    }

    /// Puts the whole screen among the downloads.
    fn shoot(&mut self, asks: &Asks) {
        let Some((id, name)) = self.watched().map(|one| (one.device_id.clone(), one.name.clone())) else { return };
        let params = DeviceParams { thread_id: asks.thread, device_id: Some(id), host_id: None };
        let save = move |shot: Result<Shot, String>| {
            let bytes = BASE64_STANDARD.decode(shot?.base64).map_err(|error| error.to_string())?;
            shown::put(&format!("{name}.png"), &bytes).map_err(|error| error.to_string())
        };
        asks.read::<Self, Screenshot, _>(params, save, |pane, saved, _| match saved {
            Ok(path) => pane.saved = Some(path),
            Err(problem) => pane.problem = Some(Why::Said(problem)),
        });
    }

    fn reads(&self, asks: &Asks) {
        asks.ask::<Self, Sessions>(ThreadParams { thread_id: asks.thread }, |pane, shows, asks| {
            pane.put(shows.map(|shows| shows.sessions), asks);
        });
    }
}

impl Pane for Devices {
    fn ask(&mut self, asks: &Asks) {
        self.thread = Some(asks.thread);
        self.anew();
        (self.opens, self.busy) = (None, false);
        self.todo.clear();
        self.reads(asks);
        if self.picks {
            self.lists(asks);
        }
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if let Ok(changed) = told.read::<Changed>()
            && changed.thread_id == asks.thread
        {
            self.put(Ok(changed.sessions), asks);
        }
    }

    fn leave(&mut self) {
        self.anew();
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        if let Some(id) = key.strip_prefix(OPENS) {
            let mut known = self.list.iter().flatten().flat_map(|list| &list.devices);
            let opens = known.find(|one| one.id.as_str() == id);
            let opens = opens.map(|one| Deed::Open(one.id.clone(), one.host_id.clone()));
            self.deeds.extend(opens);
        } else if key == SHOWS {
            self.deeds.push(Deed::Watch(true));
        } else if key != DO {
            self.page.flip(key);
        }
        for deed in std::mem::take(&mut self.deeds) {
            self.act(deed, asks);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let lifted = lifted(ui.ctx(), Id::unique("devices seen").with(self.thread), self.seen);
        self.seen = Some(lifted);
        if let Some(text) = self.copied.take() {
            orders.push(Order::Copy(text));
        }
        match &self.open {
            Some(Ok(open)) if !open.is_empty() && !self.picks => self.screen(ui, view, orders),
            Some(Ok(_)) => self.pick(ui, view, orders),
            other => {
                let problem = other.as_ref().and_then(|open| open.as_ref().err());
                self.page.show(ui, view, self.revision, orders, |rows| rows.missing(problem));
            }
        }
    }
}
