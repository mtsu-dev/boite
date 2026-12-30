//! The list of the subagents and of the workflows: those at work, then those that ended, then the agents that run inside
//! the one of the conversation.

use super::{
    Agents, RUN, WAKE,
    looks::{self, Drawn, Looks, Span},
    run::control,
    said::{self, Worked},
};
use crate::{
    app::{Order, Shown, View},
    crew::{self, Tone},
    desk::sure::Sure,
    order::{self, State},
    panel::{
        Wish,
        page::{Row, Rows},
    },
    sheet::{Act, Sign},
    team::{self, Doing, STOP_ONE},
    texts::{PAUSE, RESULT, RESUME, RETRY, STOP, Text},
    theme::icon,
    words::Words,
};
use api::{
    ThreadId, Time,
    context::ContextMode,
    messages::NativeStatus,
    team::{Child, Native, NativeSource, Need},
    threads::{BackgroundWait, Interruption, Thread},
    turns::TurnStatus,
    workflows::{Action, Run, RunStatus, StepStatus},
};
use egui::Color32;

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
const AT_WORK: Text = Text("{} at work", "{} au travail");
const PAUSED_ONES: Text = Text("{} paused", "{} en pause");
const ACTIVE: Text = Text("Active", "En cours");
const ENDED: Text = Text("Ended", "Plus en cours");
const WAITING: Text = Text("Waiting", "En attente");
const WAITS_ON: Text = Text("Waiting on {}", "Attend\u{a0}: {}");
const INTERRUPTED: Text = Text("Interrupted", "Interrompu");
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
const RUN_TIP: Text = Text("{name} · started {} · ID {id}", "{name} · lancé le {} · ID {id}");
const ONE_DONE: Text = Text("{done} of {total} done", "{done} sur {total} faite");
const MANY_DONE: Text = Text("{done} of {total} done", "{done} sur {total} faites");
const RUNS_ON: Text = Text("Runs on {}", "Tourne sur {}");
const AWAY: Text = Text(
    "{} is not connected here. Connect it in Settings, Machines and updates to open this subagent.",
    "{} n'est pas connectée ici. Connectez-la dans Réglages, Machines et mises à jour pour ouvrir ce sous-agent.",
);

