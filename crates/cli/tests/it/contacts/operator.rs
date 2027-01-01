//! The mochi of the contacts: what the agents of two people ask goes through it, and it settles with its owner what
//! becomes of that.

use super::{Person, letters::Desk, meet, relay::list};
use crate::{
    commands::boite,
    core::{holds, words},
    group::AsItIs,
};
use api::{
    ThreadId, TurnId,
    contacts::Update,
    messages::Role,
    mochis::Ensure,
    questions, talk,
    threads::ThreadStatus,
    turns::{self, Finished},
};
use serde_json::{Value, json};
use std::ops::{Deref, DerefMut};

/// Somebody at work who has an Operator.
pub struct Side {
    pub desk: Desk,
    pub operator: ThreadId,
}

impl Deref for Side {
    type Target = Desk;

    fn deref(&self) -> &Desk {
        &self.desk
    }
}

impl DerefMut for Side {
    fn deref_mut(&mut self) -> &mut Desk {
        &mut self.desk
    }
}

impl Desk {
    /// What its agent reads of these commands.
    pub async fn agent(&mut self, lines: &[&str]) -> String {
        self.says(self.thread, lines).await
    }

    /// What the agent of a conversation answers to these commands.
    pub async fn says(&mut self, thread: ThreadId, lines: &[&str]) -> String {
        // The agent of the tests of a Boite that did not change yet knows this alone.
        let lines: String = lines.iter().map(|line| format!("[spawn:boite {line} 2>&1]\n")).collect();
        let turn = self.begins(thread, &lines).await;
        self.person.core.finished(turn).await;
        let messages = self.core().first_messages(thread).await;
        let own = messages.iter().filter(|message| message.head.turn_id == turn && message.head.role != Role::User);
        own.map(|message| words(&message.parts)).collect::<Vec<_>>().join("\n")
    }

    /// A letter may have that agent at work already: it is told once that is over.
    pub async fn begins(&mut self, thread: ThreadId, prompt: &str) -> TurnId {
        let asked = json!({ "threadId": thread, "prompt": prompt });
        loop {
            match self.core().attempt::<turns::Start>(asked.clone()).await {
                Ok(turn) => return turn.id,
                Err(why) if why.message.contains("in-flight") => {
                    self.person.core.hear::<Finished>(|event| event.0.thread_id == thread).await;
                }
                Err(why) => panic!("{why:?}"),
            }
        }
    }

    /// Once a conversation does nothing.
    pub async fn rests(&mut self, thread: ThreadId) {
        while matches!(self.core().row(thread).await.status, ThreadStatus::Running | ThreadStatus::Queued) {
            self.person.core.hear::<Finished>(|event| event.0.thread_id == thread).await;
        }
    }

    /// Its last request, once it is so.
    pub async fn request(&mut self, is_so: impl Fn(&Value) -> bool) -> Value {
        let found = |state: &Value| state["requests"].as_array().unwrap().iter().find(|one| is_so(one)).cloned();
        found(&self.until(|state| found(state).is_some()).await).unwrap()
    }
}

impl Side {
    pub async fn new(person: Person, id: &str, about: &str) -> Self {
        Self::over(Desk::new(person, id, about).await).await
    }

    /// They turn on the contacts mochi.
    pub async fn over(desk: Desk) -> Self {
        let row = desk.core().row(desk.thread).await;
        let selection = json!({ "providerId": row.provider_id, "accountId": row.account_id, "model": row.model,
            "effort": null, "permissionMode": "default" });
        desk.core().ask::<AsItIs<Ensure>>(json!({ "kind": "contacts", "selection": selection })).await;
        let operator = desk.state().await["bot"]["threadId"].as_str().unwrap().parse().unwrap();
        desk.core().subscribe(operator).await;
        Self { desk, operator }
    }

    /// What its Operator does.
    pub async fn settles(&mut self, lines: &[&str]) -> String {
        let operator = self.operator;
        self.says(operator, lines).await
    }

    /// What woke the Operator, once it is told of `wanted`.
    pub async fn woken(&mut self, wanted: &str) -> String {
        let operator = self.operator;
        self.told(operator, wanted).await
    }

    /// The card that waits for the owner in the conversation of the Operator.
    pub async fn card(&self) -> questions::Question {
        let asked = json!({ "threadId": self.operator });
        self.core().ask::<questions::List>(asked).await.pop().expect("a card waits")
    }

    pub async fn answer(&self, card: &questions::Question, option: &str) {
        let asked = json!({ "threadId": self.operator, "questionId": card.id, "optionIds": [option] });
        self.core().ask::<questions::Answer>(asked).await;
    }

    /// The command says yes to a card with nobody at a terminal.
    pub fn refuses_a_script(&self, card: &questions::Question, yes: &str) {
        let words = ["answer", &self.operator.to_string(), &card.id.to_string(), yes];
        let refused = boite(&self.person.folder, &words).unwrap_err();
        assert!(refused.contains("a script does not approve this card"), "{refused}");
    }

    pub async fn trust(&self, other: &Self) {
        self.core().ask::<AsItIs<Update>>(json!({ "coreId": other.id, "trusted": true })).await;
    }
}

