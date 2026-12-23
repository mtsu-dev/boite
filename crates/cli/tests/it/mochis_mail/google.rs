//! Google, played: one signs in there with a client that its person made, and its Gmail has the two tools that Boite
//! uses, over mails that a test puts in.

use crate::{
    core::{Core, Folder},
    mcp::site::{Asked, Said, Site, get, result},
    mochis::count,
};
use api::{MailboxId, MochiId, Time, mails};
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

pub const SECRET: &str = "GOCSPX-of-a-made-up-client";
pub const SEARCH: &str = "search_threads";
pub const READ: &str = "get_message";

pub fn client() -> Value {
    json!({ "clientId": "123456789012-abcdefgh12345678.apps.googleusercontent.com", "clientSecret": SECRET })
}

#[derive(Default)]
struct Held {
    mails: Vec<Value>,
    withheld: Value,
    /// It gave so many tokens, and takes the last one unless that is over.
    given: usize,
    is_over: bool,
    is_revoked: bool,
    is_busy: bool,
}

pub struct Google {
    pub site: Site,
    held: Arc<Mutex<Held>>,
}

impl Google {
    pub async fn open() -> Self {
        let held = Arc::<Mutex<Held>>::default();
        let plays = held.clone();
        Self { site: Site::open(move |asked| answer(asked, &mut plays.lock().unwrap())).await, held }
    }

    /// A core that has all of the internet played, and looks at its mailboxes all the time.
    pub async fn core(&self, folder: &Folder) -> Core {
        self.core_with(folder, []).await
    }

    pub async fn core_with(&self, folder: &Folder, own: impl IntoIterator<Item = (&str, String)>) -> Core {
        let web = [("BOITE_WEB", self.site.address.clone()), ("BOITE_MAIL_PACE", "20".into())];
        let core = Core::start_with(folder, web.into_iter().chain(own)).await;
        // Once it is settled, it stays so for the next core.
        if count(folder, "SELECT count(*) FROM threads") == 0 {
            crate::team::only_echo(&core).await;
        }
        core
    }

    /// A mail comes to the mailbox, after those before it.
    pub fn comes(&self, subject: &str, own: Value) {
        let mut held = self.held.lock().unwrap();
        let last = held.mails.iter().map(received).max().unwrap_or(0);
        let id = own["id"].as_str().map_or_else(|| format!("m-{}", held.mails.len() + 1), str::to_string);
        let at = own["at"].as_i64().unwrap_or(Time::now().0.max(last + 1));
        let mut mail = json!({ "id": id, "threadId": id, "sender": "ada@example.invalid", "subject": subject,
            "toRecipients": ["me@example.invalid"], "plaintextBody": "A short mail.", "labelIds": ["INBOX"],
            "date": Time(at).iso(), "internalDate": at.to_string(),
            "viewUrl": format!("https://mail.google.com/mail/u/0/#all/{id}") });
        mail.as_object_mut().unwrap().extend(own.as_object().cloned().unwrap_or_default());
        held.mails.push(mail);
    }

    pub fn withholds(&self, reasons: Value) {
        self.held.lock().unwrap().withheld = reasons;
    }

    pub fn is_busy(&self, is: bool) {
        self.held.lock().unwrap().is_busy = is;
    }

    /// The last token it gave is over. It gives another, unless its person took all of it back.
    pub fn ends_token(&self, is_revoked: bool) {
        let mut held = self.held.lock().unwrap();
        (held.is_over, held.is_revoked) = (true, is_revoked);
    }

    /// The browser of a person goes through the page of Google, and back to Boite.
    pub async fn signs_in(&self, page: &str) {
        let field = |name: &str| {
            let after = page.split_once(&format!("{name}=")).unwrap_or_else(|| panic!("no {name}: {page}")).1;
            after.split('&').next().unwrap().to_string()
        };
        assert!(page.starts_with("https://accounts.google.com/in?"), "{page}");
        assert_eq!(field("scope"), "https%3A%2F%2Fwww.googleapis.com%2Fauth%2Fgmail.readonly", "it only reads");
        assert_eq!((&*field("access_type"), &*field("prompt")), ("offline", "consent"));
        let back = field("redirect_uri").replace("%3A", ":").replace("%2F", "/");
        assert_eq!(get(&format!("{back}?code=c&state={}", field("state"))).await, 200);
    }

    /// Two more checks go by, and with them the first one whole.
    pub async fn goes_by(&self) {
        self.site.until(SEARCH, self.site.asked(SEARCH).len() + 2).await;
    }

    /// The mails that Boite read, in their order.
    pub fn read(&self) -> Vec<String> {
        let asked = self.site.asked(READ).into_iter();
        asked.map(|asked| asked.json()["params"]["arguments"]["messageId"].as_str().unwrap().into()).collect()
    }

    /// The owner connects a mailbox of a mochi, with the client if nobody did yet.
    pub async fn connect(&self, core: &mut Core, mochi: MochiId) -> MailboxId {
        let asked = json!({ "agentId": mochi, "client": client() });
        let mails::Connecting { mailbox, url } = core.ask::<mails::Connect>(asked).await;
        self.signs_in(&url.expect("somebody is to sign in")).await;
        super::until_is(core, mailbox.id, mails::Access::Connected).await;
        mailbox.id
    }
}

