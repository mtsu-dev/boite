//! What the window tells its person of while they look elsewhere, and what it tells the core of where they look.

use super::{App, HOME, Machines};
use crate::{
    desk::brand,
    notices::{Errand, Heard, List, On, UNABLE},
    secret,
    store::{Change, News},
    undo::{LASTS, Offer},
    web,
};
use api::{
    Problem, ThreadId,
    activity::{ActivityKind, Control, ControlActivity, ControlParams, CourseStatus},
    logs::{Level, Line},
    turns::Turn,
};
use egui::{Context, ViewportCommand};
use web_time::{Duration, Instant};

/// How long what was pressed may take to be known here.
const FOLLOWS: Duration = Duration::from_secs(20);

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
    // A phone draws nothing more once it is put away, which it is before the system takes the focus.
    #[cfg(target_os = "android")]
    if crate::browser::page::is_hidden() {
        return false;
    }
    ctx.input(|input| {
        let window = input.viewport();
        window.focused.unwrap_or(input.focused) && window.visible() != Some(false)
    }) || web::holds(ctx)
}

impl App {
    fn faces(&self, ctx: &Context) -> Option<ThreadId> {
        self.shown.thread().filter(|_| is_there(ctx))
    }

    pub(super) fn tell_waits(&mut self, ctx: &Context, waits: Option<Option<List>>) {
        let (seat, here) = (self.hub.seat, self.faces(ctx));
        let on = On { seat, store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here };
        waits.into_iter().for_each(|list| self.notices.waits(on, list));
    }

    pub(super) fn tell_ended(&mut self, ctx: &Context, turn: &Turn) {
        let (seat, here) = (self.hub.seat, self.faces(ctx));
        let on = On { seat, store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here };
        if turn.finished_at.is_some() {
            self.notices.ended(on, &self.link, turn);
        }
    }

    pub(super) fn noticed(&mut self, ctx: &Context, heard: Heard) {
        let (seat, here) = (self.hub.seat, self.faces(ctx));
        let on = On { seat, store: &self.store, kept: &self.sidebar.kept.notices, words: self.words, here };
        match heard {
            Heard::Ended(thread, turn, said) => self.notices.said(on, (thread, turn), said),
            Heard::Limit(alert) => self.notices.limit(on, &alert),
            Heard::Pressed((seat, to)) => {
                self.hub.pressed = Some((Ok(seat), to, Instant::now()));
                // The person comes for that one: another that is open stays unread.
                self.hidden &= (self.hub.seat, self.shown) == (seat, to);
                self.appear(ctx);
                self.follow_press();
            }
            #[cfg(afar)]
            Heard::PressedOn(core, to) => {
                self.hub.pressed = Some((Err(core), to, Instant::now()));
                self.follow_press();
            }
            Heard::Unable if self.sidebar.kept.notices.on => {
                self.sidebar.kept.notices.on = false;
                self.store.problems.say(self.words.say(UNABLE));
            }
            Heard::Unable => {}
        }
    }

    /// Has the machine of this phone reach it once Boite is closed, by itself: again when the window opens or that machine
    /// forgot it, and for the first time with the first message that is sent from here, which is when a person has
    /// something to wait for.
    #[cfg(target_os = "android")]
    pub(super) fn wakes(&mut self, ctx: &Context, sends: bool) {
        use crate::{
            browser::{push, waking},
            pages::policy,
        };
        use api::policy::Rule;
        self.at(HOME, |app| {
            let notices = &app.sidebar.kept.notices;
            let is_wanted = notices.on && !policy::is_held(&app.store, Rule::NetworkPush);
            if is_wanted && if sends { push::is_open() } else { push::is_kept() } {
                let order = waking::by_itself(notices, sends);
                app.obey(ctx, order);
            }
        });
    }

    /// The phone heard nothing while it was put away, and Google may have brought what is not known here yet: no notice is
    /// taken away before what waits was read again. The machine may have forgotten this phone too.
    #[cfg(target_os = "android")]
    pub(super) fn comes_back(&mut self, ctx: &Context) {
        if !crate::browser::page::came_back() {
            return;
        }
        self.each(|app| {
            if app.store.connected {
                app.notices.known.again();
                app.requests();
            }
        });
        if self.at(HOME, |app| app.store.connected) == Some(true) {
            self.wakes(ctx, false);
        }
    }

