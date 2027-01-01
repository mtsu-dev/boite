//! What a mochi takes with it to another machine and what it leaves, as its person reads it before it goes.

use super::Trip;
use crate::{
    mochis::merge::plan::{counted, weighs},
    texts::Text,
    words::Words,
};
use api::moves::{Contents, Left, Preview};

/// How many of its conversations are named.
const NAMED: usize = 3;

/// One paragraph for each thing to know. Without what the core counted, only what is true of any of them.
pub fn lines(words: &Words, trip: &Trip, seen: Option<&Preview>) -> Vec<String> {
    let Trip { name, machine, later, .. } = trip;
    let later = later.then(|| {
        words.either(
            format!("{name} is working: it moves to {machine} once this turn and the conversations it started are done. Until then its routines and events wait."),
            format!("{name} travaille\u{a0}: il part sur {machine} une fois ce tour et les conversations qu'il a lancées terminées. D'ici là, ses routines et ses événements attendent."),
        )
    });
    let said = seen.map_or_else(|| usual(words, trip), |seen| known(words, trip, seen));
    later.into_iter().chain(said).collect()
}

fn usual(words: &Words, trip: &Trip) -> Vec<String> {
    let Trip { name, machine, source, .. } = trip;
    let goes = words.either(
        format!("Its memory, notes, routines and the end of its conversation go to {machine}. The old conversation stays archived on {source}. With its next message, {name} reads a note about the move."),
        format!("Sa mémoire, ses notes, ses routines et la fin de sa conversation partent sur {machine}. L'ancienne conversation reste archivée sur {source}. À son prochain message, {name} lit une note sur le déplacement."),
    );
    let wakes = trip.wakes.then(|| {
        words.either(
            format!("Its triggers and mailboxes do not move: Boite removes them here; the Gmail connector stays in MCP Servers. On {machine}, {name} sets up again those it still needs, a mailbox with your OK."),
            format!("Ses déclencheurs et ses boîtes mail ne suivent pas\u{a0}: Boite les retire ici, mais le connecteur Gmail reste dans Serveurs MCP. Sur {machine}, {name} reconfigure ce dont il a encore besoin. Il vous demande votre accord avant de connecter une boîte."),
        )
    });
    [goes].into_iter().chain(wakes).collect()
}

fn known(words: &Words, trip: &Trip, seen: &Preview) -> Vec<String> {
    let Trip { name, machine, source, .. } = trip;
    let (brain, size) = (brain(words, &seen.brain), words.weight(seen.brain.bytes));
    let whole = words.either(
        format!("Its whole brain goes to {machine}: {brain}, {size} in all. Its routines and the end of its conversation go too. The old conversation stays archived on {source}. With its next message, {name} reads a note about the move."),
        format!("Tout son cerveau part sur {machine}\u{a0}: {brain}, {size} au total. Ses routines et la fin de sa conversation suivent. L'ancienne conversation reste archivée sur {source}. À son prochain message, {name} lit une note sur le déplacement."),
    );
    let stays = stays(words, machine, seen).join(", ");
    let stays =
        (!stays.is_empty()).then(|| words.fill(Text("Does not follow: {}.", "Ce qui ne suit pas\u{a0}: {}."), stays));
    let merged = (!seen.left.merged.is_empty()).then(|| {
        let names = words.list(&seen.left.merged);
        words.either(
            format!("Once moved, its merge of {names} can no longer be undone. They stay archived on {source}."),
            format!("Après le déplacement, vous ne pourrez plus défaire le regroupement de {names}. Les mochis d'origine restent archivés sur {source}."),
        )
    });
    let recall = words.either(
        format!("Its earlier conversations stay archived on {source}: from {machine}, {name} cannot search them."),
        format!("Ses anciennes conversations restent archivées sur {source}. Depuis {machine}, {name} ne peut pas y faire de recherche."),
    );
    [Some(whole), stays, checks(words, trip, &seen.left), merged, Some(recall)].into_iter().flatten().collect()
}

/// So many of each, and nothing of what there is none of.
fn some(words: &Words, all: &[(u64, [Text; 2])]) -> Vec<String> {
    all.iter().filter(|(count, _)| *count > 0).map(|(count, texts)| counted(words, *count, *texts)).collect()
}

/// The parts of its brain.
fn brain(words: &Words, brain: &Contents) -> String {
    let parts = [
        (brain.notebooks, [Text("1 notebook", "1 carnet"), Text("{} notebooks", "{} carnets")]),
        (brain.skills, [Text("1 skill", "1 compétence"), Text("{} skills", "{} compétences")]),
        (
            brain.open_items,
            [
                Text("its open list with 1 item", "sa liste de suivi (1 élément)"),
                Text("its open list with {} items", "sa liste de suivi ({} éléments)"),
            ],
        ),
        (
            brain.runs,
            [
                Text("1 checkpoint of a routine run apart", "1 point de reprise d'une routine exécutée à part"),
                Text("{} checkpoints of routines run apart", "{} points de reprise de routines exécutées à part"),
            ],
        ),
        (brain.others, [Text("1 other file", "1 autre fichier"), Text("{} other files", "{} autres fichiers")]),
    ];
    let parts = some(words, &parts.map(|(count, texts)| (count as u64, texts)));
    [words.say(Text("memory and rules", "mémoire et règles")).to_string()]
        .into_iter()
        .chain(parts)
        .collect::<Vec<_>>()
        .join(", ")
}

