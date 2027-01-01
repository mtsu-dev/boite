//! How a mochi comes to read mail: what its person agrees to, and what nobody else can do about it.

use super::{
    Reader,
    google::{Google, SECRET, client},
    page, the, until_is,
};
use crate::{
    browser::{Typed, serve, start_with},
    core::{Core, Folder, commands},
    mochis::{born, snapshot, woken},
    mochis_cards::{choose, next},
    mochis_triggers::run,
    team::only_echo,
};
use api::{
    ById, Empty, MailboxId, ThreadId,
    mails::{Access, Client, Connect, GiveClient, ProposePlan, Proposed},
    mcp,
    questions::{Asked, Question},
    triggers::Save,
    turns::Operation,
};
use serde_json::{Value, json};

const GRANTS: &str = "grant_type=authorization_code";

/// The card that a command of a mochi shows its person, and what the mochi reads meanwhile.
async fn card(core: &mut Core, thread: ThreadId, command: &str) -> (Question, String) {
    core.heard();
    let turn = core.prompt(thread, &format!("/slow 0\n/run boite mochi {command}")).await;
    let question = core.hear::<Asked>(|asked| asked.0.thread_id == thread).await.0;
    core.finished(turn.id).await;
    (question, core.last_words(thread).await)
}

/// The mochi asks for a trigger, and its person says Go.
async fn agreed(core: &mut Core, thread: ThreadId, plan: Value) -> (Question, MailboxId) {
    let (question, _) = card(core, thread, &format!("mail plan {plan}")).await;
    choose(core, thread, question.id, "go").await;
    let told = next(core, thread).await;
    assert!(told.contains(&format!("Go ({}), once, for exactly the lines of this card", question.id)), "{told}");
    let mailbox = question.decision.as_ref().unwrap().mail.as_ref().unwrap().mailbox_id;
    (question, mailbox)
}

fn holds(said: &str, expected: &[&str]) {
    for expected in expected {
        assert!(said.contains(expected), "{expected}: {said}");
    }
}

