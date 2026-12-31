//! Bringing in a conversation that a person had with Claude Code or Codex outside Boite.

use crate::{
    app::{Order, View},
    ask::Ask,
    cut,
    experiments::{Experiment, Experiments},
    folders::{end, room, whole},
    menu,
    sheet::{Look, Setter, press},
    store::{News, Store},
    texts::{ACCOUNTS, CLOSE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{
    AccountId, ProjectId,
    imports::{Importable, List, Run, RunParams},
    projects::{Project, ProjectParams},
    threads::Thread,
};
use egui::{Frame, Id, Margin, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};

const ITEM: Text = Text("Import a session", "Importer une session");
const TITLE: Text = Text("Import a session into {}", "Importer une session dans {}");
const INTRO: Text = Text(
    "Claude Code and Codex sessions started in this folder. One becomes a conversation with its history, and the next turn continues it.",
    "Sessions Claude Code et Codex lancées dans ce dossier. L'une d'elles devient une conversation avec son historique, et le tour suivant le continue.",
);
const EMPTY: Text =
    Text("No Claude Code or Codex session for this folder.", "Aucune session Claude Code ou Codex pour ce dossier.");
const LOOKING: Text = Text("Looking for sessions", "Recherche des sessions");
const IMPORTED: Text = Text("Imported", "Importée");
const IMPORTING: Text = Text("Importing", "Import en cours");
const CHOOSE: Text = Text("Choose an account for {}", "Choisir un compte pour {}");

const WIDE: f32 = 528.0;
const TALL: f32 = 488.0;
const LINE: f32 = 36.0;
const PAD: f32 = 10.0;

/// The dialog while it is open.
pub struct Imports {
    project: ProjectId,
    found: Option<Result<Vec<Importable>, String>>,
    /// The file of the one that comes in now: the dialog stays until it is there.
    running: Option<String>,
    /// Why the last one did not.
    problem: Option<String>,
    /// The first line took the keyboard.
    held: bool,
}

/// What the core says to the dialog.
pub enum Heard {
    Found(ProjectId, Result<Vec<Importable>, String>),
    Brought(Result<Box<Thread>, String>),
}

/// The line of the menu of a project, once the person switched the experiment on.
pub fn item(ui: &mut Ui, view: &View, project: &Project, orders: &mut Vec<Order>) {
    if is_on(view.store) && menu::item(ui, view.set, icon::IMPORT, view.set.words.say(ITEM)) {
        orders.push(Order::Import(project.id));
        orders.push(list(project.id));
    }
}

fn is_on(store: &Store) -> bool {
    let kept = store.settings.get("window").and_then(|window| window.get("experiments"));
    let kept = kept.and_then(|kept| serde_json::from_value::<Experiments>(kept.clone()).ok());
    kept.is_some_and(|kept| kept.is_on(Experiment::SessionImport))
}

fn list(project_id: ProjectId) -> Order {
    Order::Ask(Ask::of::<List>(ProjectParams { project_id }, move |answer| {
        News::Imports(Heard::Found(project_id, answer.map_err(|problem| problem.message)))
    }))
}

fn run(params: RunParams) -> Order {
    Order::Ask(Ask::of::<Run>(params, |answer| {
        let read = |thread: api::Json<Thread>| thread.read().map(Box::new).map_err(|error| error.to_string());
        News::Imports(Heard::Brought(answer.map_err(|problem| problem.message).and_then(read)))
    }))
}

impl Imports {
    pub fn of(project: ProjectId) -> Self {
        Self { project, found: None, running: None, problem: None, held: false }
    }

    /// The conversation that came in, which ends the dialog.
    pub fn hear(&mut self, heard: Heard) -> Option<Box<Thread>> {
        match heard {
            Heard::Found(project, found) if project == self.project => self.found = Some(found),
            Heard::Found(..) => {}
            Heard::Brought(brought) => {
                self.running = None;
                match brought {
                    Ok(thread) => return Some(thread),
                    Err(problem) => self.problem = Some(problem),
                }
            }
        }
        None
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let (set, theme) = (view.set, view.set.theme);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(16)).fill(theme.overlay());
        let room = room(ui.ctx());
        let shown = whole(ui, Id::unique("imports"), frame, |ui| {
            let width = WIDE.min(room.x);
            ui.set_width(width);
            self.head(ui, view, width);
            let lines = self.found.as_ref().and_then(|found| found.as_ref().ok()).map_or(1, |all| all.len().max(1));
            let left = TALL.min(room.y) - ui.min_rect().height() - 54.0;
            let left = left.max(LINE * 3.0);
            // What went wrong can take more than a line.
            let why = self.found.as_ref().and_then(|found| found.as_ref().err());
            let why = why.map(|why| set.text(why, Theme::text(Face::Text, TEXT_META, theme.muted), width).size().y);
            let tall = (lines as f32 * LINE).min(left).max(why.unwrap_or_default());
            let list = ui.allocate_response(vec2(width, tall), Sense::hover()).rect;
            ui.scope_builder(UiBuilder::new().max_rect(list), |ui| self.list(ui, view, orders));
            if let Some(problem) = &self.problem {
                let text = set.text(problem, Theme::text(Face::Text, TEXT_META, theme.danger), width);
                say(ui, text, problem);
            }
            let foot = ui.allocate_response(vec2(width, 46.0), Sense::hover()).rect;
            let look = if self.running.is_some() { Look::Drawn } else { Look::Bare };
            end(ui, set, foot.right_bottom(), set.words.say(CLOSE), look).1
        });
        self.running.is_some() || !(shown.inner || shown.should_close())
    }

    fn head(&self, ui: &mut Ui, view: &View, width: f32) {
        let (set, theme) = (view.set, view.set.theme);
        let project = view.store.project(self.project).map_or("", |project| &project.name);
        let title = set.words.fill(TITLE, project);
        say(ui, set.text(&title, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), width), &title);
        let intro = set.words.say(INTRO);
        say(ui, set.text(intro, Theme::text(Face::Text, TEXT_META, theme.muted), width), intro);
        ui.add_space(6.0);
    }

    fn list(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let all = match &self.found {
            None => return alone(ui, set, words.say(LOOKING)),
            Some(Err(reason)) => return alone(ui, set, reason),
            Some(Ok(all)) if all.is_empty() => return alone(ui, set, words.say(EMPTY)),
            Some(Ok(all)) => all,
        };
        let is_mixed = all.iter().any(|one| one.provider_id != all[0].provider_id);
        let (mut chosen, mut held) = (None, self.held);
        ScrollArea::vertical().auto_shrink(false).show_rows(ui, LINE, all.len(), |ui, seen| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for one in &all[seen] {
                let row = Row { one, is_mixed, running: self.running.as_deref() };
                chosen = row.show(ui, view, &mut held).map(|account| (one, account)).or(chosen);
            }
        });
        self.held = held;
        if let Some((one, account_id)) = chosen {
            let session_id = one.session_id.clone();
            orders.push(run(RunParams { project_id: self.project, account_id, session_id }));
            (self.running, self.problem) = (Some(one.file.clone()), None);
        }
    }
}

