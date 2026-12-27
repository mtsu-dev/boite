//! A small page that an agent keeps for the person: what it is for, who keeps it, which sources it may read, and the page.
//!
//! The system draws it. A page of ours, `app.html`, is around the one of the agent, which is in a frame without an origin:
//! it loads nothing, goes nowhere, and has its state and its approved sources by a port. It can save its state, and that
//! is all it can ask for.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, Shown, View},
    desk::sure::Sure,
    sheet::{Look, Setter, press},
    shown::{NOT_HAD, live},
    texts::{ALLOW, DELETE, Text},
    theme::{Face, TEXT_META, Theme, icon},
    web::{self, Deed, Opening, Profile, Source},
};
use api::{
    PanelAppId, ThreadId,
    panel_apps::{
        self as apps, Allow, Change, Changed, PanelApp, Pin, PinParams, Read, ReadParams, Remove, RemoveParams, Revoke,
        Save, SaveParams, SourceParams, SourceSpec, Target,
    },
};
use client::Told;
use egui::{Id, Rect, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

pub const APP: Text = Text("App", "Application");
pub const HEADING: Text = Text("Panel apps", "Applications du panneau");
pub const PINNED: Text = Text("Pinned to project", "Épinglée au projet");
const DETAILS: Text = Text("App details", "Détails de l'application");
const PENDING: Text = Text("Awaiting approval ({})", "En attente d'autorisation ({})");
const ERRORS: Text = Text("Source errors ({})", "Erreurs de source ({})");
const MAINTAINED: Text = Text("Maintained by", "Conversation responsable");
const TO_PROJECT: Text = Text("Pin to project", "Épingler au projet");
const FROM_PROJECT: Text = Text("Unpin from project", "Désépingler du projet");
const ERASE: Text = Text("Delete app", "Supprimer l'application");
const ERASE_IT: Text = Text("Delete {}?", "Supprimer {}\u{a0}?");
const ERASED: Text = Text(
    "This deletes the app, all its versions, saved state and data sources for everyone in the project.",
    "Cette action supprime l'application, toutes ses versions, son état enregistré et ses sources de données pour tout le projet.",
);
const SOURCES: Text = Text("Data sources", "Sources de données");
const UNAVAILABLE: Text = Text("Data unavailable", "Données indisponibles");
const ALLOW_IT: Text = Text("Allow {} to read this source?", "Autoriser {} à lire cette source\u{a0}?");
/// The page of ours that stands around one.
pub const HOST: &str = include_str!("app.html");

/// What the page of ours says.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum Word {
    /// It is there, and has no app yet.
    Open,
    Ready,
    Failed,
    #[serde(rename_all = "camelCase")]
    Save {
        state_version: u32,
        json: String,
    },
}

pub struct App {
    id: PanelAppId,
    page: Page,
    revision: u64,
    app: Option<PanelApp>,
    problem: Option<String>,
    /// Its details show.
    open: bool,
    failed: bool,
    /// What its page waits to be told: the app itself, and whether its state was saved.
    begins: bool,
    saving: bool,
    saved: Option<bool>,
    /// What it was told last, and what that was made of.
    told: Option<(u64, Value, Arc<str>)>,
}

impl App {
    pub fn of(id: PanelAppId) -> Self {
        // Where there is no page, the details are all there is.
        let open = !web::draws();
        let (page, revision, app, problem) = <_>::default();
        Self {
            id,
            page,
            revision,
            app,
            problem,
            open,
            failed: false,
            begins: false,
            saving: false,
            saved: None,
            told: None,
        }
    }

    fn read(&self, asks: &Asks) {
        let at = Target { thread_id: asks.thread, id: self.id };
        let known_version = self.app.as_ref().map(|app| app.summary.version);
        asks.latest::<Self, Read>(self.id, ReadParams { at, known_version }, |pane, answer, _| match answer {
            Ok(app) => pane.take(app),
            Err(problem) => {
                (pane.app, pane.problem) = (None, Some(problem));
                pane.revision += 1;
            }
        });
    }

