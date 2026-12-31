//! What the window opens on: the machine, and the conversation or the page, that it was last on.

use super::{App, HOME, Shown, hub::Side};
#[cfg(afar)]
use crate::browser::page;
use crate::kept::{Known, On, Spot};
use api::group::Machine;
use egui::{Context, Event};
use web_time::{Duration, Instant};

/// How long the one it was on may take before another one stands in for it.
const PATIENCE: Duration = Duration::from_secs(2);

impl App {
    /// Goes there at once, whether it can be reached or not.
    pub(super) fn start(&mut self, ctx: &Context) {
        let last = self.sidebar.kept.last.clone().or_else(|| {
            // The app that came before said which machine it was on, and nothing more.
            let machine = Some(self.composer.drafts.carried.last()?);
            let _ = self.composer.drafts.carried.write();
            Some(Spot { machine, on: On::Home })
        });
        #[cfg(afar)]
        let mut led = None;
        #[cfg(afar)]
        let last = match page::pressed() {
            Some((core, on)) => {
                self.sidebar.enters();
                led.clone_from(&core);
                let known = last.and_then(|last| last.machine).filter(|known| Some(&known.core) == core.as_ref());
                let machine = known.or_else(|| Some(Known { core: core?, ..Known::default() }));
                Some(Spot { machine, on })
            }
            None => {
                if page::was_in() {
                    self.sidebar.enters();
                }
                last
            }
        };
        let Some(Spot { machine, on }) = last else { return };
        if let Some(Known { core, name, os }) = machine {
            let os = Some(os).filter(|os| !os.is_empty());
            let machine = Machine { core_id: core, name, os, addresses: Vec::new(), epoch: 0, last_seen_at: None };
            let Some(seat) = self.add(ctx, machine) else { return };
            self.face(seat);
        }
        self.shown = match on {
            On::Home => Shown::Nothing,
            On::Draft(project, name) => Shown::again(project, name),
            On::Thread(thread) => Shown::Thread(thread),
            On::Activity => Shown::Activity,
            On::Incidents => Shown::Incidents,
            On::People => Shown::People,
            On::Settings(page) => Shown::Settings(page),
        };
        // That machine may answer after another one stood in for it.
        #[cfg(afar)]
        if let Some(core) = led {
            self.hub.pressed = Some((Err(core), self.shown, Instant::now()));
        }
        match self.shown {
            Shown::Thread(thread) => self.timeline.opens(thread, None),
            // A person leaves a page for where they were before.
            Shown::Activity | Shown::Incidents | Shown::People | Shown::Settings(_) => {
                self.past.push((self.hub.seat, Shown::Nothing));
            }
            _ => {}
        }
        self.hub.opens = Some(Instant::now());
    }

    /// Where the person is, for the next window. Nothing while it is not known.
    pub(super) fn place(&self) -> Option<Spot> {
        let on = match self.shown {
            _ if self.hub.opens.is_some() => return None,
            Shown::Nothing => return None,
            Shown::Activity => On::Activity,
            Shown::Incidents => On::Incidents,
            Shown::People => On::People,
            Shown::Settings(page) => On::Settings(page),
            shown if self.is_private(shown) => On::Home,
            Shown::Thread(thread) => On::Thread(thread),
            // One where nothing is written is not one that they were at.
            shown if self.composer.drafts.is_vacant(shown) => On::Home,
            Shown::Draft(project) => On::Draft(Some(project), None),
            Shown::Unsent(draft) => On::Draft(draft.project, Some(draft.name().into())),
        };
        let store = &self.store;
        let known = || {
            let name = store.known.as_ref().map_or_else(|| store.machine.clone(), |known| known.name.clone());
            Known { core: store.core.clone(), name, os: store.os.clone() }
        };
        Some(Spot { machine: (self.hub.seat != HOME).then(known), on })
    }

    /// Keeps which project the person is in, where the next conversation starts.
    pub(super) fn stays(&mut self) {
        if self.is_private(self.shown) || self.store.core.is_empty() {
            return;
        }
        let of = |thread| self.store.thread(thread).and_then(|thread| thread.project_id);
        let Some(project) = self.shown.thread().map_or_else(|| self.shown.draft().flatten(), of) else { return };
        let latest = &mut self.sidebar.kept.latest;
        if latest.get(&self.store.core) != Some(&project) {
            latest.insert(self.store.core.clone(), project);
        }
    }

    /// This computer answers, and the way to the others is through it: they are tried at once.
    pub(super) fn reach_others(&mut self) {
        if self.hub.seat != HOME {
            return;
        }
        self.hub.opens = self.hub.opens.map(|_| Instant::now());
        self.hub.sides.iter().for_each(Side::again);
    }

    /// Once the machine answers, what is gone from it is left. While it does not and nobody did anything, the window goes
    /// to one that does.
    pub(super) fn stand_in(&mut self, ctx: &Context) {
        let Some(since) = self.hub.opens else { return };
        if self.store.is_heard() {
            self.hub.opens = None;
            let is_there = match self.shown {
                Shown::Thread(thread) => self.store.thread(thread).is_some(),
                shown => shown.draft().flatten().is_none_or(|project| self.store.project(project).is_some()),
            };
            if !is_there {
                #[cfg(target_os = "android")]
                crate::browser::handed(|handed| handed.loses((self.hub.seat, self.shown)));
                self.shown = Shown::Nothing;
                self.land();
            }
            return;
        }
        let writes =
            |event: &Event| matches!(event, Event::Key { .. } | Event::Text(_) | Event::Paste(_) | Event::Ime(_));
        if ctx.input(|input| input.events.iter().any(writes)) {
            self.hub.opens = None;
            return;
        }
        if self.hub.seat == HOME {
            return;
        }
        let left = PATIENCE.saturating_sub(since.elapsed());
        if !left.is_zero() {
            return ctx.request_repaint_after(left);
        }
        let answers = self.hub.sides.iter().map(|side| side.store()).find(|(_, store)| store.is_heard());
        if let Some((seat, _)) = answers {
            self.hub.opens = None;
            self.past.clear();
            self.face(seat);
            self.land();
        }
    }
}
