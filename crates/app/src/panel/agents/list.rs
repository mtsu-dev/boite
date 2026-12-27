//! The list of the subagents and of the workflows: those at work, then those that ended, then the agents that run inside
//! the one of the conversation.

use super::{Agents, RUN, WAKE, run::control, said};
use crate::{
    app::{Order, Shown, View},
    desk::sure::Sure,
    order::{self, State},
    panel::{
        Wish,
        page::{Mark, Row, Rows},
    },
    row,
    sheet::{Act, Sign},
    team::{self, STOP_ONE},
    texts::{AT_WORK, NO_LONGER, PAUSE, RESULT, RESUME, RETRY, STOP, Text},
    theme::icon,
    words::Words,
};
use api::{
    ThreadId, Time,
    messages::NativeStatus,
    team::{Child, Native, NativeSource, Need},
    threads::{BackgroundWait, Interruption, Thread},
    turns::Turn,
    workflows::{Action, Run, RunStatus, StepStatus},
};

const ANSWER_IN: Text = Text("Open {} to answer", "Ouvrir {} pour répondre");
const NONE_YET: Text = Text(
    "No subagents yet. The agent can hand parts of a task to subagents or run a workflow, a plan of steps: ask it to split the work. Each subagent and each run appears here: open one to follow it.",
    "Aucun sous-agent pour l'instant. L'agent peut confier une partie de la tâche à des sous-agents ou lancer un workflow, un plan d'étapes\u{a0}: demandez-lui de répartir le travail. Chaque sous-agent et chaque exécution s'affichent ici\u{a0}: ouvrez-les pour les suivre.",
);
pub const MAY_START: Text = Text(
    "The agent can hand parts of a task to other agents. Each one works in its own conversation and reports back here. Workflow runs are not affected by this switch.",
    "L'agent peut confier des parties d'une tâche à d'autres agents. Chacun travaille dans sa propre conversation et rend compte ici. Ce réglage ne touche pas les workflows.",
);
const NO_MATCH: Text =
    Text("No subagent or run matches the filter.", "Aucun sous-agent ni aucune exécution ne correspond au filtre.");
pub const PAUSED_ONES: Text = Text("{} paused", "{} en pause");
const LOSES_RUN: Text = Text(
    "Running steps are stopped and the rest never starts. Finished steps keep their results.",
    "Les étapes en cours s'arrêtent et les suivantes ne démarrent pas. Les étapes finies gardent leurs résultats.",
);
pub const FAILING: Text = Text("Failing", "En échec");
const OF_PROVIDER: Text = Text("Started by the provider", "Lancés par le fournisseur");
const NO_RESULT: Text = Text("No result reported yet.", "Aucun résultat reçu.");
const OF_COMMAND: Text = Text("Started from a command", "Lancés depuis une commande");
const IN_OUTPUT: Text = Text(
    "Progress and results are in the command output.",
    "La progression et le résultat sont dans la sortie de la commande.",
);
const UNKNOWN: Text = Text("Status unknown", "État inconnu");
pub const MODEL_NUMBER: Text = Text("Model {}", "Modèle {}");
const WAKES: Text = Text(
    "Ask this subagent to check how its background work ended and finish its task",
    "Demander à ce sous-agent de vérifier comment son travail en arrière-plan s'est terminé et de finir sa tâche",
);
const SAYS_WAKE: Text = Text(
    "Your background work ({what}) ended without waking you: {}. Check how it ended, then finish your task.",
    "Ton travail en arrière-plan ({what}) s'est arrêté sans te réveiller\u{a0}: {}. Vérifie comment il s'est terminé, puis finis ta tâche.",
);
const CUT_SHORT: Text =
    Text("{what} ended without reporting back: {}", "{what} s'est terminé sans rendre de résultat\u{a0}: {}");