    /// Takes what the core says of it. The page of a version it has already does not come again.
    fn take(&mut self, mut next: PanelApp) {
        match self.app.take() {
            Some(before) if before.summary.version == next.summary.version => next.html = before.html,
            _ => (self.failed, self.begins, self.saving, self.saved) = <_>::default(),
        }
        (self.app, self.problem) = (Some(next), None);
        self.revision += 1;
    }

    fn save(&mut self, state_version: u32, json: &str, asks: &Asks) -> Option<()> {
        let version = self.app.as_ref()?.summary.version;
        let Ok(state) = serde_json::from_str(json) else {
            self.saved = Some(false);
            return None;
        };
        self.saving = true;
        let at = Target { thread_id: asks.thread, id: self.id };
        asks.ask::<Self, Save>(SaveParams { at, version, state_version, state }, move |pane, answer, _| {
            // Another version has another page, which asked for nothing.
            if pane.app.as_ref().is_none_or(|app| app.summary.version != version) {
                return;
            }
            pane.saving = false;
            pane.saved = Some(answer.is_ok());
            answer.into_iter().for_each(|app| pane.take(app));
        });
        Some(())
    }

    /// The line that opens its details, and says what in them waits.
    fn bar(&mut self, ui: &Ui, set: &Setter, bar: Rect, app: &PanelApp) {
        let (theme, words) = (set.theme, set.words);
        let errors = app.sources.iter().filter(|source| source.error.is_some()).count();
        let waits = app.sources.iter().filter(|source| !source.approved).count();
        let (said, ink) = match (errors, waits) {
            (0, 0) => (words.say(DETAILS).to_string(), theme.foreground),
            (0, waits) => (words.fill(PENDING, waits), theme.live),
            (errors, _) => (words.fill(ERRORS, errors), theme.danger),
        };
        let label = set.line(&*said, Theme::text(Face::Text, TEXT_META, ink), bar.width() - 90.0);
        let size = vec2(label.size().x + 38.0, 28.0);
        let place = Rect::from_min_size(pos2(bar.left(), bar.center().y - 14.0), size);
        let pressed = press(ui, Id::unique("app details"), place, &said, Look::Bare, theme);
        ui.ctx().accesskit_node_builder(pressed.id, |node| node.set_expanded(self.open));
        let mark = set.icon(if self.open { icon::CHEVRON_UP } else { icon::CHEVRON_DOWN }, 14.0, theme.muted);
        ui.painter().galley(pos2(place.left() + 8.0, bar.center().y - mark.size().y / 2.0), mark, theme.muted);
        ui.painter().galley(pos2(place.left() + 28.0, bar.center().y - label.size().y / 2.0), label, ink);
        self.open ^= pressed.clicked();
        if app.summary.pinned {
            let at = Rect::from_center_size(pos2(place.right() + 16.0, bar.center().y), vec2(24.0, 24.0));
            let mark = set.icon(icon::PIN, 14.0, theme.muted);
            ui.painter().galley(at.center() - mark.size() / 2.0, mark, theme.muted);
            let held = ui.interact(at, Id::unique("app pinned"), Sense::hover());
            held.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, words.say(PINNED)));
            held.on_hover_text(words.say(PINNED));
        }
    }

    /// The page itself, with what it waits for.
    fn draw(&mut self, ui: &Ui, set: &Setter, app: &PanelApp, room: Rect, orders: &mut Vec<Order>) {
        let page = named(app);
        let theme = live::theme(set.theme);
        if self.told.as_ref().is_none_or(|(revision, known, _)| *revision != self.revision || *known != theme) {
            let state = snapshot(app, &theme).to_string().into();
            self.told = Some((self.revision, theme, state));
        }
        let Some((.., state)) = &self.told else { return };
        let begins = std::mem::take(&mut self.begins)
            .then(|| format!("boite.open({})", json!({ "name": app.summary.name, "html": app.html })));
        let saved = self
            .saved
            .take()
            .map(|is_saved| if is_saved { format!("boite.saved({state})") } else { "boite.refused()".into() });
        orders.extend(begins.into_iter().chain(saved).map(|script| Deed::Run(script).to(&page)));
        let [red, green, blue, _] = set.theme.background.to_array();
        let html = HOST.into();
        let source = Source::Ours { html, state: state.clone(), ground: [red, green, blue] };
        let place = web::floor(ui, &page, &app.summary.name, room, set.theme, orders);
        web::stand(ui, &page, Opening { source, profile: Profile::Private }, place);
    }
}

