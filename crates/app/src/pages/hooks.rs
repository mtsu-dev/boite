//! The scripts that the agents of a person run on their own events: where each agent reads them, how many ran since the
//! core began to count, and those that did not pass. `HooksCard.svelte` shows the same.

use super::others::learned;
use crate::{app::Order, form::Form, texts::Text, theme::Theme, words::Words};
use api::{
    Empty,
    hooks::{Format, Outcome, Provider, Read, Run, Source, Status},
};
use egui::Color32;

pub const HEADING: Text = Text("Scripts your agents run", "Scripts lancés par vos agents");
const ABOUT: Text = Text(
    "Hooks: the scripts your agents run on their own events. The counts and the recent list start when Boite starts on this machine.",
    "Hooks\u{a0}: les scripts que vos agents lancent sur leurs propres événements. Les compteurs et la liste récente partent du démarrage de Boite sur cette machine.",
);
const REFRESH: Text = Text("Refresh hooks", "Actualiser les hooks");
const HOOK: [Text; 2] = [Text("{} hook", "{} hook"), Text("{} hooks", "{} hooks")];
const MODULE: [Text; 2] = [Text("{} module", "{} module"), Text("{} modules", "{} modules")];
const NONE: Text = Text("No hooks yet", "Aucun hook pour l'instant");
const NOT_FOUND: Text = Text("Nothing found", "Rien trouvé");
const RUN: [Text; 2] = [Text("{} run", "{} exécution"), Text("{} runs", "{} exécutions")];
const NO_RUNS: Text = Text("No runs yet", "Aucune exécution pour l'instant");
const BLOCKED: [Text; 2] = [Text("{} blocked", "{} bloquée"), Text("{} blocked", "{} bloquées")];
const FAILED: [Text; 2] = [Text("{} failed", "{} en échec"); 2];
const SKIPPED: [Text; 2] = [Text("{} skipped", "{} ignorée"), Text("{} skipped", "{} ignorées")];
const MISSING: Text = Text("Not found", "Introuvable");
const BROKEN: Text = Text("Unreadable", "Illisible");
const UNREADABLE: Text = Text("Could not read {}", "Impossible de lire {}");
const CONFIG_ONLY: Text = Text(
    "Boite reads this configuration but does not see each run.",
    "Boite lit cette configuration mais ne voit pas chaque exécution.",
);
const SHARED: [Text; 2] = [
    Text("Shared with {} separate account", "Partagé avec {} compte séparé"),
    Text("Shared with {} separate accounts", "Partagé avec {} comptes séparés"),
];
const WITHOUT: [Text; 2] = [
    Text("{} does not run hooks.", "{} n'exécute pas de hooks."),
    Text("{} do not run hooks.", "{} n'exécutent pas de hooks."),
];
const RECENT: Text = Text("Recent", "Récemment");
const SINCE: Text = Text("Since {}", "Depuis {}");
const QUIET: Text = Text("Nothing blocked or failed.", "Rien de bloqué ni en échec.");
const MORE: Text = Text("Show {} more", "Afficher {} de plus");
/// How many of the last runs are shown at once. The others are under a fold.
const SHOWN: usize = 5;

pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    form.about(words.say(ABOUT));
    form.again(words.say(REFRESH), Order::learn::<Read>(Empty {}));
    learned::<Read>(form, HEADING, card);
}

fn card(form: &mut Form, status: &Status) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let (with, without): (Vec<_>, Vec<_>) = status.providers.iter().partition(|agent| agent.runs_hooks);
    with.into_iter().for_each(|agent| provider(form, agent));
    if !without.is_empty() {
        let names: Vec<_> = without.iter().map(|agent| &*agent.name).collect();
        form.note(&words.fill(WITHOUT[usize::from(names.len() > 1)], words.list(&names)), theme.subtle);
    }
    form.fact(words.say(RECENT), &words.fill(SINCE, words.clock(status.since)));
    if status.recent.is_empty() {
        form.note(words.say(QUIET), theme.muted);
    }
    let (first, rest) = status.recent.split_at(status.recent.len().min(SHOWN));
    first.iter().for_each(|run| ran(form, status, run));
    if !rest.is_empty() && form.unfold(&words.fill(MORE, rest.len())) {
        rest.iter().for_each(|run| ran(form, status, run));
    }
}

/// An agent, and once it is unfolded the files it reads. What is wrong shows whether it is or not.
fn provider(form: &mut Form, agent: &Provider) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let counts = agent.reports.then(|| counts(words, agent));
    let under: Vec<_> = [Some(found(words, agent)), counts].into_iter().flatten().collect();
    if form.fold(&agent.provider_id, &agent.name, &under.join(" · ")) {
        for source in &agent.sources {
            form.fact(&source.path, &holds(words, source));
        }
        if !agent.reports {
            form.note(words.say(CONFIG_ONLY), theme.muted);
        }
        if !agent.accounts.is_empty() {
            form.note(&many(words, SHARED, agent.accounts.len()), theme.muted);
        }
    }
    let mut wrong = |title: String, why: &str| form.note(&format!("{title}\n{}", words.kept(why)), theme.danger);
    for source in &agent.sources {
        source.error.iter().for_each(|why| wrong(words.fill(UNREADABLE, &source.path), why));
    }
    for account in &agent.accounts {
        for missed in &account.problems {
            let (who, path) = (&account.label, &missed.path);
            wrong(
                words.either(format!("{who} does not get {path}"), format!("{who} ne reçoit pas {path}")),
                &missed.message,
            );
        }
    }
}

