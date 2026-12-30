//! What comes of what a person asks of the window itself.

use super::{App, HOME, Order};
use crate::{
    desk::{Wish, away::Away, failure::Watch, login, sure::Sure, tray, tray::Tray, update::Step},
    store::News,
    texts::Text,
    updates::each::follow,
};
use api::{threads::ThreadStatus, update::Channel};
use egui::{Context, ViewportCommand, ViewportId};
use std::thread;

const BROKE: Text = Text(
    "Boite closed by itself last time. What happened is written in {}",
    "Boite s'est fermé tout seul la dernière fois. Ce qui s'est passé est écrit dans {}",
);
const NOT_LOGIN: Text = Text(
    "Whether Boite starts when you sign in could not be changed: {}",
    "Le lancement de Boite à l'ouverture de session n'a pas pu être changé : {}",
);

/// How far the window is on its way out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Leaving {
    #[default]
    No,
    /// It does not hide, and asks if it has to.
    Quits,
    Sure,
}

impl App {
    /// The window is there: others can find it, and it is watched over.
    pub(super) fn settle(&mut self, ctx: &Context) -> anyhow::Result<()> {
        let Some(instance) = self.desk.instance.clone() else { return Ok(()) };
        self.watch = Some(Watch::begin(self.folder.clone())?);
        self.store.broke = self.desk.broke.take().map(|path| self.words.fill(BROKE, path.display()));
        let (tell, looks) = (self.teller(ctx), self.desk.tray);
        // Either may wait for the system, and the window does not.
        thread::spawn(move || {
            tell(Wish::Has { tray: looks && tray::is_there(), login: login::is_on() });
            #[cfg(target_os = "linux")]
            if looks {
                login::keep();
            }
        });
        // A window that is no part of its desktop leaves the menu as it is: that of a test is on another thread.
        #[cfg(target_os = "macos")]
        if looks {
            self.menu = crate::desk::menu::Bar::make(self.words, self.teller(ctx));
        }
        let shown = ctx.clone();
        let tell = self.teller(ctx);
        instance.listen(move || {
            tell(Wish::Show);
            show(&shown);
        })?;
        self.updater.iter().for_each(|updater| updater.begin(self.teller(ctx)));
        Ok(())
    }

