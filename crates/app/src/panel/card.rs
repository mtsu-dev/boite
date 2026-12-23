//! What a mochi is: what it runs on and since when, its routines, and the first notes of its memory.

use super::{
    Asks, Pane,
    page::{Mark, Page, Row, Rows},
};
use crate::{
    app::{Order, View},
    choices,
    mochis::{Here, What, runs, sheet::routines},
    sheet::{Act, Sign},
    texts::Text,
    theme::icon,
    times::local,
};
use api::{
    MochiId,
    mochis::{Brain, GetBrain, PassStatus, Who},
    routines::{Remove, Routine, RoutineParams},
};
use egui::Ui;

const SINCE: Text = Text("Since {}", "Depuis le {}");
const PAUSED: Text = Text(
    "No routine or event wakes it. Your messages still run.",
    "Aucune routine ni aucun événement ne le réveille. Vos messages passent toujours.",
);
const ROUTINES: Text = Text("Routines", "Routines");
const MEMORY: Text = Text("Memory", "Mémoire");
const EMPTY: Text = Text("Nothing noted yet.", "Rien de noté pour l'instant.");
const WRITE: Text = Text("Write a note", "Écrire une note");
const FAILED: Text = Text("Memory update failed", "Échec de la mise à jour de la mémoire");
const REMOVE: Text = Text("Remove", "Supprimer");
/// How many notes show.
const NOTES: usize = 3;

#[derive(Default)]
pub struct Card {
    page: Page,
    revision: u64,
    brain: Option<Brain>,
    problem: Option<String>,
}

impl Pane for Card {
    fn ask(&mut self, asks: &Asks) {
        let Some(here) = Here::of(asks.store, asks.thread) else { return };
        let who = Who { agent_id: Some(here.profile.id), thread_id: None };
        asks.ask::<Self, GetBrain>(who, |pane, brain, _| {
            match brain {
                Ok(brain) => (pane.brain, pane.problem) = (Some(brain), None),
                Err(problem) => pane.problem = Some(problem),
            }
            pane.revision += 1;
        });
    }

    fn flip(&mut self, key: &str, _: &Asks) {
        self.page.flip(key);
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(here) = view.mochi() else { return };
        let brain = self.brain.as_ref().ok_or(self.problem.as_ref());
        self.page.show(ui, view, self.revision, orders, |rows| {
            identity(rows, view, &here);
            planned(rows, view, &here);
            memory(rows, view, &here, brain);
        });
    }
}

fn identity(rows: &mut Rows, view: &View, here: &Here) {
    let (words, theme, own) = (view.set.words, view.set.theme, &here.profile.own);
    let chosen = runs::choice(&own.selection);
    let agent = view.store.agent(&own.selection.provider_id);
    let settings = || Some(Order::Mochi(Some(What::Settings(here.profile.id))));
    if !own.domain.is_empty() {
        let (title, tip) = (own.domain.clone(), own.domain.clone());
        rows.row(Row {
            mark: Some(Mark::Icon(icon::BOT, theme.muted)),
            title,
            tip,
            order: settings(),
            ..Row::default()
        });
    }
    rows.row(Row {
        mark: Some(Mark::Sign(Sign::Agent(own.selection.provider_id.clone(), agent.into()))),
        title: choices::model(view.store, &chosen).map_or(agent, |model| &model.name).into(),
        end: own.selection.effort.as_ref().map(|effort| choices::effort(view, effort)).unwrap_or_default(),
        order: settings(),
        ..Row::default()
    });
    rows.row(Row {
        mark: Some(Mark::Icon(icon::CLOCK, theme.muted)),
        title: words.fill(SINCE, words.date(local(here.profile.created_at))),
        ..Row::default()
    });
}

fn planned(rows: &mut Rows, view: &View, here: &Here) {
    let (words, theme, id) = (view.set.words, view.set.theme, here.profile.id);
    let own: Vec<_> = here.known.routines.iter().filter(|one| one.agent_id == id).collect();
    if !rows.section(words.say(ROUTINES), own.len()) {
        return;
    }
    if !here.is_up() {
        rows.none(words.say(PAUSED));
    } else if own.is_empty() {
        rows.none(words.say(routines::NONE));
    }
    own.into_iter().for_each(|routine| rows.row(plan(view, id, routine)));
    rows.row(Row {
        mark: Some(Mark::Icon(icon::PLUS, theme.muted)),
        title: words.say(routines::ADD).into(),
        order: Some(Order::Mochi(Some(What::Routine(id, None)))),
        quiet: true,
        ..Row::default()
    });
}

fn plan(view: &View, id: MochiId, routine: &Routine) -> Row {
    let (words, theme) = (view.set.words, view.set.theme);
    let mut tools: Vec<_> = routines::acts(words, routine)
        .into_iter()
        .map(|(mark, name, order)| (mark, name.to_string(), Act::Does(order)))
        .collect();
    let edit = Order::Mochi(Some(What::Routine(id, Some(routine.id))));
    let remove = Order::tell::<Remove>(RoutineParams { routine_id: routine.id, thread_id: None });
    tools.push((icon::PENCIL, words.say(routines::EDIT).into(), Act::Does(edit)));
    // It asks once more, as a menu does.
    tools.push((icon::TRASH, words.say(REMOVE).into(), Act::Offers(vec![(icon::TRASH, words.say(REMOVE), remove)])));
    Row {
        mark: Some(Mark::Icon(icon::CLOCK, if routine.enabled { theme.accent_text } else { theme.faint })),
        title: routines::title(words, routine).into(),
        under: routines::last(words, routine).unwrap_or_else(|| routines::describe(words, &routine.schedule)),
        end: routines::stands(words, routine),
        tools,
        tip: format!("{}\n{}", routines::describe(words, &routine.schedule), routine.prompt),
        quiet: !routine.enabled,
        ..Row::default()
    }
}

fn memory(rows: &mut Rows, view: &View, here: &Here, brain: Result<&Brain, Option<&String>>) {
    let (words, theme) = (view.set.words, view.set.theme);
    let notes: Vec<_> = brain.iter().flat_map(|brain| notes(&brain.memory)).collect();
    if !rows.section(words.say(MEMORY), notes.len()) {
        return;
    }
    if let Err(problem) = brain {
        return rows.missing(problem);
    }
    let pass = here.status.and_then(|status| status.memory.as_ref());
    if let Some(pass) = pass.filter(|pass| pass.status == PassStatus::Error) {
        rows.words(pass.summary.as_deref().unwrap_or(words.say(FAILED)), theme.danger);
    }
    if notes.is_empty() {
        rows.none(words.say(EMPTY));
    }
    for note in notes.iter().take(NOTES) {
        let (title, tip) = (note.to_string(), note.to_string());
        rows.row(Row { mark: Some(Mark::Icon(icon::CIRCLE, theme.faint)), title, tip, ..Row::default() });
    }
    let name = if notes.is_empty() { WRITE } else { routines::EDIT };
    rows.row(Row {
        mark: Some(Mark::Icon(icon::PENCIL, theme.muted)),
        title: words.say(name).into(),
        order: Some(Order::Mochi(Some(What::Brain(here.profile.id)))),
        quiet: true,
        ..Row::default()
    });
}

/// The lines of a memory that say something, without their marks.
fn notes(memory: &str) -> impl Iterator<Item = &str> {
    let lines = memory.lines().map(str::trim).filter(|line| !line.is_empty() && !line.starts_with('#'));
    lines.map(|line| line.trim_start_matches(['-', '*', ' ']))
}