fn received(mail: &Value) -> i64 {
    mail["internalDate"].as_str().unwrap().parse().unwrap()
}

fn answer(asked: &Asked, held: &mut Held) -> Said {
    let json = |status, body: Value| (status, ("content-type", "application/json".into()), body.to_string());
    let has = |field: &str| asked.body.split('&').any(|part| part == field);
    match asked.what.split_once(' ').unwrap().1 {
        "gmailmcp.googleapis.com/about" => json(
            200,
            json!({ "resource": "https://gmailmcp.googleapis.com/mcp/v1",
                "authorization_servers": ["https://accounts.google.com"] }),
        ),
        "accounts.google.com/.well-known/openid-configuration" => json(
            200,
            json!({ "issuer": "https://accounts.google.com", "authorization_endpoint": "https://accounts.google.com/in",
                "token_endpoint": "https://oauth2.googleapis.com/token", "code_challenge_methods_supported": ["S256"],
                "revocation_endpoint": "https://oauth2.googleapis.com/revoke" }),
        ),
        "oauth2.googleapis.com/token" if has("grant_type=refresh_token") && held.is_revoked => {
            json(400, json!({ "error": "invalid_grant" }))
        }
        "oauth2.googleapis.com/token" => {
            held.given += 1;
            (held.is_over, held.is_revoked) = (false, false);
            let (access, renew) = (format!("access-of-{}", held.given), format!("renew-of-{}", held.given));
            json(200, json!({ "access_token": access, "refresh_token": renew, "expires_in": 3600 }))
        }
        "gmailmcp.googleapis.com/mcp/v1" => {
            if held.is_over || asked.header("authorization") != format!("Bearer access-of-{}", held.given) {
                let about = "Bearer resource_metadata=\"https://gmailmcp.googleapis.com/about\"";
                return (401, ("www-authenticate", about.into()), String::new());
            }
            gmail(asked, held)
        }
        _ => (404, ("x-none", String::new()), String::new()),
    }
}

fn gmail(asked: &Asked, held: &Held) -> Said {
    let request = asked.json();
    let given = &request["params"]["arguments"];
    let text = |said: &str| json!({ "content": [{ "type": "text", "text": said }] });
    match (request["method"].as_str(), request["params"]["name"].as_str()) {
        (Some("initialize"), _) => {
            result(asked, json!({ "protocolVersion": "2025-06-18", "capabilities": { "tools": {} } }))
        }
        (Some("tools/call"), _) if held.is_busy => (503, ("x-none", String::new()), String::new()),
        (Some("tools/call"), Some(SEARCH)) => result(asked, json!({ "structuredContent": search(given, held) })),
        (Some("tools/call"), Some(READ)) => match held.mails.iter().find(|mail| mail["id"] == given["messageId"]) {
            Some(mail) => result(asked, text(&mail.to_string())),
            None => {
                let mut said = text("NOT_FOUND: Requested entity was not found.");
                said["isError"] = true.into();
                result(asked, said)
            }
        },
        (Some("tools/call"), Some(_)) => {
            let more = "Bearer error=\"insufficient_scope\", scope=\"https://www.googleapis.com/auth/gmail.send\"";
            (403, ("www-authenticate", more.into()), String::new())
        }
        _ => (202, ("x-none", String::new()), String::new()),
    }
}

/// Every thread with a mail that the query is about, whole, the newest first.
fn search(given: &Value, held: &Held) -> Value {
    let query = given["query"].as_str().unwrap();
    let after = query.split(' ').find_map(|word| word.strip_prefix("after:")).unwrap().parse::<i64>().unwrap();
    let without = [("-in:sent", "SENT"), ("-in:chats", "CHAT")].into_iter().filter(|(word, _)| query.contains(word));
    let never: Vec<_> = without.map(|(_, label)| label).chain(["SPAM", "TRASH", "DRAFT"]).collect();
    let has_it = |mail: &&Value| {
        let labels = mail["labelIds"].as_array().unwrap();
        received(mail) >= after * 1_000 && !labels.iter().any(|label| never.contains(&label.as_str().unwrap()))
    };
    let mut threads: Vec<&str> = vec![];
    for mail in held.mails.iter().filter(has_it) {
        let thread = mail["threadId"].as_str().unwrap();
        threads.retain(|known| *known != thread);
        threads.insert(0, thread);
    }
    let start = given["pageToken"].as_str().map_or(0, |token| token.parse().unwrap());
    let end = threads.len().min(start + given["pageSize"].as_u64().unwrap_or(20) as usize);
    let listed = threads[start..end].iter().map(|thread| {
        let mails = held.mails.iter().filter(|mail| mail["threadId"] == **thread);
        let shown = mails.map(|mail| json!({ "id": mail["id"], "labelIds": mail["labelIds"], "date": mail["date"] }));
        json!({ "id": thread, "messages": shown.collect::<Vec<_>>() })
    });
    let mut said = json!({ "threads": listed.collect::<Vec<_>>() });
    if end < threads.len() {
        said["nextPageToken"] = end.to_string().into();
    }
    if !held.withheld.is_null() {
        said["omittedContent"] = json!({ "omittedReasonCounts": held.withheld });
    }
    said
}