/// What its page is called: each version has another one.
fn named(app: &PanelApp) -> String {
    format!("{}{}/{}", web::APPS, app.summary.id, app.summary.version)
}

/// What an app sees: its state, and what the sources that the person allowed say.
fn snapshot(app: &PanelApp, theme: &Value) -> Value {
    let allowed = app.sources.iter().filter(|source| source.approved);
    let sources: Map<_, _> =
        allowed.filter_map(|source| Some((source.id.to_string(), source.value.clone()?))).collect();
    json!({ "state": app.state, "stateVersion": app.summary.state_version, "sources": sources, "theme": theme })
}

impl Pane for App {
    fn ask(&mut self, asks: &Asks) {
        // Whether that was saved was said while it was out of sight.
        if std::mem::take(&mut self.saving) {
            self.saved = Some(false);
        }
        self.read(asks);
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if told.read::<Changed>().is_ok_and(|changed| changed.id == self.id && changed.change != Change::Remove) {
            self.read(asks);
        }
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn page(&self) -> Option<String> {
        self.app.as_ref().map(named)
    }

    fn said(&mut self, said: &str, asks: &Asks) {
        match serde_json::from_str(said) {
            Ok(Word::Open) => self.begins = true,
            Ok(Word::Failed) => self.failed = true,
            Ok(Word::Save { state_version, json }) => drop(self.save(state_version, &json, asks)),
            Ok(Word::Ready) | Err(_) => {}
        }
    }

    fn has_head(&self, _: &View) -> bool {
        self.app.is_some()
    }

    fn head(&mut self, ui: &mut Ui, view: &View, room: Rect, _: &mut Vec<Order>) {
        if let Some(app) = self.app.take() {
            self.bar(ui, view.set, room, &app);
            self.app = Some(app);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let whole = ui.max_rect();
        let Some(app) = self.app.take() else {
            let problem = self.problem.as_ref();
            return self.page.show(ui, view, self.revision, orders, |rows| rows.missing(problem));
        };
        let mut room = whole;
        if self.open {
            let share = if web::draws() && !self.failed { 0.6 } else { 1.0 };
            let tall = self.page.tall().min(room.height() * share);
            let (above, below) = room.split_top_bottom_at_y(room.top() + tall);
            let at = view.shown.thread().unwrap_or(app.summary.thread_id);
            ui.scope_builder(UiBuilder::new().max_rect(above), |ui| {
                ui.set_clip_rect(ui.clip_rect().intersect(above));
                self.page.show(ui, view, self.revision, orders, |rows| details(rows, view, &app, at));
            });
            // Their height is known once they are there.
            if self.page.tall().min(room.height() * share) != tall {
                ui.ctx().request_repaint();
            }
            ui.painter().hline(room.x_range(), below.top() - 0.5, Theme::hairline(view.set.theme.border));
            room = below;
        }
        if web::draws() && !self.failed {
            self.draw(ui, view.set, &app, room, orders);
        }
        self.app = Some(app);
        if web::draws() && !self.failed {
            return;
        }
        let said = view.set.words.say(if web::draws() { NOT_HAD } else { web::MISSING });
        let text = view.set.text(said, Theme::text(Face::Text, TEXT_META, view.set.theme.muted), room.width() - 32.0);
        let place = Rect::from_min_size(room.min + vec2(16.0, 12.0), text.size());
        let held = ui.interact(place, Id::unique("no app"), Sense::hover());
        held.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, said));
        ui.painter().galley(place.min, text, view.set.theme.muted);
    }
}