fn many(words: &Words, [one, more]: [Text; 2], count: usize) -> String {
    words.fill(if count == 1 { one } else { more }, words.grouped(count as u64))
}

/// `13 hooks, 2 modules`, or why there is no number.
fn found(words: &Words, agent: &Provider) -> String {
    let read: Vec<_> = agent.sources.iter().filter_map(|source| Some((source.format, source.count?))).collect();
    if read.is_empty() {
        return words.say(NOT_FOUND).into();
    }
    let kinds = [(Format::Events, HOOK), (Format::Modules, MODULE)].map(|(format, text)| {
        let count = read.iter().filter(|(of, _)| *of == format).map(|(_, count)| count).sum();
        (count > 0).then(|| many(words, text, count))
    });
    let kinds: Vec<_> = kinds.into_iter().flatten().collect();
    if kinds.is_empty() { words.say(NONE).into() } else { kinds.join(", ") }
}

/// How many ran, and how many of them did not pass when some did not.
fn counts(words: &Words, agent: &Provider) -> String {
    let all = &agent.counts;
    if all.runs == 0 {
        return words.say(NO_RUNS).into();
    }
    let wrong = [(BLOCKED, all.blocked), (FAILED, all.failed), (SKIPPED, all.skipped)];
    let wrong = wrong.into_iter().filter(|(_, count)| *count > 0);
    let said = [(RUN, all.runs)].into_iter().chain(wrong).map(|(text, count)| many(words, text, count as usize));
    said.collect::<Vec<_>>().join(" · ")
}

fn holds(words: &Words, source: &Source) -> String {
    match (&source.error, source.count, source.format) {
        (Some(_), _, _) => words.say(BROKEN).into(),
        (None, None, _) => words.say(MISSING).into(),
        (None, Some(count), Format::Events) => many(words, HOOK, count),
        (None, Some(count), Format::Modules) => many(words, MODULE, count),
    }
}

/// A run that did not pass: its agent, its event and its name, when it was, and what it said.
fn ran(form: &mut Form, status: &Status, run: &Run) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let (said, ink) = verdict(theme, run.ran.outcome);
    let of = status.providers.iter().find(|agent| agent.provider_id == run.provider_id);
    let agent = of.map_or_else(|| form.view.store.agent(&run.provider_id), |agent| &agent.name);
    let said = (said.map_or("", |said| words.say(said)), ink);
    let under: Vec<_> = [Some(words.clock(run.at)), run.ran.message.as_ref().map(|said| words.kept(said))]
        .into_iter()
        .flatten()
        .collect();
    form.outcome(&format!("{agent} · {}", hook(&run.ran.event, &run.ran.name)), &under.join("\n"), said);
}

/// `PreToolUse:Bash` already names its event, a file does not.
fn hook(event: &str, name: &str) -> String {
    match name.strip_prefix(event) {
        _ if name.is_empty() => event.into(),
        Some(rest) if rest.is_empty() || rest.starts_with(':') => name.into(),
        _ => format!("{event} · {name}"),
    }
}

const fn verdict(theme: &Theme, outcome: Outcome) -> (Option<Text>, Color32) {
    match outcome {
        Outcome::Ok => (None, theme.muted),
        Outcome::Blocked => (Some(Text("Blocked", "Bloqué")), theme.foreground),
        Outcome::Failed => (Some(Text("Failed", "Échec")), theme.danger),
        Outcome::Stopped => (Some(Text("Stopped", "Arrêté")), theme.muted),
        Outcome::Skipped => (Some(Text("Skipped", "Ignoré")), theme.foreground),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::hooks::Counts;

    fn agent(sources: Vec<Source>, counts: Counts) -> Provider {
        Provider {
            provider_id: "claude".into(),
            name: "Claude".into(),
            runs_hooks: true,
            reports: true,
            sources,
            accounts: Vec::new(),
            counts,
        }
    }

    fn source(format: Format, count: Option<usize>) -> Source {
        Source { path: "~/.agent/hooks".into(), format, count, error: None }
    }

    #[test]
    fn an_agent_says_what_it_reads_and_what_did_not_pass() {
        let words = Words::of("fr");
        let all =
            vec![source(Format::Events, Some(12)), source(Format::Events, Some(1)), source(Format::Modules, Some(1))];
        let agent = agent(all, Counts { runs: 1204, blocked: 2, failed: 0, skipped: 1 });
        assert_eq!(found(words, &agent), "13 hooks, 1 module");
        assert_eq!(counts(words, &agent), "1\u{202f}204 exécutions · 2 bloquées · 1 ignorée");
    }

    #[test]
    fn an_agent_without_a_number_says_why() {
        let words = Words::of("en");
        let said = |sources| found(words, &agent(sources, Counts::default()));
        assert_eq!(said(vec![source(Format::Events, None)]), "Nothing found");
        assert_eq!(said(vec![source(Format::Events, Some(0))]), "No hooks yet");
        assert_eq!(counts(words, &agent(Vec::new(), Counts::default())), "No runs yet");
    }

    #[test]
    fn a_hook_that_names_its_event_does_not_say_it_twice() {
        assert_eq!(hook("PreToolUse", "PreToolUse:Bash"), "PreToolUse:Bash");
        assert_eq!(hook("PreToolUse", "check-branch.sh"), "PreToolUse · check-branch.sh");
        assert_eq!(hook("Stop", ""), "Stop");
    }
}