/// What a subagent is told for it to go on after such an end.
pub fn wakes(words: &Words, what: &str, reason: Interruption) -> String {
    words.fill(SAYS_WAKE, words.say(team::why(reason))).replace("{what}", what)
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
    /// How the steps of the workflows stand: each is a subagent as well, and has its place in the workflow.
    steps: Vec<State>,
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
        let (busy, mut over): (Vec<_>, Vec<_>) = known.partition(|(.., row)| row.state.goes_on());
        over.sort_by_key(|(thread, child, _)| std::cmp::Reverse(ended(thread, child).0));
        let (live, ended) = runs.iter().filter(|run| is_sought(&run.name)).partition(|run| is_live(run));
        let (here, words) = (view.shown.thread(), view.set.words);
        let is_step = |thread: &&Thread| {
            root.is_some_and(|root| here == Some(root) && thread.parent_thread_id == Some(root))
                && !thread.archived
                && children.iter().all(|(known, _)| known.id != thread.id)
        };
        let steps = view.store.threads.iter().filter(is_step);
        let steps = steps.map(|thread| order::Row::of(thread, &[]).state).collect();
        Self { root, here, words, busy, over, live, ended, steps, is_filtered: !sought.is_empty() }
    }

    /// How many go on, the steps of the workflows with them: the row of the conversation counts the same.
    fn working(&self) -> usize {
        self.busy.len() + self.steps.iter().filter(|state| state.goes_on()).count()
    }

    /// How many there are of each kind, in words: those at work, then how the others ended.
    pub fn counts(&self) -> Vec<String> {
        let words = self.words;
        let ended = self.over.iter().map(|(thread, child, row)| Ending::of(thread, child, row.state));
        let runs = self.ended.iter().map(|run| match run.status {
            RunStatus::Failed => Ending::Failed,
            RunStatus::Stopped => Ending::Stopped,
            RunStatus::Running | RunStatus::Paused | RunStatus::Done => Ending::Done,
        });
        let (mut done, mut failed, mut stopped) = (0, 0, 0);
        for ending in ended.chain(runs) {
            *match ending {
                Ending::Done => &mut done,
                Ending::Failed => &mut failed,
                Ending::Stopped | Ending::Interrupted => &mut stopped,
            } += 1;
        }
        let paused = self.live.iter().filter(|run| run.status == RunStatus::Paused).count();
        let mut said: Vec<_> = [(AT_WORK, self.working()), (PAUSED_ONES, paused)]
            .into_iter()
            .filter(|(_, count)| *count > 0)
            .map(|(text, count)| words.fill(text, count))
            .collect();
        let ends = [(team::State::Done, done), (team::State::Failed, failed), (team::State::Stopped, stopped)];
        said.extend(ends.into_iter().filter(|(_, count)| *count > 0).map(|(state, count)| words.count(state, count)));
        said
    }

    /// Asks before it stops all of them, when there are any. Their workflows are held until they are resumed.
    pub fn stop(&self) -> Option<Order> {
        let busy: Vec<_> = self.busy.iter().map(|(thread, ..)| (thread.id, &*thread.title)).collect();
        let runs = self.live.iter().any(|run| run.status == RunStatus::Running);
        let root = self.root.filter(|_| runs || !busy.is_empty())?;
        Some(team::stop(self.words, root, &busy, true))
    }

    pub fn show(self, rows: &mut Rows, view: &View, all: &Agents) {
        let words = self.words;
        if let Some(refused) = all.refused.as_ref().filter(|_| !all.settings.is_open) {
            rows.words(refused, view.set.theme.danger);
        }
        let (busy, over) = (self.busy.len() + self.live.len(), self.over.len() + self.ended.len());
        // The rows of the first part are those at work and their workflows: its number is that of those at work.
        let works = self.working();
        let at_work = if self.is_filtered || works == 0 { busy } else { works };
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
        let parts = [(ACTIVE, at_work, self.live, self.busy), (ENDED, over, self.ended, self.over)];
        let mut is_first = true;
        for (name, count, runs, members) in parts {
            if runs.len() + members.len() == 0 {
                continue;
            }
            if looks::part(rows, words.say(name), count, std::mem::take(&mut is_first)) {
                for thread in self.here.iter().flat_map(|here| runs.iter().map(move |run| (*here, *run))) {
                    let row = workflow(rows, view, thread);
                    rows.row(row);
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
            natives(rows, view, (OF_PROVIDER, NO_RESULT), &inside, is_first);
            natives(rows, view, (OF_COMMAND, IN_OUTPUT), &commands, is_first && inside.is_empty());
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

/// How one that is not at work ended.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ending {
    Done,
    Failed,
    Stopped,
    /// What it waited for ended without waking it.
    Interrupted,
}

impl Ending {
    fn of(thread: &Thread, child: &Child, state: State) -> Self {
        let last = child.last_turn.as_ref().map(|turn| turn.status);
        match (&thread.background_wait, last) {
            (Some(BackgroundWait::Interrupted { .. }), _) => Self::Interrupted,
            (_, Some(TurnStatus::Error)) => Self::Failed,
            (_, Some(TurnStatus::Stopped)) => Self::Stopped,
            _ if state == State::Failed => Self::Failed,
            _ if state == State::Stopped => Self::Stopped,
            _ => Self::Done,
        }
    }

    /// What its row says of it, and whether that is bad news. Under the ones that ended, done goes without saying.
    fn says(self, words: &Words) -> Option<(&'static str, bool)> {
        Some(match self {
            Self::Done => return None,
            Self::Failed => (words.stands(team::State::Failed), true),
            Self::Stopped => (words.stands(team::State::Stopped), false),
            Self::Interrupted => (words.say(INTERRUPTED), true),
        })
    }
}

/// What a subagent started without, in the badge beside its model.
fn context(words: &Words, mode: &ContextMode) -> String {
    let label = words.say(match &*mode.label {
        "light" => Text("Light", "Léger"),
        "neutral" => Text("Neutral", "Neutre"),
        _ => Text("Custom", "Sur mesure"),
    });
    let has_rules = mode.rules.as_ref().is_some_and(|rules| !rules.is_empty());
    if has_rules { format!("{label} + {}", words.say(Text("rules", "règles"))) } else { label.into() }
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
    let chosen = (thread.model.as_deref(), thread.effort.as_deref());
    let (model, effort) = crew::runs_on(view.store, words, &thread.provider_id, chosen);
    let model = model.unwrap_or_else(|| view.store.agent(&thread.provider_id).into());
    let context = thread.context_mode.as_ref().map(|mode| context(words, mode));

    let is_active = row.state.goes_on();
    let ending = Ending::of(thread, child, row.state);
    let outcome = match row.state {
        State::Awaits(_) => Some((words.say(WAITING), false)),
        _ if is_active => None,
        _ => ending.says(words),
    };
    let last = child.last_turn.as_ref();
    let from = last.map_or(thread.created_at, |turn| turn.started_at.unwrap_or(turn.queued_at));
    let time = if is_active {
        Some(Span::Since(from))
    } else {
        let to = match &thread.background_wait {
            Some(BackgroundWait::Interrupted { at, .. }) => Some(*at),
            _ => last.and_then(|turn| turn.finished_at),
        };
        to.map(|to| Span::Lasted(span(words, from, to)))
    };
    let tokens = last.and_then(|turn| turn.usage.as_ref()).map(|usage| usage.tokens()).filter(|used| *used > 0);
    let tokens = tokens.map(|used| words.fill(said::TOKENS, words.short(used)));

    // The rest of what it says is told with its name, for who cannot see it.
    let stands = outcome.map(|(said, _)| said).or(words.state(row.state).filter(|_| is_active));
    let lasted = match &time {
        Some(Span::Lasted(time)) => Some(time.clone()),
        Some(Span::Since(_)) | None => None,
    };
    let end = [stands.map(str::to_string), lasted, tokens.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let on = there.map(|name| words.fill(RUNS_ON, name));
    let under = [Some(model.clone()), effort.clone(), context.clone(), on].into_iter().flatten();
    let under = under.collect::<Vec<_>>().join(", ");

    let quiet = Color32::TRANSPARENT;
    let chips = [
        effort.map(|effort| (effort, theme.surface_3, quiet)),
        context.map(|context| (context, theme.accent_soft, theme.edge)),
        there.map(|name| (name.to_owned(), quiet, theme.border)),
    ];
    let tone = match row.state {
        State::Queued => Tone::Queued,
        State::Waits => Tone::Waits,
        _ => Tone::Works,
    };
    let provider = &thread.provider_id;
    let looks = Looks {
        sign: Some(Sign::Framed(provider.clone(), view.store.agent(provider).into())),
        tone: is_active.then_some(tone),
        title: &thread.title,
        under: model,
        chips: chips.into_iter().flatten().collect(),
        outcome,
        time,
        tokens,
        tools: usize::from(is_active && stop.is_some()),
    };
    // It opens where it works, which this window does not show.
    let open = there.is_none().then_some(Order::Show(Shown::Thread(thread.id)));
    let mut drawn = Drawn::new(view.set, rows.wide, looks);
    let mut after = Vec::new();
    match (&thread.background_wait, row.state) {
        (Some(BackgroundWait::Waiting { r#for, since, .. }), State::Awaits(_)) => {
            let what = words.fill(WAITS_ON, r#for);
            drawn.waits(&what, *since);
            after.push(what);
        }
        // What it left running has no name.
        (_, State::Awaits(what)) => after.push(words.doing(Some(&Doing::Awaits(what)))),
        (Some(BackgroundWait::Interrupted { r#for, reason, .. }), _) => {
            let why = team::cut_short(words, r#for, *reason);
            drawn.note(&why, theme.danger);
            after.push(why);
        }
        _ => {}
    }
    if let Some(name) = there {
        drawn.note(&words.fill(AWAY, name), theme.muted);
    }
    if let Some(need) = &need {
        drawn.asks(need, &words.fill(ANSWER_IN, &thread.title), open.clone());
    }
    let error = last.and_then(|turn| turn.error.as_ref()).filter(|_| row.state == State::Failed);
    if let Some(error) = error {
        drawn.gave(rows, &format!("why {}", thread.id), words.say(FAILING), &words.kept(error));
    } else if let Some(result) = child.result.as_ref().filter(|result| !result.trim().is_empty()) {
        let key = child.result_ref.map_or_else(|| format!("result {}", thread.id), |of| of.turn_id.to_string());
        let whole = all.whole.get(&key).filter(|whole| !whole.is_empty()).unwrap_or(result);
        drawn.gave(rows, &key, words.say(RESULT), whole);
    }
    let task: String = child.task.chars().take(600).collect();
    rows.row(Row {
        title: thread.title.clone(),
        under,
        after: after.join(", "),
        end,
        order: open,
        tools: is_active
            .then_some(stop)
            .flatten()
            .map(|stop| (icon::SQUARE, named(words, STOP, &thread.title), Act::Does(stop)))
            .into_iter()
            .collect(),
        tip: there.map_or(task, |name| words.fill(AWAY, name)),
        own: Some(drawn.done()),
        ..Row::default()
    });
    if let Some(BackgroundWait::Interrupted { r#for, reason, .. }) = &thread.background_wait {
        let cut = team::cut_short(words, r#for, *reason);
        let is_woken = all.woken.contains(&thread.id);
        let ink = if is_woken { theme.faint } else { theme.muted };
        rows.row(Row {
            key: format!("{WAKE}{}", thread.id),
            title: words.say(RESUME).into(),
            tip: format!("{}\n{cut}", words.say(WAKES)),
            after: cut,
            order: (!is_woken).then(|| Order::Panel(Wish::Flip(format!("{WAKE}{}", thread.id)))),
            own: Some(looks::button(view.set, rows.wide, icon::AGAIN, words.say(RESUME), ink)),
            ..Row::default()
        });
    }
}

/// Those that no conversation of Boite is of: each opens on what it was asked and what it gave.
fn natives(rows: &mut Rows, view: &View, (name, none): (Text, Text), all: &[&Native], is_first: bool) {
    let (words, theme) = (view.set.words, view.set.theme);
    if all.is_empty() || !looks::part(rows, words.say(name), all.len(), is_first) {
        return;
    }
    for (nth, native) in all.iter().enumerate() {
        let (told, key) = (&native.told, format!("native {}", native.told.id));
        let is_open = rows.is_flipped(&key);
        let title = told.name.clone().or_else(|| told.task.clone());
        let title = title.unwrap_or_else(|| words.fill(MODEL_NUMBER, nth + 1));
        let runs: Vec<_> = [told.model.as_deref(), native.effort.as_deref()].into_iter().flatten().collect();
        let (said, ink) = match told.status {
            NativeStatus::Running => (words.stands(team::State::Works), theme.muted),
            NativeStatus::Done => (words.stands(team::State::Done), theme.muted),
            NativeStatus::Error => (words.stands(team::State::Failed), theme.danger),
            NativeStatus::Stopped => (words.stands(team::State::Stopped), theme.muted),
            NativeStatus::Unknown => (words.say(UNKNOWN), theme.muted),
        };
        let works = told.status == NativeStatus::Running;
        let lasted = native.finished_at.map(|to| span(words, native.started_at, to));
        let end = [Some(said.to_string()), lasted.clone()].into_iter().flatten().collect::<Vec<_>>().join(", ");
        let time = if works { Some(Span::Since(native.started_at)) } else { lasted.map(Span::Lasted) };
        let own = looks::Native { title: &title, runs: runs.join(" · "), status: (said, ink), works, time, is_open };
        let own = looks::native(view.set, rows.wide, own);
        rows.row(Row {
            key: key.clone(),
            title,
            under: runs.join(", "),
            end,
            order: Some(Order::Panel(Wish::Flip(key.clone()))),
            own: Some(own),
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
fn workflow(rows: &Rows, view: &View, (thread, run): (ThreadId, &Run)) -> Row {
    let words = view.set.words;
    let under = words.run_line(&progress(words, run), run.created_at);
    let outcome = (!is_live(run)).then(|| (words.goes(run.status), run.status == RunStatus::Failed));
    let executions = run.nodes.iter().flat_map(|node| node.instances.iter().chain(node.previous.iter().flatten()));
    let time = match said::worked(executions, Time::now()) {
        Worked::Since(since) => Some(Span::Since(since)),
        Worked::For(from, to) => Some(Span::Lasted(span(words, from, to))),
        Worked::Never => None,
    };
    let lasted = match &time {
        Some(Span::Lasted(time)) => Some(&**time),
        Some(Span::Since(_)) | None => None,
    };
    let tools = tools(words, thread, run);
    let end = [Some(words.goes(run.status)), lasted].into_iter().flatten().collect::<Vec<_>>().join(", ");
    let looks = Looks {
        sign: None,
        tone: Some(Tone::of(run.status)),
        title: &run.name,
        under: under.clone(),
        chips: Vec::new(),
        outcome,
        time,
        tokens: None,
        tools: tools.len(),
    };
    Row {
        key: format!("run {}", run.id),
        title: run.name.clone(),
        under,
        end,
        order: Some(Order::Panel(Wish::Flip(format!("{RUN}{}", run.id)))),
        tools,
        tip: words
            .fill(RUN_TIP, words.moment(run.created_at))
            .replace("{name}", &run.name)
            .replace("{id}", &run.id.to_string()),
        own: Some(Drawn::new(view.set, rows.wide, looks).done()),
        ..Row::default()
    }
}

/// How many of its steps ended.
pub fn progress(words: &Words, run: &Run) -> String {
    let done = run.nodes.iter().filter(|node| matches!(node.status, StepStatus::Done | StepStatus::Skipped)).count();
    let text = if done <= 1 { ONE_DONE } else { MANY_DONE };
    words.say(text).replace("{done}", &done.to_string()).replace("{total}", &run.nodes.len().to_string())
}