    /// Has the window do something, from any thread.
    fn teller(&self, ctx: &Context) -> impl Fn(Wish) + Clone + Send + Sync + 'static {
        let (tell, ctx) = (self.wishes.0.clone(), ctx.clone());
        move |wish| {
            let _ = tell.send(wish);
            ctx.request_repaint();
        }
    }

    /// The same for whoever holds the window.
    pub fn wished(&self, wish: Wish) {
        let _ = self.wishes.0.send(wish);
    }

    /// Does what was asked from outside of the window, hidden or not.
    pub(super) fn grant_all(&mut self, ctx: &Context) {
        while let Ok(wish) = self.wishes.1.try_recv() {
            self.wish(ctx, wish);
        }
        if ctx.input(|input| input.viewport().close_requested()) {
            self.close(ctx);
        }
        if self.sure.is_some() {
            let working = working(self.own());
            self.sure.iter_mut().for_each(|sure| sure.count(self.words, working));
        }
        if let Some(tray) = &mut self.tray {
            tray.speak(self.words);
        }
        #[cfg(target_os = "macos")]
        if let Some(menu) = &mut self.menu {
            menu.tend(self.words, crate::web::holds(ctx));
        }
        self.tend_update(ctx);
        self.glance.tend(ctx);
    }

    /// One that nobody asked for hides after its first frame, which is what makes the system show it. Where that frame
    /// waits until it is asked for, it stays.
    pub(super) fn hide_once(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.desk.alone) && self.hidden {
            ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        }
    }

    /// Brings the window in front. What is open in it was read by nobody until now.
    pub(super) fn appear(&mut self, ctx: &Context) {
        if std::mem::take(&mut self.hidden)
            && let Some(thread) = self.shown.thread()
        {
            self.open(thread, None);
        }
        show(ctx);
    }

    pub(super) fn wish(&mut self, ctx: &Context, wish: Wish) {
        let send = |command| ctx.send_viewport_cmd_to(ViewportId::ROOT, command);
        match wish {
            Wish::Restart => self.sure = Some(Sure::restart(self.words)),
            Wish::RestartNow => drop(self.at(HOME, |app| app.link.restart())),
            Wish::Reconnect => {
                self.link.restart();
                // The machine that a phone is of may have another address now, which only a link says.
                #[cfg(target_os = "android")]
                if self.hub.seat == HOME {
                    crate::browser::pairing::asks(true);
                }
            }
            Wish::NightlyThere => {
                self.sure = Some(Sure::nightly(self.words, follow(Channel::Nightly).on(self.hub.seat)));
            }
            Wish::Minimize => send(ViewportCommand::Minimized(true)),
            Wish::Maximize => {
                let is = ctx.input(|input| input.viewport().maximized.unwrap_or_default());
                send(ViewportCommand::Maximized(!is));
            }
            Wish::Close => send(ViewportCommand::Close),
            Wish::Show => self.appear(ctx),
            Wish::Quit => {
                self.leaving = Leaving::Quits;
                send(ViewportCommand::Close);
            }
            Wish::Leave => {
                self.leaving = Leaving::Sure;
                send(ViewportCommand::Close);
            }
            Wish::Nightly => {
                let follows = Order::Desk(Wish::Update(Step::Follow(Channel::Nightly)));
                self.sure = Some(Sure::nightly(self.words, follows));
            }
            Wish::Hover(icon) => self.glance.hover(icon),
            Wish::Update(step) => self.update(ctx, step),
            Wish::Has { tray, login } => {
                self.sidebar.kept.login = login;
                self.remember();
                if tray {
                    self.tray = Tray::make(self.words, self.teller(ctx));
                }
                self.store.tray = self.tray.is_some();
                // Nobody would find it.
                if self.hidden && self.tray.is_none() {
                    self.appear(ctx);
                }
            }
        }
        ctx.request_repaint();
    }

    /// The window is asked to go: it hides, asks, or leaves.
    fn close(&mut self, ctx: &Context) {
        let stays = || ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::CancelClose);
        let leaving = std::mem::take(&mut self.leaving);
        if leaving == Leaving::Sure {
            return;
        }
        // The icon is asked for again: what drew it may be gone since.
        let hides = leaving == Leaving::No && self.sidebar.kept.stays && self.tray.is_some() && tray::is_there();
        if hides {
            stays();
            return ctx.send_viewport_cmd_to(ViewportId::ROOT, ViewportCommand::Visible(false));
        }
        let own = self.own();
        let (working, unknown) = (working(own), matches!(own.away, Away::Silent(_)));
        if working > 0 || unknown {
            stays();
            self.sure = Some(Sure::close(self.words, working, unknown));
            self.appear(ctx);
        }
    }

    /// The system starts Boite as the setting says, when that is what changed.
    pub(super) fn sign_in(&self, key: &str) {
        // One that is no part of its desktop leaves it as it is.
        if key != "window.login" || !self.desk.tray {
            return;
        }
        let (on, words) = (self.sidebar.kept.login, self.words);
        self.link.aside(move || match login::set(on) {
            Ok(()) => News::Done,
            Err(error) => News::Refused(words.fill(NOT_LOGIN, error)),
        });
    }
}

/// The agents that a person would leave at work.
pub(super) fn working(store: &crate::store::Store) -> usize {
    let works = |status| matches!(status, ThreadStatus::Queued | ThreadStatus::Running | ThreadStatus::Waiting);
    store.threads.iter().filter(|thread| works(thread.status)).count()
}

/// Brings the window in front, wherever it was.
pub fn show(ctx: &Context) {
    for command in [ViewportCommand::Visible(true), ViewportCommand::Minimized(false), ViewportCommand::Focus] {
        ctx.send_viewport_cmd_to(ViewportId::ROOT, command);
    }
    ctx.request_repaint();
}