const RUN_LINE: Text = Text("{steps} · started {}", "{steps} · lancé {}");
const RUN_TIP: Text = Text("{name} · started {} · ID {id}", "{name} · lancé le {} · ID {id}");
const ONE_DONE: Text = Text("{done} of {total} done", "{done} sur {total} faite");
const MANY_DONE: Text = Text("{done} of {total} done", "{done} sur {total} faites");
const RUNS_ON: Text = Text("Runs on {}", "Tourne sur {}");
const AWAY: Text = Text(
    "{} is not connected here. Connect it in Settings, Machines and updates to open this subagent.",
    "{} n'est pas connectée ici. Connectez-la dans Réglages, Machines et mises à jour pour ouvrir ce sous-agent.",
);

/// Why the work of a subagent ended without waking it.
const fn why(reason: Interruption) -> Text {
    match reason {
        Interruption::Error => Text("the task failed", "la tâche a échoué"),
        Interruption::Cancelled => Text("the task was cancelled", "la tâche a été annulée"),
        Interruption::NoLongerReported => Text("its process ended", "son processus s'est arrêté"),
        Interruption::SessionEnded => Text("the agent was stopped", "l'agent a été arrêté"),
        Interruption::CoreRestarted => Text("Boite or the PC restarted", "Boite ou le PC a redémarré"),
    }
}

/// What a subagent is told for it to go on after such an end.
pub fn wakes(words: &Words, what: &str, reason: Interruption) -> String {
    words.fill(SAYS_WAKE, words.say(why(reason))).replace("{what}", what)
}

/// One subagent as it is in the list, or what is known here of one on another machine.
type One<'a> = (&'a Thread, &'a Child, order::Row);

/// Those whose title holds what is sought.
pub struct Listing<'a> {
    root: Option<ThreadId>,
    here: Option<ThreadId>,
    words: &'static Words,
    busy: Vec<One<'a>>,
    /// The last one that ended first.
    over: Vec<One<'a>>,
    live: Vec<&'a Run>,
    ended: Vec<&'a Run>,
    is_filtered: bool,
}

pub fn is_live(run: &Run) -> bool {
    matches!(run.status, RunStatus::Running | RunStatus::Paused)
}

impl<'a> Listing<'a> {
    pub fn of(
        view: &View<'a>,
        root: Option<ThreadId>,
        children: &'a [(Thread, Child)],
        runs: &'a [Run],
        sought: &str,
    ) -> Self {
        let sought = sought.to_lowercase();
        let is_sought = |title: &str| sought.is_empty() || title.to_lowercase().contains(&sought);
        let known = children.iter().map(|(thread, child)| {
            let thread = view.store.thread(thread.id).unwrap_or(thread);
            (thread, child, order::Row::one(view.store, thread))
        });
        let known = known.filter(|(thread, ..)| is_sought(&thread.title));
        let (busy, mut over): (Vec<_>, Vec<_>) =
            known.partition(|(.., row)| row.state.is_busy() || row.state == State::Waits);
        over.sort_by_key(|(thread, child, _)| std::cmp::Reverse(ended(thread, child).0));
        let (live, ended) = runs.iter().filter(|run| is_sought(&run.name)).partition(|run| is_live(run));
        let (here, words) = (view.shown.thread(), view.set.words);
        Self { root, here, words, busy, over, live, ended, is_filtered: !sought.is_empty() }
    }

    pub fn count(&self, state: team::State) -> usize {
        let runs = |status| self.live.iter().chain(&self.ended).filter(|run| run.status == status).count();
        let over = |is: fn(&State) -> bool| self.over.iter().filter(|(.., row)| is(&row.state)).count();
        let waits = self.busy.iter().filter(|(.., row)| row.state == State::Waits).count();
        match state {
            team::State::Works => self.busy.len() - waits + runs(RunStatus::Running),
            team::State::Waits => waits,
            team::State::Failed => over(|state| *state == State::Failed) + runs(RunStatus::Failed),
            team::State::Stopped => over(|state| *state == State::Stopped) + runs(RunStatus::Stopped),
            team::State::Done => over(|state| !matches!(state, State::Failed | State::Stopped)) + runs(RunStatus::Done),
        }
    }