/// What it is for, who keeps it, what can be done with it and what it wants to read. `thread` is where it is looked at.
fn details(rows: &mut Rows, view: &View, app: &PanelApp, thread: ThreadId) {
    let (words, theme, own) = (view.set.words, view.set.theme, &app.summary);
    let at = Target { thread_id: thread, id: own.id };
    let press = |mark, ink, name: Text, order| Row {
        mark: Some(Mark::Icon(mark, ink)),
        title: words.say(name).into(),
        order: Some(order),
        ..Row::default()
    };
    rows.words(&own.mission, theme.foreground);
    let keeper = view.store.thread(own.thread_id).map_or_else(|| own.thread_id.to_string(), |of| of.title.clone());
    rows.row(Row {
        mark: Some(Mark::Icon(icon::BOT, theme.muted)),
        title: keeper,
        under: words.say(MAINTAINED).into(),
        order: Some(Order::Show(Shown::Thread(own.thread_id))),
        ..Row::default()
    });
    let (mark, name) = if own.pinned { (icon::PIN_OFF, FROM_PROJECT) } else { (icon::PIN, TO_PROJECT) };
    rows.row(press(mark, theme.muted, name, Order::tell::<Pin>(PinParams { at, pinned: !own.pinned })));
    let removes = Order::tell::<Remove>(RemoveParams { at, version: own.version });
    let sure = Sure::of(words.fill(ERASE_IT, &own.name), words.say(ERASED).into(), DELETE, removes);
    rows.row(press(icon::TRASH, theme.danger, ERASE, Order::Sure(Box::new(sure))));
    if app.sources.is_empty() || !rows.section(words.say(SOURCES), app.sources.len()) {
        return;
    }
    for source in &app.sources {
        let (mark, kind, address) = match &source.spec {
            SourceSpec::File { path } => (icon::FILE, Text("Project file", "Fichier du projet"), path.clone()),
            SourceSpec::Https { url } => (icon::GLOBE, Text("HTTPS address", "Adresse HTTPS"), url.clone()),
            SourceSpec::Thread => (
                icon::CLOCK,
                Text("Conversation status and timestamps", "État et horodatages de la conversation"),
                own.thread_id.to_string(),
            ),
        };
        let this = SourceParams { at, source_id: source.id };
        let gone = source.error.as_ref();
        rows.row(Row {
            key: source.id.to_string(),
            mark: Some(Mark::Icon(mark, theme.muted)),
            title: words.say(kind).into(),
            under: address.clone(),
            end: gone.map(|_| words.say(UNAVAILABLE).into()).unwrap_or_default(),
            ink: gone.map(|_| theme.danger),
            tip: gone.map_or_else(|| address.clone(), |why| format!("{address}\n{why}")),
            ..Row::default()
        });
        if !source.approved {
            let what = [words.say(kind), &address, &source.id.to_string()].join("\n");
            let allows = Order::tell::<Allow>(this.clone());
            let sure = Sure::of(words.fill(ALLOW_IT, &own.name), what, ALLOW, allows);
            let row = press(icon::CHECK, theme.muted, ALLOW, Order::Sure(Box::new(sure)));
            rows.row(Row { key: format!("allow {}", source.id), depth: 1, ..row });
        }
        let ends = if source.approved { Text("Revoke", "Révoquer") } else { Text("Decline", "Refuser") };
        let row = press(icon::BAN, theme.muted, ends, Order::tell::<Revoke>(this));
        rows.row(Row { key: format!("end {}", source.id), depth: 1, ..row });
    }
}

/// Opens one: the core tells all that show the conversation, this window too.
pub fn opens(thread_id: ThreadId, id: PanelAppId) -> Order {
    Order::tell::<apps::Open>(Target { thread_id, id })
}
