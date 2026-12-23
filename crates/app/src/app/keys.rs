//! What the keyboard does in the window, besides writing.

use super::{App, Order, Shown};
use crate::{
    asks::Verdict,
    chip, composer,
    naming::Named,
    order::state,
    pages::Page,
    panel::{Surface, Wish},
    search::Sought,
    sheet::Setter,
    store::Request,
    terminal::{self, Drawer},
    texts::{EFFORT, MODEL, PERMISSION},
    theme::Theme,
};
use api::{
    ThreadId,
    threads::{Archive, ArchiveParams, Pin, PinParams, Retitle, ThreadParams},
};
use egui::{Context, Event, Key, Modifiers, Popup, Ui};
use std::collections::HashSet;

impl App {
    pub(super) fn keys(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) {
        let held = terminal::held(ui.ctx());
        if let Some(shell) = held {
            Drawer::keys(ui, &self.view(set), shell, orders);
        }
        // The one of a shell that has the keyboard comes before those of the window.
        if let Some(id) = self.store.chords.pressed(ui, held.is_some()) {
            orders.push(Order::Run(id.into()));
        }
        if held.is_some() {
            return terminal::catch(ui.ctx());
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::ALT, Key::ArrowLeft)) {
            self.back();
        }
        if ui.input_mut(|input| input.consume_key(Modifiers::ALT, Key::ArrowRight)) {
            self.forward();
        }
        // What is written elsewhere has its own keys. Escape takes the focus off before anything is drawn.
        let writes = ui.memory(|memory| memory.focused().is_some_and(|focused| focused != composer::field()));
        if std::mem::replace(&mut self.writes, writes) || writes {
            return;
        }
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        let covered = self.looked.is_some() || self.search.is_some() || self.folders.is_some();
        let covered = covered || self.sheet.is_some() || Popup::is_any_open(ui.ctx());
        self.digit(ui, orders);
        self.verdict(ui, covered || self.panel.over, orders);
        let running = self.store.open.as_ref().is_some_and(|open| open.running().is_some());
        if self.panel.over && !covered && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Panel(Wish::Toggle));
        }
        let page = matches!(self.shown, Shown::Settings(_) | Shown::Activity);
        if page && !covered && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Back);
        }
        if running && !covered && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Stop);
        }
    }

    /// Does what one of the commands is for, by its name.
    pub(super) fn run(&mut self, ctx: &Context, id: &str) -> Option<()> {
        let set = Setter { ctx, theme: Theme::of(ctx), words: self.words };
        let view = self.view(&set);
        let panel = |surface| Order::Panel(Wish::Key(surface));
        let theme = |name: &str| Order::Set("window.look.theme", name.into());
        let order = match id {
            "new-thread" => Order::Show(view.next()?),
            "palette" => Order::Seek(Sought::Conversation),
            "add-project" => Order::Browse(None),
            "settings" => Order::Setting(Page::Home, None),
            "appearance" => Order::Setting(Page::Appearance, None),
            "providers" => Order::Setting(Page::Accounts, None),
            "theme-dark" => theme("dark"),
            "theme-light" => theme("light"),
            "theme-system" => theme("system"),
            "composer-attach" => Order::Files { folder: false },
            "sidebar" => {
                self.sidebar.kept.hidden = !self.sidebar.kept.hidden;
                self.remember();
                return Some(());
            }
            "send-and-draft" => return self.send_and_go(ctx),
            "stash" | "composer-model" | "composer-effort" | "composer-mode" | "focus-composer" => {
                self.in_the_box(ctx, id);
                return Some(());
            }
            "reopen-thread" => {
                let away = self.store.threads.iter().filter(|thread| thread.archived);
                let last = away.max_by_key(|thread| thread.done_at.or(thread.archived_at))?.id;
                self.obey(ctx, Order::tell::<Archive>(restored(last)));
                Order::Show(Shown::Thread(last))
            }
            _ if id.ends_with("-previous") || id.ends_with("-next") => return self.step(ctx, id),
            _ if id.starts_with("thread-") => {
                let nth = id.strip_prefix("thread-")?.parse::<usize>().ok()?;
                Order::Show(Shown::Thread(*self.sidebar.rows(&view).get(nth.checked_sub(1)?)?))
            }
            "changes" => panel(Surface::Changes),
            "files" => panel(Surface::Files),
            "browser" => panel(Surface::Browser),
            "tasks" => panel(Surface::Tasks),
            "trace" => panel(Surface::Trace),
            "panel" => Order::Panel(Wish::Toggle),
            "close-surface" => Order::Panel(Wish::Shut),
            "terminal" => Order::Terminal(terminal::Wish::Toggle),
            id => self.of_thread(id)?,
        };
        // What is about a conversation is nothing where there is none.
        let here = matches!(order, Order::Panel(_) | Order::Terminal(_));
        (!here || self.shown.thread().is_some()).then(|| self.obey(ctx, order)).flatten()
    }

    /// The same for what is in the box.
    fn in_the_box(&mut self, ctx: &Context, id: &str) {
        match id {
            "stash" => self.composer.set_aside(ctx, self.shown),
            "composer-model" => chip::open(ctx, self.words.say(MODEL)),
            "composer-effort" => chip::open(ctx, self.words.say(EFFORT)),
            "composer-mode" => chip::open(ctx, self.words.say(PERMISSION)),
            _ => ctx.memory_mut(|memory| memory.request_focus(composer::field())),
        }
    }

    /// The same for what changes the conversation on screen.
    fn of_thread(&self, id: &str) -> Option<Order> {
        let thread = self.store.thread(self.shown.thread()?)?;
        let thread_id = thread.id;
        Some(match id {
            "find" => Order::Seek(Sought::Here),
            "pin" => Order::tell::<Pin>(PinParams { thread_id, pinned: Some(!thread.pinned) }),
            "rename" => Order::Name(Named::Title(thread_id), thread.title.clone()),
            "retitle" => Order::tell::<Retitle>(ThreadParams { thread_id }),
            "archive" => Order::tell::<Archive>(ArchiveParams { thread_id, archived: Some(true), only_if_idle: false }),
            "copy-answer" => Order::Copy(self.store.open.as_ref()?.answer()?),
            _ => return None,
        })
    }

    /// Sends what is written, and begins another conversation in the same project.
    fn send_and_go(&mut self, ctx: &Context) -> Option<()> {
        let written = self.composer.drafts.of(self.shown);
        if !written.is_ready() {
            return None;
        }
        let (prompt, from) = (written.leave(), self.shown);
        let project = match from {
            Shown::Draft(project) => project,
            Shown::Thread(thread) => self.store.thread(thread)?.project_id?,
            _ => return None,
        };
        self.stays = matches!(from, Shown::Draft(_));
        self.obey(ctx, Order::Send(from, prompt.into(), false));
        self.visit(Shown::Draft(project));
        Some(())
    }

    /// A digit is the option it stands for, as long as nothing is written. Its key is not looked at, since many
    /// keyboards write digits with Shift.
    fn digit(&self, ui: &Ui, orders: &mut Vec<Order>) {
        let digit = |event: &Event| match event {
            Event::Text(text) => text.parse::<usize>().ok().filter(|digit| (1..10).contains(digit)),
            _ => None,
        };
        let Some(typed) = ui.input(|input| input.events.iter().find_map(digit)) else {
            return;
        };
        let option = self.question().and_then(|asked| asked.options.get(typed - 1));
        let Some(option) = option.filter(|_| self.composer.is_blank(self.shown)) else {
            return;
        };
        ui.input_mut(|input| input.events.retain(|event| digit(event).is_none()));
        orders.push(Order::Pick(option.id.clone()));
    }

    /// The box lends its keys to the call that waits, as long as nothing is written. One that is held down says nothing:
    /// it was pressed for something else.
    fn verdict(&self, ui: &Ui, covered: bool, orders: &mut Vec<Order>) {
        let asked = self.shown.thread().and_then(|thread| self.store.request(thread));
        let Some(Request::Permission(asked)) = asked else {
            return;
        };
        if covered || !self.store.connected || !self.composer.is_blank(self.shown) {
            return;
        }
        let said = |event: &Event| match event {
            Event::Key { key, pressed: true, repeat: false, modifiers, .. } => Verdict::typed(asked, *key, *modifiers),
            _ => None,
        };
        let Some(verdict) = ui.input(|input| input.events.iter().find_map(said)) else {
            return;
        };
        ui.input_mut(|input| input.events.retain(|event| said(event).is_none()));
        orders.push(verdict.on(asked));
    }

    /// The conversation before this one or after it: in the list, among those that wait for the person, or that of
    /// another project.
    fn step(&mut self, ctx: &Context, id: &str) -> Option<()> {
        let (among, way) = id.rsplit_once('-')?;
        let set = &Setter { ctx, theme: Theme::of(ctx), words: self.words };
        let mut threads = self.sidebar.rows(&self.view(set));
        let from = self.shown.thread();
        let of = |id: ThreadId| self.store.thread(id).and_then(|thread| thread.project_id);
        let needs = |id: ThreadId| {
            let stands = self.store.thread(id).is_some_and(|thread| state(thread).0.needs());
            stands || self.store.request(id).is_some()
        };
        let mut seen = HashSet::new();
        match among {
            "waiting" => threads.retain(|id| Some(*id) == from || needs(*id)),
            // The one on screen stands for its project, the first of the list for each of the others.
            "project" => threads.retain(|id| match from.map(of) {
                Some(here) if here == of(*id) => Some(*id) == from,
                _ => seen.insert(of(*id)),
            }),
            _ => {}
        }
        let by = if way == "next" { 1 } else { -1 };
        let here = threads.iter().position(|thread| Some(*thread) == from);
        let to = here.map_or(0, |here| (here as isize + by).rem_euclid(threads.len() as isize) as usize);
        self.visit(Shown::Thread(*threads.get(to)?));
        Some(())
    }
}

const fn restored(thread_id: ThreadId) -> ArchiveParams {
    ArchiveParams { thread_id, archived: Some(false), only_if_idle: false }
}
