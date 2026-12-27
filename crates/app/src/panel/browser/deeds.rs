//! What a person asks of the browser, and what comes of it.

use super::{Browser, address, over::Choice};
use crate::panel::Asks;
use api::{
    ThreadId,
    browser::{
        Action, Command, CommandParams, Gesture, Input, InputParams, PasskeyCancel, PasskeyCancelParams, Status,
    },
    threads::ThreadParams,
};
use std::time::Instant;

pub enum Deed {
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
    /// Has the pictures come, or keeps them away.
    Watch(bool),
    /// Leaves the last picture as it is, or goes on.
    Pause(bool),
    /// How the page in view is shown from now on: its size or its colours.
    Set(Action),
    /// What the page in view said and what was done in it, which may be forgotten first.
    Report {
        clear: bool,
    },
    /// Back from there to the page.
    Return,
    /// Begins a video of the tab in view, or ends it.
    Film,
    Stop,
}

impl Browser {
    pub(super) fn act(&mut self, deed: Deed, asks: &Asks) {
        let thread_id = asks.thread;
        let command = |tab_id, action| command(thread_id, tab_id, action);
        let watched = self.watched().map(|tab| tab.tab_id.clone());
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
            // Its video would go with it.
            Deed::Close(tab) if self.takes.runs(&tab) => self.takes.stop(asks, self.named(tab), true),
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
            Deed::Copy { cut } => self.copy(cut, asks),
            Deed::Watch(on) => {
                self.seen = Some(on);
                self.rests(asks);
                if !on {
                    (self.frame, self.came, self.shown, self.paused) = (None, None, None, false);
                }
            }
            Deed::Pause(on) => {
                self.paused = on;
                self.rests(asks);
            }
            Deed::Set(action) => {
                asks.ask::<Self, Command>(command(watched, action), |pane, answer, _| {
                    pane.failed = answer.err().map(|problem| (problem, false));
                });
            }
            Deed::Report { clear } => {
                self.report.get_or_insert_default();
                self.rests(asks);
                let action = Action::Diagnostics { clear };
                asks.ask::<Self, Command>(command(watched.clone(), action), move |pane, answer, _| {
                    let is_there = pane.watched().map(|tab| &tab.tab_id) == watched.as_ref();
                    if let Some(report) = pane.report.as_mut().filter(|_| is_there) {
                        report.hears(answer.map(|reply| reply.value.unwrap_or_default()), clear);
                    }
                });
            }
            Deed::Return => {
                self.report = None;
                self.rests(asks);
            }
            Deed::Film => {
                if let Some(tab) = watched {
                    self.takes.start(asks, self.named(tab), self.film);
                }
            }
            Deed::Stop => {
                if let Some(tab) = watched {
                    self.takes.stop(asks, self.named(tab), false);
                }
            }
        }
    }

    /// A tab with what its page is called.
    fn named(&self, id: String) -> (String, String) {
        let name = self.live().iter().find(|tab| tab.tab_id == id).map(|tab| match tab.title.trim() {
            "" => address::host(&tab.url),
            title => title,
        });
        let name = name.unwrap_or_default().to_string();
        (id, name)
    }

    /// Lets go of the pictures, or has them come again, as a person now wants them.
    fn rests(&mut self, asks: &Asks) {
        self.anew();
        self.next(asks);
    }

    pub(super) fn input(&mut self, input: Gesture, asks: &Asks) {
        let Some(frame_id) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
        // The panel says it by itself.
        let fits = matches!(input, Gesture::Viewport { follow: Some(true), .. });
        if !fits {
            // The page is theirs for a while, in the tab they are in.
            (self.tab, self.drove) = (self.watched().map(|tab| tab.tab_id.clone()), Some(Instant::now()));
        }
        let tapped = if let Gesture::Tap { at, .. } = &input { Some(*at) } else { None };
        let params = InputParams { thread_id: asks.thread, frame_id, input };
        self.copies.begins();
        asks.ask::<Self, Input>(params, move |pane, answer, asks| {
            match answer {
                Ok(answer) => {
                    pane.choice = answer.picker.zip(tapped).and_then(|(picker, at)| Choice::of(picker, at));
                }
                Err(problem) if !fits => pane.failed = Some((problem, true)),
                Err(_) => {}
            }
            pane.reached(asks);
        });
    }
}

/// What the browser of this conversation is told to do, in this tab.
pub fn command(thread_id: ThreadId, tab_id: Option<String>, action: Action) -> CommandParams {
    CommandParams { thread_id, tab_id, script: None, action, boiteos: None }
}

/// A tab that did not close may be gone already, which is what was wanted.
fn still(tab: String, problem: String, asks: &Asks) {
    asks.ask::<Browser, Status>(ThreadParams { thread_id: asks.thread }, move |pane, tabs, asks| match tabs {
        Ok(tabs) if tabs.tabs.iter().all(|one| one.tab_id != tab) => pane.put(Ok(tabs), asks),
        _ => pane.failed = Some((problem, false)),
    });
}