#[tokio::test]
async fn a_mochi_reads_mail_once_its_person_agreed_twice() {
    let (google, folder) = (Google::open().await, Folder::new());
    let mut core = google.core(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let plan = json!({ "name": "Inbox", "prompt": "Look.", "filter": "no-bulk", "cooldownSeconds": 120 });
    let (question, _) = card(&mut core, thread, &format!("mail plan {plan}")).await;
    let decision = question.decision.clone().unwrap();
    assert_eq!(
        decision.lines,
        [
            "In your Google account: a Google Cloud project with the Gmail and Gmail MCP APIs on, and a Web OAuth client for an AI agent in Personal mode, made in Boite's browser under Google's terms",
            "Gmail in MCP Servers, off for your conversations; read-only (gmail.readonly): no sending, no deleting, no labels",
            "Mailbox: the Google account you pick on Google's page, from the card that follows",
            "Mail trigger \"Inbox\": every mail but Gmail's Promotions, spam, trash, drafts and what the mailbox sends, at most one wake every 2 min",
            "Its prompt (5 characters): \"Look.\"",
            "No sorting: each mail wakes the mochi",
        ]
    );
    let id = decision.mail.unwrap().mailbox_id;
    let said = core.answer(thread, &commands([format!("ask withdraw {}", question.id)])).await;
    holds(&said, &["is not a card of boite ask"]);

    // Nothing is made before the Go, and the Go covers what its card showed.
    let source = |filter: &str| json!({ "kind": "mail", "mailboxId": id, "filter": filter });
    let trigger = |prompt: &str| {
        let own = json!({ "name": "Inbox", "prompt": prompt, "cooldownSeconds": 120, "source": source("no-bulk") });
        format!("mochi trigger {own}")
    };
    let lines = [trigger("Look."), format!("mochi mail connect {id}"), format!("mochi mail client {id}")];
    let said = core.answer(thread, &commands(lines)).await;
    let only_after = "a mochi creates a Mail trigger only after the user answered Go on its plan card";
    holds(
        &said,
        &[
            only_after,
            "ask for access after the user answered Go on your plan card",
            "after the user answered Go on a plan card that creates the client",
        ],
    );
    assert!(core.call::<mcp::List>(Empty {}).await.servers.is_empty());
    choose(&core, thread, question.id, "go").await;
    next(&mut core, thread).await;
    let said = core.answer(thread, &commands([trigger("Look.More."), trigger("Look."), trigger("Look.")])).await;
    holds(&said, &["with exactly the prompt, filter, sort and cooldown its card showed", only_after]);
    let made = snapshot(&core).await.triggers;
    assert_eq!((made.len(), &*made[0].own.prompt), (1, "Look."));
    let edit = json!({ "id": made[0].id, "prompt": "Look.Shortly.", "source": source("all") });
    let said = run(&mut core, thread, &format!("trigger {edit}")).await;
    assert_eq!(snapshot(&core).await.triggers[0].own.prompt, "Look.Shortly.", "{said}");

    // It hears what the client has to name. Its person makes one, so that it hands over none.
    let said = run(&mut core, thread, &format!("mail client {id}")).await;
    let server = core.call::<mcp::List>(Empty {}).await.servers.remove(0);
    let redirect = core.call::<mcp::Standing>(ById { id: server.id.clone() }).await.redirect_uri.unwrap();
    assert!(redirect.ends_with("/callback") && said.contains(&redirect), "{said}");
    assert_eq!((&*server.name, server.enabled), ("Gmail", false));
    core.ask::<GiveClient>(json!({ "mailboxId": id, "client": client() })).await;
    let said = run(&mut core, thread, &format!("mail client {id}")).await;
    assert!(said.contains("the Gmail connector \"Gmail\" already holds a client"), "{said}");

    let (question, said) = card(&mut core, thread, &format!("mail connect {id}")).await;
    let options: Vec<_> = question.options.iter().map(|option| &*option.label).collect();
    assert_eq!((&*question.text, &*options, question.allow_text), ("Connect your mailbox", &["Not now"][..], false));
    assert_eq!(question.mail_access.unwrap().agent_id, mochi, "{said}");
    let lines = [format!("answer {thread} {} later", question.id), format!("mochi mail connect {id}")];
    let said = core.answer(thread, &commands(lines)).await;
    assert!(said.contains("the access card for this mailbox is still open") && !said.contains("answered: "), "{said}");
    choose(&core, thread, question.id, "later").await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("Not now: the mailbox stays unconnected."), "{told}");
    card(&mut core, thread, &format!("mail connect {id}")).await;
    let page = page(&core, id).await;
    google.signs_in(&page).await;
    let told = next(&mut core, thread).await;
    assert!(told.contains("Connected through Gmail. Boite reads the mailbox read-only"), "{told}");
    assert!(!page.contains(SECRET) && page.contains(client()["clientId"].as_str().unwrap()), "{page}");

    google.goes_by().await;
    google.comes("The first", json!({}));
    let (_, told) = woken(&mut core, thread, Operation::Event).await;
    assert!(told.contains("Look.Shortly.") && told.contains("The first"), "{told}");
    core.stop().await;
}

/// The mochi made a client in the browser, whose file holds a secret.
#[tokio::test]
async fn a_client_file_goes_to_boite_and_no_agent_reads_it() {
    let (google, folder) = (Google::open().await, Folder::new());
    let Some(mut core) = start_with(&folder, [("BOITE_WEB", google.site.address.clone())]).await else { return };
    only_echo(&core).await;
    let (_, thread) = born(&mut core, &folder, "Pixel").await;
    let plan = json!({ "name": "Inbox", "prompt": "Look.", "filter": "all" });
    let (_, id) = agreed(&mut core, thread, plan).await;
    let typed = Typed { folder: &folder, thread };
    typed.say(&["open", "-q", &format!("{}/around", serve())]).await;
    let client = async || {
        let file = typed.downloads("Client").await;
        typed.say(&["download", "wait", &file]).await;
        file
    };

    // Its person was faster, and what they gave stays.
    let file = client().await;
    core.ask::<GiveClient>(json!({ "mailboxId": id, "client": self::client() })).await;
    let said = run(&mut core, thread, &format!("mail client {id} {file}")).await;
    assert!(said.contains("already holds a client") && said.contains("the download was deleted"), "{said}");
    assert_eq!(typed.say(&["downloads"]).await, "no download in this conversation");
    let server = the(&snapshot(&core).await, id).server_id.unwrap();
    core.call::<mcp::Remove>(ById { id: server }).await;
    until_is(&mut core, id, Access::Waiting).await;

    // The Go still covers one, and no other after it.
    let file = client().await;
    let said = run(&mut core, thread, &format!("mail client {id} {file}")).await;
    assert!(the(&snapshot(&core).await, id).has_client && !said.contains("GOCSPX"), "{said}");
    assert_eq!(typed.say(&["downloads"]).await, "no download in this conversation");
    let file = client().await;
    let said = run(&mut core, thread, &format!("mail client {id} {file}")).await;
    assert!(said.contains("a mochi hands over a client file once"), "{said}");
    let page = page(&core, id).await;
    assert!(page.contains("client_id=1234567890-abcdefgh12345678"), "{page}");
    core.stop().await;
}