    pub fn paused(&self) -> usize {
        self.live.iter().filter(|run| run.status == RunStatus::Paused).count()
    }

    /// Asks before it stops all of them, when there are any.
    pub fn stop(&self) -> Option<Order> {
        let busy: Vec<_> = self.busy.iter().map(|(thread, ..)| (thread.id, &*thread.title)).collect();
        (!busy.is_empty()).then(|| team::stop(self.words, self.root?, &busy, true).into())?
    }

    pub fn show(self, rows: &mut Rows, view: &View, all: &Agents) {
        let words = self.words;
        if let Some(refused) = all.refused.as_ref().filter(|_| !all.settings.is_open) {
            rows.words(refused, view.set.theme.danger);
        }
        let (busy, over) = (self.busy.len() + self.live.len(), self.over.len() + self.ended.len());
        if busy + over == 0 && all.natives.is_empty() {
            let is_on = all.config.as_ref().is_none_or(|config| config.enabled);
            let none = if self.is_filtered {
                NO_MATCH
            } else if is_on {
                NONE_YET
            } else {
                MAY_START
            };
            return rows.blank(words.say(none));
        }
        for (name, count, runs, members) in
            [(AT_WORK, busy, self.live, self.busy), (NO_LONGER, over, self.ended, self.over)]
        {
            if count > 0 && rows.section(words.say(name), count) {
                for thread in self.here.iter().flat_map(|here| runs.iter().map(move |run| (*here, *run))) {
                    rows.row(workflow(view, thread));
                }
                for (thread, child, row) in &members {
                    let stop = self.root.map(|root| team::stop(words, root, &[(thread.id, &thread.title)], false));
                    member(rows, view, (thread, child, row), all, stop);
                }
            }
        }
        if !self.is_filtered {
            let is_process = |native: &&Native| native.source == Some(NativeSource::Process);
            let (commands, inside): (Vec<_>, Vec<_>) = all.natives.iter().partition(is_process);
            natives(rows, view, (OF_PROVIDER, NO_RESULT), &inside);
            natives(rows, view, (OF_COMMAND, IN_OUTPUT), &commands);
        }
    }
}

/// When the last thing a subagent did ended.
fn ended(thread: &Thread, child: &Child) -> Time {
    if let Some(BackgroundWait::Interrupted { at, .. }) = &thread.background_wait {
        return *at;
    }
    let turn = child.last_turn.as_ref();
    turn.and_then(|turn| turn.finished_at.or(turn.started_at)).unwrap_or(thread.created_at)
}

/// What a button does and to whom: there is one on each row.
pub fn named(words: &Words, does: Text, title: &str) -> String {
    format!("{}: {title}", words.say(does))
}

/// How long it is from one moment to another.
pub fn span(words: &Words, from: Time, to: Time) -> String {
    words.lasted((to.0 - from.0).max(0) as f32 / 1000.0)
}

