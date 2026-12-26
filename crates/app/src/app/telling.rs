//! What the window tells its person of while they look elsewhere, and what it tells the core of where they look.

use super::App;
use crate::{
    notices::{Errand, Heard, List, On, UNABLE},
    secret,
    store::{Change, News},
    undo::{LASTS, Offer},
};
use api::{
    Problem, ThreadId,
    activity::{ActivityKind, Control, ControlActivity, ControlParams, CourseStatus},
    logs::{Level, Line},
    turns::Turn,
};
use egui::{Context, ViewportCommand};

/// Whether this is about what waits for an answer, and the list that it is all of.
pub(super) fn waits(change: &Change) -> Option<Option<List>> {
    match change {
        Change::Permissions(_) => Some(Some(List::Permissions)),
        Change::Questions(_) => Some(Some(List::Questions)),
        Change::Asked(_) | Change::Answered(_) | Change::ThreadGone(_) => Some(None),
        _ => None,
    }
}

pub(super) fn keys(heard: &secret::Heard) -> Option<Option<List>> {
    match heard {
        secret::Heard::Waits(_) => Some(Some(List::Secrets)),
        secret::Heard::Asked(_) | secret::Heard::Closed(_) => Some(None),
        _ => None,
    }
}

/// Whether the window is in front, on a screen that shows it.
fn is_there(ctx: &Context) -> bool {
    ctx.input(|input| {
        let window = input.viewport();
        window.focused.unwrap_or(input.focused) && window.visible() != Some(false)
    })
}

impl App {
    fn faces(&self, ctx: &Context) -> Option<ThreadId> {
        self.shown.thread().filter(|_| is_there(ctx))
    }

    pub(super) fn tell_waits(&mut self, ctx: &Context, waits: Option<Option<List>>) {
        let on = On { store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here: self.faces(ctx) };
        waits.into_iter().for_each(|list| self.notices.waits(on, list));
    }

    pub(super) fn tell_ended(&mut self, ctx: &Context, turn: &Turn) {
        let on = On { store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here: self.faces(ctx) };
        if turn.finished_at.is_some() {
            self.notices.ended(on, &self.link, turn);
        }
    }

    pub(super) fn noticed(&mut self, ctx: &Context, heard: Heard) {
        let on = On { store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here: self.faces(ctx) };
        match heard {
            Heard::Ended(thread, turn, said) => self.notices.said(on, (thread, turn), said),
            Heard::Limit(alert) => self.notices.limit(on, &alert),
            Heard::Pressed(to) => {
                ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(ViewportCommand::Focus);
                if to.thread().is_none_or(|thread| self.store.thread(thread).is_some()) {
                    self.visit(to);
                }
            }
            Heard::Unable if self.sidebar.kept.notices.on => {
                self.sidebar.kept.notices.on = false;
                self.store.problems.say(self.words.say(UNABLE));
            }
            Heard::Unable => {}
        }
    }

    /// Whether there is a way to show any, as soon as a person asks for them.
    pub(super) fn try_notices(&mut self, key: &str) {
        if key == "window.notices.on" && self.sidebar.kept.notices.on {
            self.notices.send(Errand::Try);
        }
    }

    /// Says where the person looks, and in the title of the window how many conversations wait for them.
    pub(super) fn look(&mut self, ctx: &Context) {
        if let Some(count) = self.notices.count(&self.store) {
            let title = if count == 0 { "Boite".into() } else { format!("({count}) Boite") };
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        self.looks.tend(ctx, &self.link, is_there(ctx), self.shown.thread(), &self.store.unsent);
    }

    /// Something failed that a person did not ask for here. A refusal is said by what was asked.
    pub(super) fn wrong(&mut self, line: &Line) {
        if line.level != Level::Error || line.source == "rpc" {
            return;
        }
        match line.thread_id {
            Some(thread) => {
                let title = self.store.thread(thread).map_or("Boite", |thread| &thread.title).to_string();
                self.store.problems.failed(thread, title);
            }
            None => self.store.problems.say(self.words.kept(&line.message)),
        }
    }

    pub(super) fn offer(&mut self, ctx: &Context, offer: Offer) {
        let until = ctx.input(|input| input.time) + LASTS;
        self.store.leaving = offer.leaves();
        let before = self.let_go();
        self.offered = Some((offer.follow(self.words, before), until, false));
    }

    /// The way back is over: what it kept goes for good.
    pub(super) fn let_go(&mut self) -> Option<Offer> {
        let offer = self.offered.take()?.0;
        let runs = |(thread, kind): &(ThreadId, ActivityKind)| {
            let open = self.store.open.as_ref().filter(|open| open.thread == *thread);
            open.and_then(|open| open.doing.course(*kind)).is_some_and(|course| course.status == CourseStatus::Active)
        };
        // One that began since then is not the one that was removed.
        if let Some((thread_id, kind)) = offer.leaves().filter(|what| !runs(what)) {
            let gone = ControlParams { thread_id, kind, action: Control::Remove };
            self.link.try_ask::<ControlActivity>(gone, move |answer| News::Left(thread_id, kind, answer.err()));
        }
        Some(offer)
    }

    pub(super) fn take_back(&mut self, ctx: &Context) {
        self.store.leaving = None;
        for order in self.offered.take().map(|(offer, ..)| offer.back()).into_iter().flatten() {
            self.obey(ctx, order);
        }
    }

    pub(super) fn left(&mut self, what: (ThreadId, ActivityKind), problem: Option<Problem>) {
        self.store.leaving.take_if(|leaving| *leaving == what);
        if let Some(problem) = problem {
            self.store.problems.say(problem.message);
        }
    }

    /// Puts away what was there long enough, and what the person has in front of them.
    pub(super) fn expire(&mut self, ctx: &Context) {
        if let Some(thread) = self.faces(ctx) {
            self.store.problems.seen(thread);
        }
        let Some((_, until, _)) = &self.offered else {
            return;
        };
        let left = until - ctx.input(|input| input.time);
        if left <= 0.0 {
            self.let_go();
        } else {
            ctx.request_repaint_after_secs(left as f32);
        }
    }
}
