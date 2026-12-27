//! Another model, effort or account for a long conversation: its provider may read all of it again, or know only the
//! end of it, so the person is asked first.

use super::question;
use crate::{
    app::View,
    choices,
    models::{SWITCH, SWITCH_KEEPS, SWITCH_TO},
    pages::usage::Measure,
    sheet::Look,
    store::Store,
    texts::Text,
};
use api::{ThreadId, Time, composer::Choice, threads::Thread};
use egui::{Popup, Ui};

const TITLE: Text = Text(
    "Rebuild the cache of a {} token conversation?",
    "Reconstruire le cache d'une conversation de {} jetons\u{a0}?",
);
const BODY: Text = Text(
    "This change may make the provider process the whole conversation again uncached on the next turn, using more quota. Changing a model or reasoning effort can affect the cache, as can enabling Claude Fast mode for the first time.",
    "Ce changement peut faire retraiter toute la conversation hors cache au prochain tour, ce qui consomme plus de quota. Changer de modèle ou d'effort de raisonnement peut affecter le cache, tout comme activer le mode Fast de Claude pour la première fois.",
);
const CHANGE: Text = Text("Change", "Changer");
const KEEP: Text = Text("Keep as is", "Garder le réglage");
const STAY: Text = Text("Stay on {}", "Rester sur {}");

/// A shorter conversation costs little to read again.
const LONG: u64 = 100_000;
/// Past this, a conversation holds far more than a new session is told.
const FAR: u64 = 200_000;
/// How long a provider remembers, in milliseconds.
const REMEMBERS: i64 = 3_600_000;

/// What a choice does to the conversation that takes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Risk {
    None,
    /// The whole of it is read again, at the price of what is new.
    Cache,
    /// The other account may know nothing of it: the core says.
    Session,
}

/// A choice that waits for the person.
#[derive(Clone, Debug)]
pub struct Change {
    pub thread: ThreadId,
    pub choice: Choice,
    pub tokens: u64,
    /// The other account begins a new session.
    pub fresh: bool,
}

#[derive(Clone, Debug)]
pub enum Wish {
    Ask(Change),
    /// Whether the other account knows the conversation: it is refused if it no longer does.
    Take(ThreadId, Choice, bool),
    Leave,
}

impl Risk {
    pub fn of(store: &Store, thread: &Thread, choice: &Choice, now: Time) -> Self {
        let was = choices::of(thread);
        let Some(read) = thread.context.as_ref().filter(|_| was.provider_id == choice.provider_id) else {
            return Self::None;
        };
        if was.account_id != choice.account_id {
            return if read.tokens > FAR { Self::Session } else { Self::None };
        }
        if read.tokens <= LONG || now.0 - read.at.0 >= REMEMBERS {
            return Self::None;
        }
        let speed = |choice: &Choice| choice.speed.clone().flatten();
        let agent = store.provider(&was.provider_id).map_or("", |agent| &agent.protocol);
        let costs = match agent {
            _ if was.model != choice.model || was.effort != choice.effort => true,
            _ if speed(&was) == speed(choice) => false,
            "codex-appserver" => false,
            "claude-sdk" => speed(choice).as_deref() == Some("fast"),
            _ => true,
        };
        if costs { Self::Cache } else { Self::None }
    }
}

impl Change {
    /// Draws the question over the window.
    pub(super) fn show(&self, ui: &Ui, view: &View) -> Option<Wish> {
        // The card that it was chosen in is behind the question.
        Popup::close_all(ui.ctx());
        let (set, words, agent) = (view.set, view.set.words, view.store.agent(&self.choice.provider_id));
        let take = Wish::Take(self.thread, self.choice.clone(), false);
        let tokens = words.measured(Measure::Tokens, self.tokens as f64);
        let (said, yes, no) = if self.fresh {
            let said = (words.fill(SWITCH_TO, agent), words.fill(SWITCH_KEEPS, agent));
            (said, words.say(SWITCH), words.fill(STAY, agent))
        } else {
            ((words.fill(TITLE, tokens), words.say(BODY).into()), words.say(CHANGE), words.say(KEEP).into())
        };
        let answers = [(yes, Look::Primary, take), (&*no, Look::Outline, Wish::Leave)];
        question::show(ui, set, "change", said, |_| {}, &answers).map(|wish| wish.unwrap_or(Wish::Leave))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::AccountId;
    use serde_json::json;

    #[test]
    fn what_has_a_long_conversation_read_again_is_asked_about() {
        let thread = |tokens: u64, at: i64| -> Thread {
            serde_json::from_value(json!({
                "id": ThreadId::new(), "projectId": null, "title": "Long", "titleSource": "user", "providerId": "echo",
                "accountId": AccountId::new(), "permissionMode": "default", "cwd": "/", "status": "idle",
                "unread": false, "archived": false, "pinned": false, "createdAt": 0, "updatedAt": 0,
                "model": "one", "context": { "tokens": tokens, "window": 1_000_000, "at": at },
            }))
            .expect("a conversation")
        };
        let (store, now) = (Store::default(), Time(REMEMBERS));
        let other = |thread: &Thread| Choice { model: Some("two".into()), ..choices::of(thread) };
        let away = |thread: &Thread| Choice { account_id: AccountId::new(), ..other(thread) };
        let risk = |thread: &Thread, choice: Choice| Risk::of(&store, thread, &choice, now);

        let long = thread(LONG + 1, 1);
        assert_eq!(risk(&long, other(&long)), Risk::Cache);
        assert_eq!(risk(&long, choices::of(&long)), Risk::None, "nothing changed");
        assert_eq!(risk(&long, away(&long)), Risk::None, "another account had none of it");
        let short = thread(LONG, 1);
        assert_eq!(risk(&short, other(&short)), Risk::None);
        let old = thread(LONG + 1, 0);
        assert_eq!(risk(&old, other(&old)), Risk::None, "forgotten already");
        let far = thread(FAR + 1, 0);
        assert_eq!(risk(&far, away(&far)), Risk::Session);
        let agent = Choice { provider_id: "pi".into(), ..away(&far) };
        assert_eq!(risk(&far, agent), Risk::None, "asked where it was chosen");
    }
}
