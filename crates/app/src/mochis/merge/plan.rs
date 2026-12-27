//! What a merge says before it is done: what goes where, and what keeps it from being done.

use crate::{
    texts::{CONNECTORS, MEMORY, ROUTINES, Text},
    words::Words,
};
use api::merges::{Block, Excess, Plan, UndoBlock};

const MAP: Text = Text("a short map, always loaded", "une carte courte, toujours chargée");
const MAP_HINT: Text =
    Text("a notebook opens only when its subject comes up", "un carnet ne s'ouvre que quand le sujet arrive");
const EVENTS: Text = Text("Events", "Événements");
const GOES_ON: Text = Text("Conversations in progress", "Conversations en cours");
const BUDGET: Text = Text("Budget", "Budget");
const RULES: Text = Text("Rules", "Règles");
const FOLDERS: Text = Text("Work folders", "Dossiers de travail");
const OLD: Text = Text("The old ones", "Les anciens");
const PUT_AWAY: Text =
    Text("archived, not deleted: you can undo", "archivés, pas supprimés\u{a0}: vous pouvez défaire");
const NONE: Text = Text("none", "aucun");
const NO_CAP: Text = Text("no cap: one of them had none", "sans limite\u{a0}: l'un d'eux n'en avait pas");
const SUM: Text = Text("{} a day, the sum of theirs", "{} par jour, la somme des leurs");

/// One line of a plan: what it is about, what becomes of it, and what else there is to know.
pub struct Line {
    pub name: Text,
    pub says: String,
    pub hints: Vec<String>,
}

/// One or several of something, by its two texts.
pub fn counted(words: &Words, count: u64, [one, many]: [Text; 2]) -> String {
    if count == 1 { words.say(one).into() } else { words.fill(many, words.grouped(count)) }
}

/// Every line of it, for the name that the merged one is to have and what the memory of each weighs.
pub fn lines(words: &Words, plan: &Plan, (name, books): (&str, String)) -> Vec<Line> {
    let line = |name, says: String| Line { name, says, hints: Vec::new() };
    let some = |count: usize, texts| match count {
        0 => words.say(NONE).into(),
        count => counted(words, count as u64, texts),
    };
    let routines = [
        Text("1 routine kept, filed by domain", "1 routine gardée, rangée par domaine"),
        Text("{} routines kept, filed by domain", "{} routines gardées, rangées par domaine"),
    ];
    let triggers = [
        Text("1 trigger follows, same address and secret", "1 déclencheur suit, même adresse et même secret"),
        Text("{} triggers follow, same address and secret", "{} déclencheurs suivent, même adresse et même secret"),
    ];
    let threads = [
        Text("1 conversation moves to its desk", "1 conversation passe sur son bureau"),
        Text("{} conversations move to its desk", "{} conversations passent sur son bureau"),
    ];
    let uses = if plan.connectors.is_empty() { words.say(NONE).into() } else { plan.connectors.join(", ") };
    let budget = plan.budget_usd.map_or(words.say(NO_CAP).into(), |sum| words.fill(SUM, dollars(words, sum)));
    let mut all = vec![
        Line { hints: vec![books, words.say(MAP_HINT).into()], ..line(MEMORY, words.say(MAP).into()) },
        line(ROUTINES, some(plan.routines, routines)),
        line(EVENTS, some(plan.triggers, triggers)),
        line(GOES_ON, some(plan.threads, threads)),
        line(CONNECTORS, uses),
        line(BUDGET, budget),
    ];
    all.extend(plan.rules.split.then(|| rules(words, plan)));
    all.extend(folders(words, plan, name));
    all.push(line(OLD, words.say(PUT_AWAY).into()));
    all
}

/// Together they are more than a turn reads: where those of each go.
fn rules(words: &Words, plan: &Plan) -> Line {
    let (long, max) = (words.grouped(plan.rules.characters as u64), words.grouped(plan.rules.max as u64));
    let says = words.either(
        format!("{long} characters together, past the {max} a mochi reads: each one's rules go whole to the notebook of its domain, read before it acts there."),
        format!("Leurs règles font {long} caractères, au-delà des {max} qu'un mochi lit. Celles de chacun vont en entier dans le carnet de son domaine. Le mochi regroupé lit ce carnet avant de travailler dans ce domaine."),
    );
    let shared = [
        Text("1 shared block kept once", "1 bloc commun gardé une seule fois"),
        Text("{} shared blocks kept once", "{} blocs communs gardés une seule fois"),
    ];
    let hints = (plan.rules.shared > 0).then(|| counted(words, plan.rules.shared as u64, shared)).into_iter().collect();
    Line { name: RULES, says, hints }
}

