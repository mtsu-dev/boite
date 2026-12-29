//! What the keyboard does in the window, besides writing.

use super::{App, HOME, Machines, Order, Shown, View, late};
use crate::{
    asks::Verdict,
    chip,
    composer::{
        self,
        cold::{self, Cold},
    },
    desk::sure::Sure,
    export::To,
    find, incidents,
    naming::Named,
    pages::{self, Page, keyboard},
    panel::{self, Surface, Wish},
    search::Sought,
    sheet::Setter,
    store::{Conversation, Request},
    terminal::{self, Drawer},
    texts::{CONNECT, EFFORT, MODEL, PERMISSION, Text},
    theme::Theme,
    undo, voice,
    welcome::Welcome,
    zoom::{self, Zoom},
};
use api::threads::{Pin, PinParams, Retitle, ThreadParams};
use egui::{Context, Event, Key, Modifiers, Popup, Ui};

const NEEDS_THREAD: Text =
    Text("Open a conversation to use the terminal.", "Ouvrez une conversation pour utiliser le terminal.");

impl App {
    pub(super) fn keys(&mut self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) {
        self.whip.keys(ui);
        let records = self.shown == Shown::Settings(Page::Keyboard);
        let now = self.sidebar.kept.look.zoom;
        let to = ui.ctx().with_plugin(|zoom: &mut Zoom| {
            (zoom.records, zoom.wheel) = (records, self.store.chords.wheel());
            zoom.walk(now)
        });
        orders.extend(to.filter(|to| *to != now).map(|to| Order::Set(zoom::KEY, to.into())));
        // A line of the settings that listens has every key, until the page is left.
        if records && keyboard::listens(ui.ctx()).is_some() {
            return;
        }
        // While someone speaks, Escape is about nothing else, wherever the keyboard is.
        let speaks = self.composer.dictates(ui.ctx(), self.shown);
        if speaks && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            orders.push(Order::Voice(voice::Wish::Discard));
        }
        // The keyboard has left it by now: Escape takes it away before anything is drawn.
        let escapes = ui.input(|input| input.key_pressed(Key::Escape));
        if escapes && self.toasts.escape() {
            ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
        }
        // What is dragged goes back where it was.
        if self.sidebar.is_dragged() && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape)) {
            self.sidebar.let_go();
        }
        if let Some((.., wrote)) = &mut self.offered {
            // A text has its own way back. The box has the keyboard whenever nothing else does, so it counts once the
            // person wrote in it.
            let writes = |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Cut | Event::Ime(_));
            *wrote |= ui.input(|input| input.events.iter().any(writes));
            let rests = !*wrote && ui.memory(|memory| memory.has_focus(composer::field()));
            // In a shell or in a page, the key is theirs.
            let is_theirs = terminal::held(ui.ctx()).is_some() || panel::is_in_page(ui.ctx());
            if (rests || !is_theirs && !ui.ctx().text_edit_focused())
                && ui.input_mut(|input| input.consume_key(Modifiers::COMMAND, Key::Z))
            {
                orders.push(Order::TakeBack);
            }
        }
        let numbered = self.sidebar.numbers(ui.ctx(), &self.view(set));
        self.sidebar.numbered = numbered;
        let held = terminal::held(ui.ctx());
        if let Some(shell) = held {
            Drawer::keys(ui, &self.view(set), shell, orders);
        }
        if let Some(viewer) = &mut self.looked {
            viewer.saves(ui, orders);
        }
        if panel::saves(ui) {
            orders.push(Order::Panel(Wish::Flip(panel::SAVE.into())));
        }
        // The one of a shell that has the keyboard comes before those of the window.
        if let Some(id) = self.store.chords.pressed(ui, held.is_some(), self.may(ui.ctx())) {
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
        if let Some(tour) = &mut self.welcome {
            tour.keys(ui);
        }
        // What is written elsewhere has its own keys. Escape takes the focus off before anything is drawn. A button has
        // no use for it.
        let elsewhere = self.late.elsewhere;
        if elsewhere && (self.late.writes || !escapes || self.find.as_ref().is_some_and(find::Bar::holds)) {
            return;
        }
        let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
        let covered = self.is_covered(ui.ctx()) || self.sheet.is_some() || Popup::is_any_open(ui.ctx());
        // What it closes comes before the page, or the turn, that is behind.
        let covered = covered || late::is_to_close(ui.ctx());
        if !self.late.is_on() && !elsewhere {
            let covered = covered || self.panel.over;
            self.digit(ui, covered, orders);
            self.verdict(ui, covered, orders);
        }
        if self.panel.over && !covered && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Panel(Wish::Toggle));
        }
        let page = matches!(self.shown, Shown::Settings(_) | Shown::Activity | Shown::Incidents | Shown::People);
        // What a page asks goes first, and the page itself takes it away.
        if page && !covered && pages::is_asked(ui.ctx()) {
            return;
        }
        if page && !covered && pressed(Modifiers::NONE, Key::Escape) {
            let stays = match self.shown {
                Shown::Incidents => incidents::back(ui.ctx()),
                Shown::People => crate::people::back(ui.ctx()),
                Shown::Activity => crate::people::folds(ui.ctx()),
                _ => false,
            };
            let leaves = if matches!(self.shown, Shown::Settings(_)) { Order::Leave } else { Order::Back };
            orders.extend((!stays).then_some(leaves));
        }
        // What is asked is not thrown away with the turn by a habit, and a machine that is away would hear of it too late.
        let answers = self.shown.thread().and_then(|thread| self.composer.asked(&self.store, thread));
        let kept = self.composer.keeps_escape(self.shown)
            || !self.store.connected
            || answers.is_some_and(|asked| asked.question().is_some());
        let works = self.store.open.as_ref().is_some_and(Conversation::is_going);
        if works && !covered && !kept && pressed(Modifiers::NONE, Key::Escape) {
            orders.push(Order::Stop);
        }
    }

    /// Does what one of the commands is for, by its name.
    pub(super) fn run(&mut self, ctx: &Context, id: &str) -> Option<()> {
        if self.uncovers(ctx, id) { Some(()) } else { self.does(ctx, id, false) }
    }

    /// The same, where the conversation that it is about is on screen. One that just came there has its panel opened,
    /// and never closed.
    pub(super) fn does(&mut self, ctx: &Context, id: &str, came: bool) -> Option<()> {
        let set = Setter { ctx, theme: &Theme::of(ctx), words: self.words };
        let view = self.view(&set);
        let panel = |surface| Order::Panel(if came { Wish::Show(surface) } else { Wish::Key(surface) });
        let under = self.beneath(&view);
        let theme = |name: &str| Order::Set("window.look.theme", name.into());
        let order = match id {
            "new-thread" => Order::Show(under.next()?).on(under.seat),
            // The keys that opened it close it.
            "palette" if self.search.as_ref().is_some_and(|search| !search.is_of_homes()) => {
                self.search = None;
                return Some(());
            }
            "palette" => Order::Seek(Sought::Conversation),
            "add-project" => Order::Browse(None),
            // Asked for again, the page the person is on stays.
            "settings" if matches!(self.shown, Shown::Settings(_)) => return None,
            "settings" => Order::Setting(Page::Home, None),
            "appearance" => Order::Setting(Page::Appearance, None),
            "archived" => Order::Setting(Page::Archived, None),
            "keyboard" => Order::Setting(Page::Keyboard, None),
            "task-manager" => Order::Setting(Page::Tasks, None),
            "pair" => Order::Setting(Page::Machines, Some(CONNECT.0)),
            "import-session" => Order::Import(under.project()?).on(under.seat),
            "export-thread" => Order::Export(under.shown.thread()?, To::File).on(under.seat),
            "providers" => Order::Setting(Page::Accounts, None),
            "theme-dark" => theme("dark"),
            "theme-light" => theme("light"),
            "theme-system" => theme("system"),
            "composer-attach" => Order::Files { folder: false },
            "tour" => {
                self.welcome = Some(Welcome::called(ctx.memory(|memory| memory.focused())));
                // It stands beside a conversation, and not beside the page that has the button.
                if matches!(self.shown, Shown::Settings(_)) {
                    self.leave_pages();
                }
                return Some(());
            }
            "sidebar" => {
                self.sidebar.turn(Machines::of(&self.hub, &self.store, self.shown));
                return Some(());
            }
            "send-and-draft" => return self.send_and_go(ctx),
            "stash" | "composer-model" | "composer-effort" | "composer-mode" | "focus-composer" => {
                self.in_the_box(ctx, id);
                return Some(());
            }
            "reopen-thread" => undo::reopen(),
            "archive" if let Some(thread) = view.thread().filter(|thread| thread.incognito) => {
                self.sure = Some(Sure::erase(self.words, &thread.title, undo::delete(&view, thread)));
                return Some(());
            }
            "region-next" | "region-previous" => return self.leap(ctx, id == "region-next"),
            _ if id.ends_with("-previous") || id.ends_with("-next") => return self.step(ctx, id),
            _ if id.starts_with("thread-") => {
                let (seat, thread) = self.sidebar.at(&view, id.strip_prefix("thread-")?.parse().ok()?)?;
                Order::Show(Shown::Thread(thread)).on(seat)
            }
            "changes" => panel(Surface::Changes),
            "files" => panel(Surface::Files),
            // It is only ever opened: a page is closed as a tab is.
            "browser" => Order::Panel(Wish::Show(Surface::Browser)),
            "tasks" => panel(Surface::Tasks),
            "subagents" => panel(Surface::Agents),
            "trace" => panel(Surface::Trace),
            "panel" => Order::Panel(Wish::Toggle),
            "close-surface" => Order::Panel(Wish::Shut),
            // The key would do nothing at all: it says what it needs.
            "terminal" if self.shown.thread().is_none() => {
                self.store.problems.say(self.words.say(NEEDS_THREAD));
                return Some(());
            }
            "terminal" => Order::Terminal(terminal::Wish::Toggle),
            // A new conversation has nothing to find in yet: there the same keys choose its project.
            "find" if self.shown.draft().is_some() => Order::Seek(Sought::Project),
            "rename" if let Some(order) = self.sidebar.names(ctx, &view) => order,
            id => self.of_thread(&under, id)?,
        };
        // The settings open on this computer, whichever machine is in front.
        let opens = matches!(order, Order::Setting(..)) && !matches!(self.shown, Shown::Settings(_));
        let order = if opens { order.on(HOME) } else { order };
        // What is about a conversation is nothing where there is none.
        let here = matches!(order, Order::Panel(_) | Order::Terminal(_));
        (!here || self.shown.thread().is_some()).then(|| self.obey(ctx, order)).flatten()
    }

    /// The same for what is in the box.
    fn in_the_box(&mut self, ctx: &Context, id: &str) {
        match id {
            "stash" => self.set_aside(ctx),
            "composer-model" => chip::open(ctx, self.words.say(MODEL)),
            "composer-effort" => chip::open(ctx, self.words.say(EFFORT)),
            "composer-mode" => chip::open(ctx, self.words.say(PERMISSION)),
            _ => ctx.memory_mut(|memory| memory.request_focus(composer::field())),
        }
    }

    /// The same for what changes the conversation on screen.
    fn of_thread(&self, view: &View, id: &str) -> Option<Order> {
        // A page can cover one of another machine.
        let on = |order: Order| if view.seat == self.hub.seat { order } else { order.on(view.seat) };
        // What was said can be there before the list has its conversation.
        if id == "find" {
            return view.shown.thread().map(|_| on(Order::FindHere));
        }
        let thread = view.thread()?;
        let thread_id = thread.id;
        let order = match id {
            "pin" => Order::tell::<Pin>(PinParams { thread_id, pinned: Some(!thread.pinned) }),
            "rename" => Order::Name(Named::Title(thread_id), thread.title.clone()),
            "retitle" => Order::tell::<Retitle>(ThreadParams { thread_id }),
            "archive" => undo::put_away(view, thread, false),
            "copy-answer" => Order::Copy(self.store.open.as_ref()?.answer(thread.agent_session_id.is_some())?),
            _ => return None,
        };
        Some(on(order))
    }

    /// Sends what is written, and begins another conversation in the same project.
    fn send_and_go(&mut self, ctx: &Context) -> Option<()> {
        if self.composer.cold.is_some() || self.late.is_on() {
            return None;
        }
        // One that is private is erased when it is left. An answer or a command is not work to leave behind either.
        let set = Setter { ctx, theme: &Theme::of(ctx), words: self.words };
        if self.is_private(self.shown) || !self.composer.is_prompt(&self.view(&set)) {
            // The box takes it once it is drawn.
            (self.composer.enters, self.sheet) = (true, None);
            return Some(());
        }
        if let Some(may_leave) = self.composer.sends_later(&self.store, self.shown) {
            return if may_leave { self.go_on(self.shown) } else { Some(()) };
        }
        let written = self.composer.drafts.of(self.shown);
        if !written.is_ready() {
            return None;
        }
        if let Some(mut cold) = Cold::of(&self.store, self.shown, written) {
            cold.goes = true;
            return self.cold(ctx, cold::Wish::Weigh(cold.into()));
        }
        let (prompt, from) = (written.leave(), self.shown);
        if from.draft().is_some() {
            self.stays.insert(prompt.id.clone());
        }
        self.obey(ctx, Order::Send(from, prompt.into(), false));
        self.go_on(from)
    }

    /// Opens another draft in the project of what was just sent.
    pub(super) fn go_on(&mut self, from: Shown) -> Option<()> {
        let project = match from {
            Shown::Thread(thread) => Some(self.store.thread(thread)?.project_id?),
            _ => from.draft()?,
        };
        self.visit(self.vacant(Shown::draft_of(project)));
        Some(())
    }

    /// A digit is the option it stands for, as long as nothing is written. Its key is not looked at, since many
    /// keyboards write digits with Shift.
    fn digit(&self, ui: &Ui, covered: bool, orders: &mut Vec<Order>) {
        let digit = |event: &Event| match event {
            Event::Text(text) => text.parse::<usize>().ok().filter(|digit| (1..10).contains(digit)),
            _ => None,
        };
        let Some(typed) = ui.input(|input| input.events.iter().find_map(digit)) else {
            return;
        };
        // One of a subagent has them while the keyboard is nowhere: the box is not to answer it.
        let writes = ui.memory(|memory| memory.has_focus(composer::field()));
        let thread = self.shown.thread().filter(|thread| !self.composer.is_folded(*thread));
        let asked = self.question().filter(|asked| thread == Some(asked.thread_id) || (thread.is_some() && !writes));
        let asked = asked.filter(|asked| composer::is_plain(asked));
        let option = asked.and_then(|asked| asked.options.get(typed - 1));
        let Some(option) = option.filter(|_| !covered && self.composer.is_blank(self.shown)) else {
            return;
        };
        ui.input_mut(|input| input.events.retain(|event| digit(event).is_none()));
        orders.push(Order::Pick(option.id.clone()));
    }

    /// The box lends its keys to the call that waits, as long as nothing is written. One that is held down says nothing:
    /// it was pressed for something else.
    fn verdict(&self, ui: &Ui, covered: bool, orders: &mut Vec<Order>) {
        let asked = self.shown.thread().and_then(|thread| self.composer.asked(&self.store, thread));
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
}