/// How long a turn took and what it used.
fn took(view: &View, turn: &Turn) -> String {
    let words = view.set.words;
    let time = turn.started_at.zip(turn.finished_at).map(|(from, to)| span(words, from, to));
    let used = turn
        .usage
        .as_ref()
        .map(|usage| words.fill(said::TOKENS, words.short(usage.input_tokens + usage.output_tokens)));
    [time, used].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn member(
    rows: &mut Rows,
    view: &View,
    (thread, child, row): (&Thread, &Child, &order::Row),
    all: &Agents,
    stop: Option<Order>,
) {
    let (words, theme) = (view.set.words, view.set.theme);
    let need = child.needs_input.first().map(|need| match need {
        Need::Question { text, .. } => text.clone(),
        Need::Permission { tool_name, description, .. } => description.as_ref().unwrap_or(tool_name).clone(),
    });
    let there = child.machine.as_ref().map(|machine| machine.name.as_str());
    let runs = [Some(row::model(view.store, thread)), thread.effort.as_deref()];
    let stands = words.state(row.state).filter(|_| row.since.is_none()).map(str::to_string);
    let worked = child.last_turn.as_ref().map(|turn| took(view, turn)).filter(|took| !took.is_empty());
    let end = [stands, worked].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let on = there.map(|name| words.fill(RUNS_ON, name));
    let task: String = child.task.chars().take(600).collect();
    // It opens where it works, which this window does not show.
    let open = there.is_none().then_some(Order::Show(Shown::Thread(thread.id)));
    rows.row(Row {
        mark: Some(Mark::Sign(Sign::Agent(thread.provider_id.clone(), view.store.agent(&thread.provider_id).into()))),
        title: thread.title.clone(),
        under: runs.into_iter().flatten().chain(on.as_deref()).collect::<Vec<_>>().join(", "),
        end,
        ink: matches!(row.state, State::Failed | State::Waits).then(|| crate::state::color(theme, row.state)),
        state: Some(row.state),
        since: row.since,
        order: open.clone(),
        tools: (row.state.is_busy() || row.state == State::Waits)
            .then_some(stop)
            .flatten()
            .map(|stop| (icon::SQUARE, named(words, STOP, &thread.title), Act::Does(stop)))
            .into_iter()
            .collect(),
        tip: there.map_or(task, |name| words.fill(AWAY, name)),
        ..Row::default()
    });
    if let Some(need) = need {
        rows.row(Row {
            mark: Some(Mark::Sign(Sign::State(State::Waits))),
            title: need,
            order: open,
            tip: words.fill(ANSWER_IN, &thread.title),
            ..Row::default()
        });
    }
    if let Some(BackgroundWait::Interrupted { r#for, reason, .. }) = &thread.background_wait {
        let cut = words.fill(CUT_SHORT, words.say(why(*reason))).replace("{what}", r#for);
        let is_woken = all.woken.contains(&thread.id);
        rows.row(Row {
            key: format!("{WAKE}{}", thread.id),
            mark: Some(Mark::Icon(icon::AGAIN, if is_woken { theme.faint } else { theme.muted })),
            title: words.say(RESUME).into(),
            tip: format!("{}\n{cut}", words.say(WAKES)),
            after: cut,
            order: (!is_woken).then(|| Order::Panel(Wish::Flip(format!("{WAKE}{}", thread.id)))),
            quiet: is_woken,
            ..Row::default()
        });
    }
    let error = child.last_turn.as_ref().and_then(|turn| turn.error.as_ref()).filter(|_| row.state == State::Failed);
    if let Some(error) = error {
        rows.quote(&format!("why {}", thread.id), words.say(FAILING), &words.kept(error));
    } else if let (Some(result), Some(of)) = (&child.result, child.result_ref) {
        let key = of.turn_id.to_string();
        let whole = all.whole.get(&key).filter(|whole| !whole.is_empty()).unwrap_or(result);
        rows.quote(&key, words.say(RESULT), whole);
    }
}

/// Those that no conversation of Boite is of: each opens on what it was asked and what it gave.
fn natives(rows: &mut Rows, view: &View, (name, none): (Text, Text), all: &[&Native]) {
    let (words, theme) = (view.set.words, view.set.theme);
    if all.is_empty() || !rows.section(words.say(name), all.len()) {
        return;
    }
    for (nth, native) in all.iter().enumerate() {
        let (told, key) = (&native.told, format!("native {}", native.told.id));
        let is_open = rows.is_flipped(&key);
        let title = told.name.clone().or_else(|| told.task.clone());
        let runs: Vec<_> = [told.model.as_deref(), native.effort.as_deref()].into_iter().flatten().collect();
        let (state, said) = match told.status {
            NativeStatus::Running => (State::Works, None),
            NativeStatus::Done => (State::Rests, words.state(State::New)),
            NativeStatus::Error => (State::Failed, words.state(State::Failed)),
            NativeStatus::Stopped => (State::Stopped, words.state(State::Stopped)),
            NativeStatus::Unknown => (State::Rests, Some(words.say(UNKNOWN))),
        };
        let time = native.finished_at.map(|to| span(words, native.started_at, to));
        rows.row(Row {
            key: key.clone(),
            heads: Some(is_open),
            mark: Some(Mark::Icon(icon::BOT, theme.muted)),
            title: title.unwrap_or_else(|| words.fill(MODEL_NUMBER, nth + 1)),
            under: runs.join(", "),
            end: [said.map(str::to_string), time].into_iter().flatten().collect::<Vec<_>>().join(", "),
            ink: (state == State::Failed).then_some(theme.danger),
            state: Some(state),
            since: (state == State::Works).then_some(native.started_at),
            order: Some(Order::Panel(Wish::Flip(key.clone()))),
            ..Row::default()
        });
        if is_open {
            told.task.iter().for_each(|task| rows.none(task));
            match &told.result {
                Some(result) => rows.quote(&format!("{key} gave"), words.say(RESULT), result),
                None => rows.none(words.say(none)),
            }
        }
    }
}

/// Asks before a workflow stops, with what is lost.
pub fn stop(words: &Words, thread: ThreadId, run: &Run) -> Order {
    let order = control(thread, run, Action::Stop, None);
    let sure = Sure::stop(words.fill(STOP_ONE, &run.name), words.say(LOSES_RUN).into(), order);
    Order::Sure(Box::new(sure))
}

/// What a person does to all of a workflow from its row.
fn tools(words: &Words, thread: ThreadId, run: &Run) -> Vec<(char, String, Act)> {
    let does = |mark, name, order| (mark, named(words, name, &run.name), Act::Does(order));
    let control = |mark, name, action| does(mark, name, control(thread, run, action, None));
    let mut tools = match run.status {
        RunStatus::Running => vec![control(icon::PAUSE, PAUSE, Action::Pause)],
        RunStatus::Paused => vec![control(icon::PLAY, RESUME, Action::Resume)],
        RunStatus::Failed | RunStatus::Stopped if said::can_retry(run) => {
            vec![control(icon::AGAIN, RETRY, Action::Retry)]
        }
        RunStatus::Failed | RunStatus::Stopped | RunStatus::Done => vec![],
    };
    if is_live(run) {
        tools.push(does(icon::SQUARE, STOP, stop(words, thread, run)));
    }
    tools
}

/// One run: how far it is, since when, and what a person does to it.
fn workflow(view: &View, (thread, run): (ThreadId, &Run)) -> Row {
    let (words, theme) = (view.set.words, view.set.theme);
    let started = words.clock(run.created_at);
    let state = match run.status {
        RunStatus::Running => State::Works,
        RunStatus::Paused => State::Queued,
        RunStatus::Done => State::Rests,
        RunStatus::Failed => State::Failed,
        RunStatus::Stopped => State::Stopped,
    };
    Row {
        key: format!("run {}", run.id),
        mark: Some(Mark::Icon(icon::CREW, theme.muted)),
        title: run.name.clone(),
        under: words.fill(RUN_LINE, started).replace("{steps}", &progress(words, run)),
        end: run.finished_at.map(|to| span(words, run.created_at, to)).unwrap_or_default(),
        ink: (state == State::Failed).then_some(theme.danger),
        state: Some(state),
        order: Some(Order::Panel(Wish::Flip(format!("{RUN}{}", run.id)))),
        tools: tools(words, thread, run),
        tip: words
            .fill(RUN_TIP, words.moment(run.created_at))
            .replace("{name}", &run.name)
            .replace("{id}", &run.id.to_string()),
        ..Row::default()
    }
}

/// How many of its steps ended.
pub fn progress(words: &Words, run: &Run) -> String {
    let done = run.nodes.iter().filter(|node| matches!(node.status, StepStatus::Done | StepStatus::Skipped)).count();
    let text = if done <= 1 { ONE_DONE } else { MANY_DONE };
    words.say(text).replace("{done}", &done.to_string()).replace("{total}", &run.nodes.len().to_string())
}