/// Where they worked stays as it is, and what runs a command there is to be looked at.
fn folders(words: &Words, plan: &Plan, name: &str) -> Option<Line> {
    let work = plan.work_folders.as_ref()?;
    let [files, size] = weighs(words, work.files, work.bytes, work.more);
    let says = words.either(
        format!("{files}, {size} stay in their folders; {name} starts in an empty one"),
        format!("{files} ({size})\u{a0}: tout reste en place\u{a0}; {name} démarre dans un dossier vide"),
    );
    let checks = [
        Text("1 routine runs a command: check it", "1 routine lance une commande\u{a0}: vérifiez-la"),
        Text("{} routines run a command: check them", "{} routines lancent une commande\u{a0}: vérifiez-les"),
    ];
    let checks = plan.checks.filter(|count| *count > 0).map(|count| counted(words, count as u64, checks));
    Some(Line { name: FOLDERS, says, hints: checks.into_iter().collect() })
}

fn dollars(words: &Words, sum: f64) -> String {
    let sum = format!("{sum:.2}");
    words.either(format!("${sum}"), format!("{}\u{a0}$", sum.replace('.', ",")))
}

/// How many files a work folder has, and their size. Both are the least there is when there are `more`.
pub fn weighs(words: &Words, files: u64, bytes: u64, more: bool) -> [String; 2] {
    let size = words.weight(bytes);
    if more {
        let past = Text("more than {} files and folders", "plus de {} fichiers et dossiers");
        return [words.fill(past, words.grouped(files)), words.fill(Text("at least {}", "au moins {}"), size)];
    }
    [counted(words, files, [Text("1 file", "1 fichier"), Text("{} files", "{} fichiers")]), size]
}

/// Why they cannot be merged as they are. `rights` is what the page of the settings calls that list of rules.
pub fn problem(words: &Words, excess: &Excess, rights: impl Fn(&str) -> String) -> String {
    let (what, count, max) = match excess {
        Excess::Rights { list, lines, max } => {
            let list = rights(list);
            return words.either(
                format!("Their \"{list}\" rules would come to {lines} lines, past the {max} a mochi keeps. Shorten them on one of them first."),
                format!("Leurs règles «\u{a0}{list}\u{a0}» feraient {lines} lignes, au-delà des {max} qu'un mochi garde. Raccourcissez-les d'abord chez l'un d'eux."),
            );
        }
        Excess::Rules { characters, max } => {
            return words.either(
                format!("Their rules come to {characters} characters, past the {max} a mochi reads."),
                format!("Leurs règles font {characters} caractères, au-delà des {max} qu'un mochi lit."),
            );
        }
        Excess::Notebooks { count, max } => {
            return words.either(
                format!("They would make {count} notebooks, past the {max} a mochi keeps."),
                format!("Ils feraient {count} carnets, au-delà des {max} qu'un mochi garde."),
            );
        }
        Excess::Skills { count, max } => {
            return words.either(
                format!("They have {count} skills, past the {max} a mochi lists."),
                format!("Ils ont {count} compétences, au-delà des {max} qu'un mochi liste."),
            );
        }
        Excess::Routines { count, max } => (Text("routines", "routines"), count, max),
        Excess::Triggers { count, max } => (Text("triggers", "déclencheurs"), count, max),
        Excess::Mailboxes { count, max } => (Text("mailboxes", "boîtes mail"), count, max),
        Excess::Remote { count, max } => (Text("remote accesses", "accès à distance"), count, max),
    };
    let what = words.say(what);
    words.either(
        format!("They have {count} {what}, past the {max} a mochi keeps."),
        format!("Ils ont {count} {what}, au-delà des {max} qu'un mochi garde."),
    )
}

/// Why one cannot be merged now: in a few words, and all of it.
pub fn blocked(block: Block) -> [Text; 2] {
    match block {
        Block::Builtin => [
            Text("Built-in mochis cannot merge", "Intégré\u{a0}: jamais regroupé"),
            Text(
                "Boite ships it: a built-in mochi is never merged.",
                "Boite le fournit\u{a0}: un mochi intégré ne se regroupe jamais.",
            ),
        ],
        Block::Busy => [
            Text("At work right now", "Au travail en ce moment"),
            Text(
                "It is at work. Wait until its turn and the conversations it started end.",
                "Il travaille. Attendez que son tour et les conversations qu'il a lancées soient finis.",
            ),
        ],
        Block::Waiting => [
            Text("Waits for your answer", "Attend votre réponse"),
            Text(
                "A question, a decision or a permission waits for you on it. Answer it first.",
                "Une question, une décision ou une permission vous attend chez lui. Répondez d'abord.",
            ),
        ],
        Block::Moving => [
            Text("Moving to another machine", "Part sur une autre machine"),
            Text("It is moving to another machine.", "Il part sur une autre machine."),
        ],
    }
}

/// Why a merge cannot be undone now.
pub fn kept(block: UndoBlock) -> Text {
    match block {
        UndoBlock::Gone => Text("One of the mochis it was made of is gone.", "Un des mochis d'origine n'existe plus."),
        UndoBlock::Restored => Text(
            "One of the mochis it was made of was restored meanwhile.",
            "Un des mochis d'origine a été restauré entre-temps.",
        ),
        UndoBlock::MergedAgain => Text("It was merged again since.", "Il a été regroupé à nouveau depuis."),
        UndoBlock::Busy => Text(
            "It is at work or waits for you. Undo it once it is done.",
            "Il travaille ou vous attend. Défaites-le quand il a fini.",
        ),
    }
}