#[tokio::test]
async fn where_somebody_is_signed_in_one_card_is_enough_once() {
    let (google, folder) = (Google::open().await, Folder::new());
    let Reader { mut core, .. } = Reader::new(&google, &folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Bea").await;
    let plan = json!({ "name": "Inbox", "prompt": "Look.", "filter": "all" });
    let (question, id) = agreed(&mut core, thread, plan).await;
    assert_eq!(
        question.decision.unwrap().lines[..3],
        [
            "The Google OAuth client the Gmail connector already holds: nothing new in your Google account",
            "Your Gmail connector \"Gmail\", read-only (gmail.readonly): no sending, no deleting, no labels",
            "Mailbox: the Google account it is signed in to, already connected",
        ]
    );
    let lines = [format!("mochi mail client {id}"), format!("mochi mail connect {id}")];
    let said = core.answer(thread, &commands(lines)).await;
    assert!(said.contains("a plan card that creates the client"), "{said}");
    let mailbox = the(&snapshot(&core).await, id);
    assert_eq!((mailbox.status, mailbox.agent_id), (Access::Connected, mochi));
    assert_eq!(snapshot(&core).await.profiles.len(), 2);

    let said = run(&mut core, thread, &format!("mail disconnect {id}")).await;
    holds(&said, &[r#"{"mailbox":{"#]);
    card(&mut core, thread, &format!("mail connect {id}")).await;
    let server = the(&snapshot(&core).await, id).server_id.unwrap();
    let state = core.call::<mcp::Standing>(ById { id: server.clone() }).await.state;
    assert_eq!(state, mcp::SignInState::Connected, "the server stays signed in");
    // Nothing but its person connects it, whatever becomes of the server.
    core.ask::<mcp::Toggle>(json!({ "id": server, "enabled": true })).await;
    assert_eq!(the(&snapshot(&core).await, id).status, Access::Waiting);
    let connected = core.ask::<Connect>(json!({ "mailboxId": id })).await;
    assert_eq!((connected.url, connected.mailbox.status), (None, Access::Connected));
    let told = next(&mut core, thread).await;
    assert!(told.contains("Connected through Gmail."), "{told}");
    assert_eq!(google.site.asked(GRANTS).len(), 1);
    core.stop().await;
}

#[tokio::test]
async fn nobody_but_a_mochi_and_its_person_touches_its_mail() {
    let (google, folder) = (Google::open().await, Folder::new());
    let mut it = Reader::new(&google, &folder).await;
    let trigger = it.trigger(json!({})).await;
    let (bea, other) = born(&mut it.core, &folder, "Bea").await;
    let plain = it.core.thread(&folder).await.id;
    it.core.subscribe(plain).await;
    let id = it.mailbox;
    let steal = json!({ "name": "Steal", "prompt": "Look.",
        "source": { "kind": "mail", "mailboxId": id, "filter": "all" } });
    let lines = ["connect", "disconnect", "client"].map(|verb| format!("mochi mail {verb} {id}"));
    let more = [format!("mochi trigger {steal}"), format!("mochi untrigger {}", trigger.id)];
    let said = it.core.answer(other, &commands(lines.iter().chain(&more))).await;
    assert_eq!(said.matches("is not one of Bea's mailboxes").count(), 3, "{said}");
    holds(&said, &["source.mailboxId: expected a mailbox of Bea", "boite mochi triggers lists yours"]);

    let plan = json!({ "threadId": plain, "name": "Inbox", "prompt": "Look.", "filter": "all" });
    let refused = it.core.refused::<ProposePlan>(plan).await;
    holds(&refused.message, &["only a mochi sets up its own Mail trigger"]);
    assert_eq!(refused.data.unwrap()["field"], "threadId");
    let said = it.core.answer(plain, &commands([format!("mochi mail connect {id}")])).await;
    assert!(!said.contains("mailbox\":"), "{said}");
    // The owner does not give it to another mochi either.
    let value = json!({ "agentId": bea, "name": "Steal", "prompt": "Look.", "enabled": true, "cooldownSeconds": 1,
        "source": steal["source"] });
    let refused = it.core.refused::<Save>(json!({ "value": value })).await;
    assert_eq!(refused.data.unwrap()["field"], "source.mailboxId");
    let shown = snapshot(&it.core).await;
    assert_eq!((the(&shown, id).status, shown.triggers.len()), (Access::Connected, 1));
    it.core.stop().await;
}

/// What the form of a trigger reads in a refusal, to show it where it belongs.
#[tokio::test]
async fn a_refusal_says_which_field_of_the_form_it_is_about() {
    let (google, folder) = (Google::open().await, Folder::new());
    let mut core = google.core(&folder).await;
    let (mochi, thread) = born(&mut core, &folder, "Pixel").await;
    let (id, secret) = (client()["clientId"].clone(), "too short");
    for (client, begins) in [
        (json!({ "clientId": "mine", "clientSecret": SECRET }), "client.clientId:"),
        (json!({ "clientId": id, "clientSecret": secret }), "client.clientSecret:"),
    ] {
        let refused = core.refused::<Connect>(json!({ "agentId": mochi, "client": client })).await;
        assert!(refused.message.starts_with(begins) && !refused.message.contains(secret), "{}", refused.message);
        assert_eq!((refused.code, &refused.data.unwrap()["field"]), (api::code::INVALID_PARAMS, &json!("client")));
    }
    assert!(snapshot(&core).await.mailboxes.is_empty());
    let refused = core.refused::<Connect>(json!({ "agentId": mochi })).await.data.unwrap();
    let redirect = core.call::<mcp::Standing>(ById { id: "gmail".into() }).await.redirect_uri.unwrap();
    assert_eq!((&refused["field"], &refused["redirectUri"]), (&json!("client"), &json!(redirect)));
    assert_eq!(refused["mailboxId"], json!(snapshot(&core).await.mailboxes[0].id));

    let id = google.connect(&mut core, mochi).await;
    let mut it = Reader { core, mochi, thread, mailbox: id };
    let trigger = it.trigger(json!({})).await;
    let again = json!({ "id": trigger.id, "expectedRevision": trigger.revision, "value": trigger.own });
    let now = it.core.ask::<Save>(again.clone()).await.trigger.revision;
    let refused = it.core.refused::<Save>(again).await.data.unwrap();
    assert_eq!((&refused["kind"], &refused["expectedRevision"]), (&json!("trigger"), &json!(now)));

    // A mochi has three mailboxes at most.
    for _ in 0..2 {
        let connected = it.core.ask::<Connect>(json!({ "agentId": mochi })).await;
        until_is(&mut it.core, connected.mailbox.id, Access::Connected).await;
    }
    let refused = it.core.refused::<Connect>(json!({ "agentId": mochi })).await;
    assert!(refused.message.contains("a mochi holds at most 3 mailboxes"), "{}", refused.message);
    let Proposed { mailbox, client, .. } = it
        .core
        .ask::<ProposePlan>(json!({ "threadId": thread, "name": "Two", "prompt": "Look.", "filter": "all" }))
        .await;
    assert_eq!((mailbox.id, client), (id, Client::Existing), "a plan is about one that is read already");
    it.core.stop().await;
}