    /// Goes where the last notification that was pressed leads, once that is known here: a phone that wakes hears of what
    /// is new after the press.
    pub(super) fn follow_press(&mut self) {
        if self.is_beside() {
            return;
        }
        let Some((on, to, since)) = self.hub.pressed.take() else { return };
        let seat = match &on {
            Ok(seat) => Some(*seat),
            Err(core) => Machines::of(&self.hub, &self.store, self.shown).seat(core),
        };
        let is_there = |app: &mut Self| to.thread().is_none_or(|thread| app.store.thread(thread).is_some());
        if let Some(seat) = seat.filter(|seat| self.at(*seat, is_there) == Some(true)) {
            self.head(seat, to);
            self.sidebar.lists(false);
        } else if since.elapsed() < FOLLOWS {
            self.hub.pressed = Some((on, to, since));
        }
    }

    /// Whether there is a way to show any, as soon as a person asks for them.
    pub(super) fn try_notices(&mut self, key: &str) {
        if key == "window.notices.on" && self.sidebar.kept.notices.on {
            self.notices.send(Errand::Try);
        }
        // In a wide window their lines are there with the page of another machine too, and the card that says so is not.
        #[cfg(afar)]
        if key.starts_with("window.notices") && self.hub.seat != HOME {
            let wanted = crate::browser::waking::wanted(&self.sidebar.kept.notices);
            self.at(HOME, |app| app.link.try_ask::<api::push::Kinds>(wanted, |_| News::Done));
        }
    }

    /// Says where the person looks, and in the title of the window how many conversations wait for them.
    pub(super) fn look(&mut self, ctx: &Context) {
        if let Some(count) = self.notices.count(self.hub.stores(&self.store)) {
            let name = brand::own().name;
            let title = if count == 0 { name.into() } else { format!("({count}) {name}") };
            ctx.send_viewport_cmd(ViewportCommand::Title(title));
        }
        #[cfg(target_os = "android")]
        crate::notices::system::sees(self.faces(ctx));
        self.looks.tend(ctx, &self.link, is_there(ctx), self.shown.thread(), &self.store.unsent);
        self.look_beside(ctx);
    }

    /// Has the chat apps of this computer show the work, on whatever machine it is, while the person wants it.
    pub(super) fn share(&mut self, ctx: &Context) {
        self.at(HOME, |app| {
            let on = app.store.settings.get("discordPresence") == Some(&serde_json::Value::Bool(true));
            let mut presence = std::mem::take(&mut app.store.presence);
            let shares = on.then_some(&app.sidebar.kept.presence);
            presence.tend(ctx, (&app.link, app.store.connected), &app.linked().collect::<Vec<_>>(), shares);
            app.store.presence = presence;
        });
    }

    /// Something failed that a person did not ask for here. A refusal is said by what was asked.
    pub(super) fn wrong(&mut self, line: &Line) {
        if line.level != Level::Error || line.source == "rpc" {
            return;
        }
        match line.thread_id {
            Some(thread) => {
                let title = self.store.thread(thread).map_or("Boite", |thread| &thread.title).to_string();
                self.store.problems.failed((self.hub.seat, thread), title);
            }
            None => self.store.problems.say(self.words.kept(&line.message)),
        }
    }

    pub(super) fn offer(&mut self, ctx: &Context, offer: Offer) {
        let until = ctx.input(|input| input.time) + LASTS;
        self.store.leaving = offer.leaves();
        let before = self.let_go();
        self.offers = self.hub.seat;
        self.offered = Some((offer.follow(self.words, before), until, false));
    }

    /// The way back is over: what it kept goes for good.
    pub(super) fn let_go(&mut self) -> Option<Offer> {
        self.at(self.offers, Self::let_it_go).flatten()
    }

    fn let_it_go(&mut self) -> Option<Offer> {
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
        let orders = self.offered.take().map(|(offer, ..)| offer.back()).into_iter().flatten();
        self.at(self.offers, |app| {
            app.store.leaving = None;
            for order in orders {
                app.obey(ctx, order);
            }
        });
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
            self.store.problems.seen((self.hub.seat, thread));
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