/// One session, and what the dialog knows that it needs.
struct Row<'a> {
    one: &'a Importable,
    /// The agents are not all the same, so each line names its own.
    is_mixed: bool,
    running: Option<&'a str>,
}

impl Row<'_> {
    /// Gives the account it is to go on with, once a person chose it.
    fn show(&self, ui: &mut Ui, view: &View, held: &mut bool) -> Option<AccountId> {
        let (set, words, theme, one) = (view.set, view.set.words, view.set.theme, self.one);
        let place = ui.allocate_response(vec2(ui.available_width(), LINE), Sense::hover()).rect;
        let accounts = if one.account_ids.is_empty() { vec![one.account_id] } else { one.account_ids.clone() };
        let label = |id: AccountId| {
            let account = view.store.accounts.iter().find(|account| account.id == id);
            account.map_or_else(|| id.to_string(), |account| words.account(&account.label).into())
        };
        let is_many = accounts.len() > 1;
        let name = if is_many { words.fill(CHOOSE, &one.title) } else { one.title.clone() };
        let id = Id::unique(("import", &one.file));
        let free = one.thread_id.is_none() && self.running.is_none();
        let mut chosen = None;
        if free {
            let pressed = press(ui, id, place, &name, Look::Bare, theme).on_hover_text(&one.file);
            if !std::mem::replace(held, true) {
                pressed.request_focus();
            }
            // The arrows go to a line that is drawn: the ones beside it are.
            if pressed.gained_focus() {
                ui.scroll_to_rect(place.expand2(vec2(0.0, LINE)), None);
            }
            if is_many {
                menu::under(&pressed, |ui| {
                    chosen = accounts.iter().find(|id| menu::choice(ui, set, false, &label(**id), None)).copied();
                    if chosen.is_some() {
                        ui.close();
                    }
                });
            } else if pressed.clicked() {
                chosen = Some(accounts[0]);
            }
        } else {
            let said = ui.interact(place, id, Sense::hover()).on_hover_text(&one.file);
            said.widget_info(|| WidgetInfo::labeled(Role::Button, false, &name));
        }
        let hint = match one.thread_id {
            _ if self.running == Some(&one.file) => words.say(IMPORTING).into(),
            Some(_) => words.say(IMPORTED).into(),
            None => words.ago(one.updated_at),
        };
        let account = if is_many { words.fill(ACCOUNTS, accounts.len()) } else { label(accounts[0]) };
        // The title comes first in a dialog that is narrow.
        let is_narrow = place.width() < 420.0;
        let agent = (self.is_mixed && !is_narrow).then(|| view.store.agent(&one.provider_id).to_string());
        let most = if is_narrow { place.width() * 0.3 } else { f32::INFINITY };
        let mut right = place.right() - PAD;
        for text in [Some(hint), Some(account), agent].into_iter().flatten() {
            let text = set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), most);
            right -= text.size().x;
            ui.painter().galley(pos2(right, place.center().y - text.size().y / 2.0), text, theme.muted);
            right -= PAD;
        }
        let ink = if one.thread_id.is_some() { theme.muted } else { theme.foreground };
        let title = set.line(&one.title, Theme::text(Face::Text, TEXT_BODY, ink), f32::INFINITY);
        let line = Rect::from_min_max(pos2(place.left() + PAD, place.top()), pos2(right, place.bottom()));
        cut::line(ui, title, line);
        chosen
    }
}

/// A text of its own, which is heard too.
fn say(ui: &mut Ui, galley: std::sync::Arc<egui::Galley>, text: &str) {
    let place = ui.allocate_response(galley.size(), Sense::hover());
    place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    ui.painter().galley(place.rect.min, galley, egui::Color32::PLACEHOLDER);
}

/// What stands where the lines would.
fn alone(ui: &mut Ui, set: &Setter, text: &str) {
    let galley = set.text(text, Theme::text(Face::Text, TEXT_META, set.theme.muted), ui.available_width());
    ui.add_space(((LINE - galley.size().y) / 2.0).max(0.0));
    ui.vertical_centered(|ui| say(ui, galley, text));
}