/// What does not follow it.
fn stays(words: &Words, machine: &str, seen: &Preview) -> Vec<String> {
    let left = &seen.left;
    let removed = some(
        words,
        &[
            (left.triggers, [Text("1 trigger", "1 déclencheur"), Text("{} triggers", "{} déclencheurs")]),
            (left.mailboxes, [Text("1 mailbox", "1 boîte mail"), Text("{} mailboxes", "{} boîtes mail")]),
            (
                left.remote.unwrap_or(0),
                [Text("1 remote access", "1 accès à distance"), Text("{} remote accesses", "{} accès à distance")],
            ),
        ],
    );
    let how = if left.mailboxes > 0 {
        Text("{} (removed here, mail access revoked)", "{} (retrait ici et révocation de l'accès aux boîtes mail)")
    } else {
        Text("{} (removed here)", "{} (retrait ici)")
    };
    let removed = (!removed.is_empty()).then(|| words.fill(how, words.list(&removed)));
    let uses =
        [Text("1 connector choice", "1 choix de connecteur"), Text("{} connector choices", "{} choix de connecteurs")];
    let uses = some(words, &[(left.connectors, uses)]).into_iter().map(|uses| {
        words.either(
            format!("{uses} (those of {machine} apply there)"),
            format!("{uses} (les réglages de {machine} s'appliquent là-bas)"),
        )
    });
    let decisions =
        [Text("1 decision card", "1 carte de décision"), Text("{} decision cards", "{} cartes de décision")];
    let threads = [
        Text("1 conversation on its desk", "1 conversation sur son bureau"),
        Text("{} conversations on its desk", "{} conversations sur son bureau"),
    ];
    let grants = [Text("1 account grant", "1 accès à un compte"), Text("{} account grants", "{} accès à des comptes")];
    let apps = [
        Text("1 app of its panel", "1 application de son panneau"),
        Text("{} apps of its panel", "{} applications de son panneau"),
    ];
    let messages = [
        Text("1 message older than the excerpts", "1 message antérieur aux extraits"),
        Text("{} messages older than the excerpts", "{} messages antérieurs aux extraits"),
    ];
    let threads = some(words, &[(left.threads, threads)]).into_iter().map(|said| said + &titles(words, seen));
    let picture = Text("its picture (too large to travel)", "son image (trop volumineuse pour suivre)");
    let folder = left.work_folder.as_ref().map(|work| {
        let held = weighs(words, work.files, work.bytes, work.more).join(", ");
        words.fill(Text("its work folder ({})", "son dossier de travail ({})"), held)
    });
    removed
        .into_iter()
        .chain(uses)
        .chain(some(words, &[(left.decisions, decisions)]))
        .chain(threads)
        .chain(some(words, &[(left.grants, grants), (left.apps.unwrap_or(0), apps)]))
        .chain(left.picture.then(|| words.say(picture).into()))
        .chain(some(words, &[(left.messages, messages)]))
        .chain(folder)
        .collect()
}

/// A few of the conversations of its desk by their titles, and how many more there are.
fn titles(words: &Words, seen: &Preview) -> String {
    let named: Vec<_> = seen.thread_titles.iter().take(NAMED).collect();
    if named.is_empty() {
        return String::new();
    }
    let more = seen.left.threads.saturating_sub(named.len() as u64);
    let more = if more > 0 { format!(" +{}", words.grouped(more)) } else { String::new() };
    format!(" ({}{more})", words.list(&named))
}

/// Its routines that run a command, which was written for the machine it leaves.
fn checks(words: &Words, trip: &Trip, left: &Left) -> Option<String> {
    let count = left.checks.as_ref().map_or(0, Vec::len);
    let Trip { machine, source, os, .. } = trip;
    let said = match count {
        0 => return None,
        1 => words.either(
            format!("1 routine runs a command: check it on {machine}."),
            format!("1 routine lance une commande\u{a0}: vérifiez-la sur {machine}."),
        ),
        _ => words.either(
            format!("{count} routines run a command: check them on {machine}."),
            format!("{count} routines lancent une commande\u{a0}: vérifiez-les sur {machine}."),
        ),
    };
    let [Some(here), Some(there)] = os.each_ref().map(|os| os.as_deref().map(system)) else { return Some(said) };
    if here == there {
        return Some(said);
    }
    let differ = words.either(
        format!("{source} runs {here}, {machine} runs {there}."),
        format!("{source} est sous {here} et {machine} sous {there}."),
    );
    Some(format!("{said} {differ}"))
}

fn system(os: &str) -> &str {
    match os {
        "windows" => "Windows",
        "linux" => "Linux",
        "macos" | "darwin" => "macOS",
        other => other,
    }
}
