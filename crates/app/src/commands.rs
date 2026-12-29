//! The commands of Boite in the box, under those the agent offers. The agent reads none of them: a goal and a loop are for
//! the core, and the others are done here.

use crate::{
    app::{Order, Shown, View},
    chip,
    store::{Conversation, Message, Store},
    texts::{EFFORT, MODEL, PERMISSION, Text},
    words::Words,
};
use api::{
    ThreadId,
    messages::Role,
    terminals::{Run, RunParams},
};

/// One of them, as the list of what a `/` can become shows it.
pub struct Own {
    pub name: &'static str,
    pub takes: Option<Text>,
    pub about: Text,
    pub does: Does,
}

/// What comes of it once it is chosen.
#[derive(Clone)]
pub enum Does {
    /// This begins the prompt.
    Writes(String),
    Orders(Order),
    /// The card of a control under the box, by the name of what it sets.
    Opens(&'static str),
}

const QUESTION: Text = Text("<question>", "<question>");
const COMMAND: Text = Text("<command>", "<commande>");
const ASIDE: Text =
    Text("Ask a side question without interrupting the agent", "Poser une question de côté sans interrompre l'agent");
const UNDO: Text = Text(
    "Take back the last exchange and the file changes it made; its message returns to the box",
    "Annule le dernier échange et ses modifications de fichiers ; son message revient dans la zone de message",
);
const REDO: Text = Text(
    "Put back the exchange /undo took back, with the file changes it made",
    "Rétablit l'échange retiré par /undo, avec les modifications de fichiers qu'il a faites",
);
const RUN: Text = Text("Run a shell command here, without the agent", "Lancer une commande shell ici, sans l'agent");
const GOAL: Text = Text("Keep working toward an objective", "Continuer à travailler vers un objectif");
const LOOP: Text = Text(
    "Repeat a task a set number of times or on a schedule",
    "Répéter une tâche un nombre de fois ou selon un rythme",
);
const CHANGE_MODEL: Text = Text("Change the model", "Changer de modèle");
const CHANGE_EFFORT: Text = Text("Change the reasoning level", "Changer le niveau de raisonnement");
const MODE: Text = Text("Change the permission mode", "Changer le mode de permissions");

const NO_QUESTION: Text = Text("Type a question after /btw.", "Écrivez une question après /btw.");
const NO_COMMAND: Text = Text("Type a command after !.", "Écrivez une commande après !.");
const NOTHING: Text = Text(
    "Nothing to undo: wait for the agent to finish, and send or remove the queued messages first.",
    "Rien à annuler : attendez que l’agent ait fini, et envoyez ou retirez d’abord les messages en attente.",
);
const NOTHING_BACK: Text = Text(
    "Nothing to put back: /redo works after /undo, until you send another message.",
    "Rien à rétablir : /redo fonctionne après /undo, tant que vous n'envoyez pas d'autre message.",
);
const NO_THREAD: Text = Text(
    "Send a first message in this conversation first.",
    "Envoyez d'abord un premier message dans cette conversation.",
);

/// Those that can be used where the person is.
pub fn own(view: &View, queued: bool) -> Vec<Own> {
    let words = view.set.words;
    let mut list = Vec::new();
    let mut add = |name, takes, about, does| list.push(Own { name, takes, about, does });
    if let Some(open) = here(view) {
        if view.shown.thread().is_some_and(|thread| asides(view.store, thread)) {
            add("/btw", Some(QUESTION), ASIDE, Does::Writes("/btw ".into()));
        }
        if let Some(taken) = open.taken {
            add("/redo", None, REDO, Does::Orders(Order::PutBack(taken)));
        }
        if let Some(order) = undo(open, queued) {
            add("/undo", None, UNDO, Does::Orders(order));
        }
        if !open.turns.is_empty() {
            add("!", Some(COMMAND), RUN, Does::Writes("!".into()));
        }
    }
    add("/goal", None, GOAL, Does::Writes("/goal ".into()));
    add("/loop", None, LOOP, Does::Writes("/loop ".into()));
    add("/model", None, CHANGE_MODEL, Does::Opens(words.say(MODEL)));
    add("/effort", None, CHANGE_EFFORT, Does::Opens(words.say(EFFORT)));
    add("/mode", None, MODE, Does::Opens(words.say(PERMISSION)));
    list
}

fn here<'a>(view: &View<'a>) -> Option<&'a Conversation> {
    view.store.open.as_ref().filter(|open| view.shown == Shown::Thread(open.thread))
}

/// Whether the agent answers a question beside its turn.
fn asides(store: &Store, thread: ThreadId) -> bool {
    let agent = store.thread(thread).and_then(|thread| store.provider(&thread.provider_id));
    agent.is_some_and(|agent| matches!(&*agent.protocol, "claude-sdk" | "echo" | "pi" | "dsh"))
}

fn undo(open: &Conversation, queued: bool) -> Option<Order> {
    let asked = |message: &&Message| message.head.role == Role::User;
    let last = open.messages.iter().rfind(asked).filter(|_| open.running().is_none() && !queued)?;
    Some(Order::Edit(last.head.id))
}

/// What a text asks for when it is one of those that are done here, or why it cannot be. Nothing for the agent.
pub fn read(view: &View, text: &str, queued: bool) -> Option<Result<Order, Text>> {
    let text = text.trim();
    let open = here(view);
    let offered = |name: &str| open.is_some_and(|open| open.commands.iter().any(|command| command.name == name));
    if let Some(command) = text.strip_prefix('!') {
        let Some(open) = open.filter(|open| !open.turns.is_empty()) else {
            return Some(Err(NO_THREAD));
        };
        let command = command.trim().to_string();
        let run = RunParams { thread_id: open.thread, command };
        return Some(if run.command.is_empty() { Err(NO_COMMAND) } else { Ok(Order::tell::<Run>(run)) });
    }
    if text == "/undo" && !offered("undo") {
        return Some(open.and_then(|open| undo(open, queued)).ok_or(NOTHING));
    }
    if text == "/redo" && !offered("redo") {
        return Some(open.and_then(|open| open.taken).map(Order::PutBack).ok_or(NOTHING_BACK));
    }
    beside(view.store, view.shown.thread()?, text)
}

/// Whether a prompt shows as a message: a goal, a loop and a compaction have their own place.
pub fn is_said(text: &str) -> bool {
    !["/goal", "/loop", "/compact"].contains(&text.split_whitespace().next().unwrap_or_default())
}

/// What is asked beside the turn, when a text begins so.
pub fn question(text: &str) -> Option<&str> {
    let rest = text.trim().strip_prefix("/btw")?;
    (rest.is_empty() || rest.starts_with(char::is_whitespace)).then(|| rest.trim())
}

/// What comes of it in a conversation whose agent answers one.
pub fn beside(store: &Store, thread: ThreadId, text: &str) -> Option<Result<Order, Text>> {
    let question = question(text).filter(|_| asides(store, thread))?;
    Some(if question.is_empty() { Err(NO_QUESTION) } else { Ok(Order::Aside(question.into())) })
}

/// Opens the card of the control that sets this.
pub fn open(view: &View, what: &str) {
    chip::open(view.set.ctx, what);
}

impl Words {
    /// The names of the two groups of the list.
    pub const fn whose(&self, own: bool) -> &'static str {
        if own { "Boite" } else { "Agent" }
    }
}
