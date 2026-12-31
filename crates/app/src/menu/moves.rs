//! A conversation that goes to another project. The person says first what becomes of what its agents left running, and
//! that a turn at work is waited for.

use crate::{
    app::Order,
    folders::{end, end_id, ends, room},
    sheet::{Look, Setter},
    store::{News, Store},
    texts::{CANCEL, MOVE_LATER, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
    words::Words,
};
use api::{
    ProjectId, ThreadId,
    moves::{Move, MoveParams},
    projects::{Add, AddParams},
    threads::{BackgroundKind, Thread, ThreadStatus},
};
use egui::{Frame, Id, Margin, Modal, Role, Sense, Ui, WidgetInfo, vec2};

const STOP_FIRST: Text = Text(
    "A subagent is working; stop it before moving this conversation",
    "Un sous-agent travaille\u{a0}; arrêtez-le avant de déplacer cette conversation",
);
const RUNNING: Text = Text("Move when this turn ends", "Déplacer à la fin de ce tour");
const RUNNING_BODY: Text = Text(
    "The agent is working in {folder}. The conversation moves to {project} when the current turn ends.",
    "L'agent travaille dans {folder}. La conversation passe dans {project} quand le tour en cours se termine.",
);
const RUNNING_WORK: Text = Text(
    "The agent is working in {folder}. The conversation moves to {project} when the current turn ends. Something it started keeps running in the background: stop it then, or keep it running there until the agent starts its next turn in {project}.",
    "L'agent travaille dans {folder}. La conversation passe dans {project} quand le tour en cours se termine. Quelque chose qu'il a lancé tourne encore en arrière-plan\u{a0}: arrêtez-le à ce moment-là, ou laissez-le tourner là-bas jusqu'à ce que l'agent commence son prochain tour dans {project}.",
);
const MONITORS: Text = Text("Monitors still running", "Des moniteurs tournent encore");
const WORK: Text = Text("Work still running in the background", "Du travail tourne encore en arrière-plan");
const WORK_BODY: Text = Text(
    "The agent still runs something in {folder}. Stop it now, or keep it running there until the agent starts its next turn in {project}.",
    "L'agent fait encore tourner quelque chose dans {folder}. Arrêtez-le maintenant, ou laissez-le tourner là-bas jusqu'à ce que l'agent commence son prochain tour dans {project}.",
);
const STOP_MONITORS: Text = Text("Stop monitors", "Arrêter les moniteurs");
const STOP_WORK: Text = Text("Stop it", "L'arrêter");
const KEEP: Text = Text("Keep them", "Les garder");
const WIDE: f32 = 440.0;

/// Where it goes: to a project, or to the one that is made of its own folder, by its path and its name.
#[derive(Clone, Debug)]
pub enum To {
    Project(ProjectId),
    Folder(String, Option<String>),
}

impl To {
    /// Has the core take it there. `stops` says whether what its agents left running ends with that.
    fn order(self, thread_id: ThreadId, stop_background: Option<bool>) -> Order {
        match self {
            Self::Project(project_id) => Order::tell::<Move>(MoveParams { thread_id, project_id, stop_background }),
            Self::Folder(path, name) => Order::ask::<Add>(AddParams { path, name }, move |made| {
                let to = Self::Project(made.id);
                News::Then(to.order(thread_id, stop_background).into())
            }),
        }
    }
}

/// What the person is asked before it goes.
pub struct Leaving {
    thread: ThreadId,
    to: To,
    title: Text,
    body: String,
    /// What does it, with what it says of the work left running.
    ways: Vec<(Text, Option<bool>)>,
}

impl Leaving {
    /// What is to be asked, or the order when nothing is.
    pub fn of(store: &Store, words: &Words, id: ThreadId, to: To) -> Result<Self, Order> {
        let Some(thread) = store.thread(id) else { return Err(to.order(id, None)) };
        let works = |thread: &Thread| !matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
        let crew = || store.threads.iter().filter(|other| other.id != id && store.root(other.id) == id);
        if crew().any(works) {
            return Err(Order::Say(STOP_FIRST));
        }
        let left = crew().chain([thread]).filter_map(|thread| thread.background_work.as_ref());
        let kinds: Vec<_> = left.flat_map(|work| &work.kinds).collect();
        let only_monitors = kinds.iter().all(|kind| **kind == BackgroundKind::Monitor);
        let stop = if only_monitors { STOP_MONITORS } else { STOP_WORK };
        let answers = vec![(stop, Some(true)), (KEEP, Some(false))];
        let (title, body, ways) = match (works(thread), kinds.is_empty()) {
            (false, true) => return Err(to.order(id, None)),
            (true, true) => (RUNNING, RUNNING_BODY, vec![(MOVE_LATER, None)]),
            (true, false) => (RUNNING, RUNNING_WORK, answers),
            (false, false) => (if only_monitors { MONITORS } else { WORK }, WORK_BODY, answers),
        };
        let name = match &to {
            To::Project(project) => store.project(*project).map(|project| project.name.clone()),
            To::Folder(path, name) => name.clone().or_else(|| Some(path.clone())),
        };
        let body = words.say(body).replace("{project}", &name.unwrap_or_default()).replace("{folder}", &thread.cwd);
        Ok(Self { thread: id, to, title, body, ways })
    }

    /// Draws it over the window. Says whether it stays.
    pub fn show(&self, ui: &Ui, set: &Setter, orders: &mut Vec<Order>) -> bool {
        let (theme, words) = (set.theme, set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.overlay());
        let shown = Modal::new(Id::unique("leaving")).frame(frame).show(ui.ctx(), |ui| {
            let wide = WIDE.min(room(ui.ctx()).x);
            ui.set_width(wide);
            ui.spacing_mut().item_spacing.y = 0.0;
            for (text, face, size, ink, after) in [
                (words.say(self.title), Face::Title, TEXT_BODY + 2.0, theme.foreground, 10.0),
                (&self.body, Face::Text, TEXT_META, theme.muted, 20.0),
            ] {
                let said = set.text(text, Theme::text(face, size, ink), wide);
                let place = ui.allocate_response(vec2(wide, said.size().y), Sense::hover());
                place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
                ui.painter().galley(place.rect.min, said, ink);
                ui.add_space(after);
            }
            let names: Vec<_> =
                self.ways.iter().map(|(does, _)| *does).chain([CANCEL]).map(|name| words.say(name)).collect();
            let (places, tall) = ends(set, &names, wide);
            let foot = ui.allocate_response(vec2(wide, tall), Sense::hover()).rect.right_bottom();
            let mut chosen = None;
            for (number, ((_, stops), at)) in self.ways.iter().zip(&places).enumerate() {
                let look = if number == 0 { Look::Primary } else { Look::Outline };
                let pressed = end(ui, set, foot + *at, names[number], look).1;
                chosen = chosen.or(pressed.then_some(*stops));
            }
            let stays = end(ui, set, foot + places[self.ways.len()], words.say(CANCEL), Look::Bare).1;
            // What was written in behind the question has the keyboard otherwise. A slip of it costs nothing.
            let ours: Vec<_> = names.iter().map(|name| end_id(name)).collect();
            ui.memory_mut(|memory| {
                if !memory.focused().is_some_and(|id| ours.contains(&id)) {
                    memory.request_focus(end_id(words.say(CANCEL)));
                }
            });
            (chosen, stays)
        });
        let (chosen, stays) = shown.inner;
        orders.extend(chosen.map(|stops| self.to.clone().order(self.thread, stops)));
        !(chosen.is_some() || stays || shown.should_close())
    }
}
