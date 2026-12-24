//! The mail of a mochi, from a Google that is played: what its person agrees to, what wakes it, and what never does.

pub mod google;
mod reading;
mod setup;
mod sorting;

use crate::{
    core::{Core, Folder, PATIENCE},
    mochis::{born, snapshot, until, woken},
};
use api::{
    MailboxId, MochiId, ThreadId,
    mails::{Access, Connect, Connecting, Mailbox},
    mochis::Snapshot,
    triggers::{Save, Trigger},
    turns::Operation,
};
use google::Google;
use serde_json::{Value, json};
use std::time::Duration;
use tokio::time::{sleep, timeout};

fn the(shown: &Snapshot, id: MailboxId) -> Mailbox {
    shown.mailboxes.iter().find(|mailbox| mailbox.id == id).unwrap().clone()
}

/// A person begins to sign in to a mailbox. Google sends them back to a port that it was told before, and another test
/// may have that one for a moment.
async fn begun(core: &Core, asked: Value) -> Connecting {
    let begins = async {
        loop {
            match core.attempt::<Connect>(asked.clone()).await {
                Ok(connecting) => return connecting,
                Err(why) => assert!(why.message.contains("is taken by another program"), "{}", why.message),
            }
            sleep(Duration::from_millis(100)).await;
        }
    };
    timeout(PATIENCE, begins).await.expect("the port is free again")
}

/// The page where a person signs in to a mailbox again.
async fn page(core: &Core, mailbox: MailboxId) -> String {
    begun(core, json!({ "mailboxId": mailbox })).await.url.unwrap()
}

async fn until_is(core: &mut Core, id: MailboxId, access: Access) -> Mailbox {
    the(&until(core, |shown| the(shown, id).status == access).await, id)
}

/// A mochi with a mailbox, and what it is told of it.
struct Reader {
    core: Core,
    mochi: MochiId,
    thread: ThreadId,
    mailbox: MailboxId,
}

impl Reader {
    /// One whose person connected a mailbox. No trigger reads it yet.
    async fn new(google: &Google, folder: &Folder) -> Self {
        let mut core = google.core(folder).await;
        let (mochi, thread) = born(&mut core, folder, "Pixel").await;
        let mailbox = google.connect(&mut core, mochi).await;
        Self { core, mochi, thread, mailbox }
    }

    async fn trigger(&self, own: Value) -> Trigger {
        let mut source = json!({ "kind": "mail", "mailboxId": self.mailbox, "filter": "all" });
        source.as_object_mut().unwrap().extend(own.as_object().unwrap().clone());
        let value = json!({ "agentId": self.mochi, "name": "Inbox", "prompt": "/slow 0\n/say [quiet] Seen.",
            "enabled": true, "cooldownSeconds": 1, "source": source });
        self.core.ask::<Save>(json!({ "value": value })).await.trigger
    }

    async fn is(&self) -> Mailbox {
        the(&snapshot(&self.core).await, self.mailbox)
    }

    /// What the next event has it told, and the event.
    async fn told(&mut self) -> (String, Value) {
        let said = woken(&mut self.core, self.thread, Operation::Event).await.1;
        let event = said.lines().find(|line| line.starts_with("\"{")).unwrap_or_else(|| panic!("no event: {said}"));
        let event = serde_json::from_str::<String>(event).unwrap();
        (said, serde_json::from_str(&event).unwrap())
    }

    /// The mails it is told of next, by their subjects.
    async fn hears(&mut self) -> Vec<String> {
        let mails = self.told().await.1["mails"].take();
        let mails = mails.as_array().unwrap().iter();
        mails.map(|mail| mail["subject"].as_str().unwrap().to_string()).collect()
    }

    /// The core goes away, something happens, and it comes back.
    async fn after(self, google: &Google, folder: &Folder, change: impl FnOnce()) -> Self {
        self.core.crash().await;
        change();
        Self { core: google.core(folder).await, ..self }
    }
}