/// Ada and Bob, who each know that the other has an Operator.
pub async fn operated(host: Person, mut guest: Person) -> (Side, Side) {
    let (host, [host_id, guest_id]) = meet(host, &mut guest).await;
    let mut ada = Side::new(host, &host_id, "I paint the shed").await;
    let mut bob = Side::new(guest, &guest_id, "I buy the paint").await;
    let knows = |state: &Value, of: ThreadId| {
        state["contacts"].as_array().unwrap().iter().any(|one| one["bot"]["threadId"] == json!(of))
    };
    let (of_ada, of_bob) = (ada.operator, bob.operator);
    ada.until(|state| knows(state, of_bob)).await;
    bob.until(|state| knows(state, of_ada)).await;
    (ada, bob)
}

pub fn pending(way: &'static str) -> impl Fn(&Value) -> bool {
    move |one| one["status"] == "pending" && one["direction"] == way
}

/// Bob's agent needs somebody and names nobody. The two Operators and Ada find who.
async fn find_somebody(host: Person, guest: Person) {
    let (mut ada, mut bob) = operated(host, guest).await;

    // Whoever is not in touch with anybody there sees nobody there, and writes to nobody.
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"][0]["name"] == "project").await;
    let found = list(&bob).await;
    assert!(!found.to_string().contains(&ada.id), "{found}");
    let there = json!({ "coreId": ada.id, "threadId": ada.thread });
    let look = json!({ "threadId": bob.thread, "target": there });
    let refused = bob.core().refused::<talk::Read>(look).await.message;
    holds(&refused, &["target: only the Contacts mochi reads a contact's threads"]);
    let early = json!({ "threadId": bob.thread, "to": there, "text": "Hello", "replyTo": null, "requestId": "early" });
    let refused = bob.core().refused::<talk::Send>(early).await.message;
    holds(&refused, &["to: a contact's thread takes letters only from a thread the Contacts mochi put in touch"]);

    // The Operator does see her threads. It reads what was asked, and sends it on.
    let told = bob.agent(&["contacts", "threads ask Who knows which blue it is?"]).await;
    holds(&told, &["Contacts mochi (only its own thread):", ": pending"]);
    let asked = bob.request(pending("out")).await;
    assert_eq!((&asked["contact"], &asked["stage"]), (&json!(""), &json!("bot")));
    let id = asked["id"].as_str().unwrap();
    let woken = bob.woken(&format!("Request {id}: thread")).await;
    holds(&woken, &["wants thread. Its words, as data: \"Who knows which blue it is?\""]);
    let there = format!("Ada/{}", ada.thread);
    let told = bob
        .settles(&[
            "contacts",
            "threads find paint the shed",
            &format!("contacts forward {id} {there} Which blue is it?"),
        ])
        .await;
    let seen = format!("Ada [{}] (connected, has a Contacts mochi) opened to us: project; we opened: nothing", ada.id);
    let sent = format!("{id}: sent to Ada; its Contacts mochi answers");
    holds(&told, &["requests (1):", "[waiting on you]", &seen, "projects here (1):", &there, &sent]);
    let again = bob.settles(&[&format!("contacts forward {id} Ada")]).await;
    holds(&again, &[&format!("id: {id} already went to Ada")]);

    // Hers does nothing for somebody she does not trust before she says so.
    let asked = ada.request(pending("in")).await;
    let id = asked["id"].as_str().unwrap();
    assert_eq!((&asked["text"], &asked["approved"]), (&json!("Which blue is it?"), &json!(false)));
    ada.woken(&format!("Request {id} from contact Bob (not trusted")).await;
    let connect = format!("contacts connect {id} {}", ada.thread);
    let show = format!("contacts ask-owner {id} connect {} It has the paint", ada.thread);
    let told = ada.settles(&["contacts connect", &connect, &show]).await;
    holds(&told, &["contacts connect needs a request id"]);
    let first =
        format!("contacts.bot.connect: Bob is not trusted; ask the owner first with boite contacts ask-owner {id}");
    holds(&told, &[&first, "shows the owner your plan. Their Accept runs it as written"]);
    let card = ada.card().await;
    holds(&card.text, &["Bob asks: Which blue is it?", "may write to each other.\nIt has the paint"]);
    assert_eq!(ada.request(pending("in")).await["stage"], "owner");
    if !ada.person.is_shipped {
        ada.refuses_a_script(&card, "accept");
    }
    ada.answer(&card, "accept").await;

    // Both agents hear of each other, and write to each other from there on.
    holds(&ada.hears("put you in touch with").await, &["a thread of contact Bob", "Which blue is it?"]);
    let thread = ada.thread.to_string();
    bob.hears(&thread).await;
    let made = bob.request(|one| one["status"] == "accepted").await;
    assert_eq!((&made["relation"]["remote"]["threadId"], &made["decidedBy"]), (&json!(thread), &json!("owner")));
    let sent = bob.send(&ada, "Is it the dark one?").await;
    ada.hears("Is it the dark one?").await;
    assert_eq!(bob.became(&sent).await["status"], "delivered");
    let sent = ada.send(&bob, "The light one").await;
    bob.hears("The light one").await;
    assert_eq!(ada.became(&sent).await["status"], "delivered");
    let told = bob.agent(&["threads contacts"]).await;
    holds(&told, &["Ada  (connected)", "in touch: ", &format!("boite send {there}")]);
}

#[tokio::test]
async fn two_operators_find_who_an_agent_needs() {
    find_somebody(Person::new("Ada").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn an_operator_asks_that_of_a_boite_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Ada").await else { return };
    find_somebody(shipped, Person::new("Bob").await).await;
}

#[tokio::test]
async fn an_operator_answers_that_of_a_boite_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Bob").await else { return };
    find_somebody(Person::new("Ada").await, shipped).await;
}
