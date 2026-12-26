//! The Boites of two people. Each exchange also runs with the Boite that this one takes over from at either end: the
//! machines of two people do not change on the same day.

mod addresses;
mod beside;
mod chats;
mod closed;
pub mod doors;
mod former;
mod held;
mod holders;
mod lend;
mod letters;
mod machines;
mod mailboxes;
mod moves;
mod network;
mod operator;
mod parted;
mod relay;
mod settled;
mod shared;
mod through;

use crate::{
    core::{Core, Folder},
    group::{AsItIs, join},
};
use api::{
    Empty, Method, Time,
    contacts::{
        CancelInvites, CancelMessage, Get, History, Invite, Join, MarkRead, Remove, Say, Share, Update, Updated, Via,
    },
    group,
    talk::Identity,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD};
use serde_json::{Value, json};
use std::{fs, time::Duration};

/// Tailscale as a core uses it. What it says of the machine and which routes it serves are in files beside it.
const TAILSCALE: &str = r#"touch "$0.routes"
without() {
  left=
  while read -r path to; do
    [ "--set-path=$path" = "$1" ] || left="$left$path $to
"
  done < "$0.routes"
  printf %s "$left" > "$0.routes"
}
case "$*" in
"status --json") cat "$0.status" ;;
"serve status --json")
  list=
  while read -r path to; do list="$list${list:+,}\"$path\":{\"Proxy\":\"$to\"}"; done < "$0.routes"
  site='"box.tail0.ts.net:8443"'
  echo "{\"AllowFunnel\":{$site:true},\"Web\":{$site:{\"Handlers\":{$list}}}}" ;;
"funnel --bg --https=8443 --set-path="*) without "$4"; echo "${4#--set-path=} $5" >> "$0.routes" ;;
"serve --https=8443 --set-path="*" off") without "$3" ;;
*) exit 2 ;;
esac
"#;
/// The same on Windows.
const TAILSCALE_CMD: &str = r#"@echo off
setlocal enabledelayedexpansion
set "routes=%~dpn0.routes"
if not exist "%routes%" type nul > "%routes%"
if "%~1 %~2"=="status --json" goto status
if "%~1 %~2 %~3"=="serve status --json" goto routes
set "road=%~4"
if "%~1 %~2 %~3"=="funnel --bg --https=8443" goto open
set "road=%~3"
if "%~1 %~2 %~4"=="serve --https=8443 off" goto close
exit /b 2
:status
type "%~dpn0.status"
exit /b 0
:routes
set "list="
for /f "usebackq tokens=1,2" %%a in ("%routes%") do (
  if defined list set "list=!list!,"
  set "list=!list!"%%a":{"Proxy":"%%b"}"
)
echo {"AllowFunnel":{"box.tail0.ts.net:8443":true},"Web":{"box.tail0.ts.net:8443":{"Handlers":{!list!}}}}
exit /b 0
:open
call :close
>>"%routes%" echo %road:~11% %~5
exit /b 0
:close
findstr /v /b /l /c:"%road:~11% " "%routes%" > "%routes%.left"
rem Windows refuses to replace a file that a test reads at this moment.
:again
move /y "%routes%.left" "%routes%" > nul 2>&1
if exist "%routes%.left" goto again
exit /b 0
"#;
/// Its name in the tailnet leads back to this machine.
const NEAR: &str =
    r#"{"BackendState":"Running","Self":{"DNSName":"localhost."},"CurrentTailnet":{"MagicDNSEnabled":true}}"#;

/// An invitation that is asked for in words that it does not have.
struct AnyInvite;

impl Method for AnyInvite {
    const NAME: &'static str = Invite::NAME;
    const CALLERS: api::Callers = Invite::CALLERS;
    type Params = Value;
    type Answer = Value;
}

/// Somebody, and their machine.
struct Person {
    folder: Folder,
    core: Core,
    is_shipped: bool,
    env: Env,
}

type Env = Vec<(&'static str, String)>;

impl Person {
    async fn new(name: &str) -> Self {
        Self::with(name, NEAR, vec![]).await
    }

    /// One of whom Tailscale says this.
    async fn with(name: &str, status: &str, env: Env) -> Self {
        Self::within(Folder::new(), name, status, env).await
    }

    /// One whose machine has something in it already.
    async fn within(folder: Folder, name: &str, status: &str, env: Env) -> Self {
        let env = [tailnet(&folder, name, status), env].concat();
        Self { core: Core::start_with(&folder, env.clone()).await, folder, is_shipped: false, env }
    }

    /// One whose Boite did not change yet, where it is installed.
    async fn shipped(name: &str) -> Option<Self> {
        Self::shipped_with(name, NEAR).await
    }

    async fn shipped_with(name: &str, status: &str) -> Option<Self> {
        let folder = Folder::new();
        let env = tailnet(&folder, name, status);
        let core = Core::shipped_with(&folder, env.clone()).await?;
        Some(Self { folder, core, is_shipped: true, env })
    }

    /// Their Boite was off for as long as `meanwhile` takes. It comes back at another address.
    async fn away(self, meanwhile: impl Future<Output = ()>) -> Self {
        let Self { folder, core, is_shipped, env } = self;
        core.stop().await;
        meanwhile.await;
        let core = if is_shipped {
            Core::shipped_with(&folder, env.clone()).await.unwrap()
        } else {
            Core::start_with(&folder, env.clone()).await
        };
        Self { folder, core, is_shipped, env }
    }

    /// Their Boite changes: the new one starts where the other was.
    async fn renewed(self) -> Self {
        let Self { folder, core, env, .. } = self;
        core.stop().await;
        let core = Core::start_with(&folder, env.clone()).await;
        Self { folder, core, is_shipped: false, env }
    }

    async fn id(&self) -> String {
        self.core.call::<AsItIs<Get>>(Empty {}).await["self"]["coreId"].as_str().unwrap().into()
    }

    /// An invitation for somebody whose machine reaches this one already.
    async fn invite(self) -> (Self, String) {
        if self.is_shipped {
            return self.invite_by_hand().await;
        }
        let made = self.core.ask::<Invite>(json!({ "share": false })).await;
        assert_eq!((made.share, made.via), (Share::None, Via::Tailnet));
        (self, made.link)
    }

    /// It makes one only on a machine that is in a tailnet for true. What it would have kept is written down for it.
    async fn invite_by_hand(self) -> (Self, String) {
        let own = self.core.call::<AsItIs<Identity>>(Empty {}).await;
        self.core.call::<AsItIs<group::Create>>(group::NameParams { name: "Home".into() }).await;
        let text = self.core.call::<AsItIs<group::Invite>>(Empty {}).await["invite"].as_str().unwrap().to_string();
        self.core.call::<AsItIs<group::Leave>>(Empty {}).await;
        let sealed = BASE64_URL_SAFE_NO_PAD.decode(text.rsplit(':').next().unwrap()).unwrap();
        let sealed: Value = serde_json::from_slice(&sealed).unwrap();
        let (secret, expires_at) = ("5e".repeat(32), Time::now() + Duration::from_secs(600));
        let hash = ring::digest::digest(&ring::digest::SHA256, secret.as_bytes());
        let hash: String = hash.as_ref().iter().map(|byte| format!("{byte:02x}")).collect();
        let open = json!({ hash: { "expiresAt": expires_at } }).to_string();
        let journal = self.folder.path().to_path_buf();
        let write = async {
            let journal = rusqlite::Connection::open(journal.join("data/journal.db")).unwrap();
            journal.execute("REPLACE INTO settings VALUES ('contacts:invites', ?1)", [open]).unwrap();
        };
        let back = self.away(write).await;
        let link = json!({
            "v": 1, "c": own["coreId"], "k": own["publicKey"], "x": sealed["x"], "m": "Ada", "u": back.core.url,
            "t": secret, "s": null, "e": expires_at,
        });
        let link = format!("boite://contact#{}", BASE64_URL_SAFE_NO_PAD.encode(link.to_string()));
        (back, link)
    }

    /// A contact once it is as it should be, or nothing once there is none.
    async fn until(&mut self, id: &str, mut wanted: impl FnMut(&Value) -> bool) -> Value {
        loop {
            let state = self.core.call::<AsItIs<Get>>(Empty {}).await;
            let mut contacts = state["contacts"].as_array().unwrap().iter();
            let found = contacts.find(|one| one["coreId"] == id).cloned().unwrap_or_default();
            if wanted(&found) {
                return found;
            }
            self.core.hear::<Updated>(|_| true).await;
        }
    }

    async fn linked(&mut self, id: &str) -> Value {
        self.until(id, |one| one["link"] == "connected" && one["capabilities"]["directMessages"] == 1).await
    }

    async fn say(&self, to: &str, request: &str) -> Value {
        let text = format!("I say {request}");
        self.core.ask::<AsItIs<Say>>(json!({ "coreId": to, "requestId": request, "text": text })).await
    }

    /// What was said with a contact, once the last of it was heard: who said it, what, and what became of it.
    async fn talk(&mut self, with: &str) -> Vec<(String, String, String)> {
        loop {
            let page = self.core.ask::<AsItIs<History>>(json!({ "coreId": with })).await;
            let word = |one: &Value, name: &str| one[name].as_str().unwrap().to_string();
            let all = page["messages"].as_array().unwrap().iter();
            let all: Vec<_> = all.map(|one| (word(one, "direction"), word(one, "text"), word(one, "status"))).collect();
            if !all.iter().any(|(.., status)| status == "pending" || status == "sending") {
                return all;
            }
            self.core.hear::<Updated>(|_| true).await;
        }
    }
}

fn tailnet(folder: &Folder, name: &str, status: &str) -> Env {
    let (name_here, script) = if cfg!(windows) {
        ("tailscale.cmd", TAILSCALE_CMD.replace('\n', "\r\n"))
    } else {
        ("tailscale", TAILSCALE.into())
    };
    let program = folder.path().join(name_here);
    fs::write(&program, script).unwrap();
    host::make_program(&program).unwrap();
    fs::write(program.with_extension("status"), status).unwrap();
    vec![("BOITE_TAILSCALE_CLI", program.to_string_lossy().into()), ("BOITE_MACHINE_NAME", name.into())]
}

/// A link that says something else than the one it was.
fn rewritten(link: &str, change: impl FnOnce(&mut Value)) -> String {
    let (prefix, said) = link.split_once('#').unwrap();
    let mut said: Value = serde_json::from_slice(&BASE64_URL_SAFE_NO_PAD.decode(said).unwrap()).unwrap();
    change(&mut said);
    format!("{prefix}#{}", BASE64_URL_SAFE_NO_PAD.encode(said.to_string()))
}

/// One comes in with the invitation of the other. Gives their names.
async fn meet(host: Person, guest: &mut Person) -> (Person, [String; 2]) {
    for person in [&host, guest] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let ids = [host.id().await, guest.id().await];
    let (mut host, link) = host.invite().await;
    let joined = guest.core.ask::<AsItIs<Join>>(json!({ "link": link })).await;
    assert_eq!((&joined["coreId"], &joined["name"], &joined["role"]), (&json!(ids[0]), &json!("Ada"), &json!("guest")));
    let there = guest.linked(&ids[0]).await;
    let here = host.linked(&ids[1]).await;
    assert_eq!((&here["name"], &here["role"], &here["url"]), (&json!("Bob"), &json!("host"), &Value::Null));
    assert_eq!(here["fingerprint"], there["fingerprint"], "they read the same words to each other");
    (host, ids)
}

fn said(who: &str, what: &str, became: &str) -> (String, String, String) {
    (who.into(), format!("I say {what}"), became.into())
}

/// One writes to the other, who reads it.
async fn write((from, from_id): (&mut Person, &str), (to, to_id): (&mut Person, &str)) {
    let sent = from.say(to_id, from_id).await;
    assert_eq!(from.say(to_id, from_id).await["seq"], sent["seq"], "the same request is the same message");
    let last = to.until(from_id, |one| one["latest"]["unread"] == 1).await;
    assert_eq!(last["latest"]["text"], format!("I say {from_id}"));
    assert_eq!(from.talk(to_id).await.last(), Some(&said("out", from_id, "delivered")));
    let page = to.core.ask::<AsItIs<History>>(json!({ "coreId": from_id })).await;
    let through = page["messages"].as_array().unwrap().last().unwrap()["seq"].clone();
    to.core.ask::<AsItIs<MarkRead>>(json!({ "coreId": from_id, "through": through })).await;
    to.until(from_id, |one| one["latest"]["unread"] == 0).await;
}

/// They meet, write to each other, are away in turn, and part.
async fn know_each_other(host: Person, mut guest: Person) {
    let (mut host, [host_id, guest_id]) = meet(host, &mut guest).await;

    write((&mut host, &host_id), (&mut guest, &guest_id)).await;
    write((&mut guest, &guest_id), (&mut host, &host_id)).await;

    // What is said to one that is away waits for it.
    let mut guest = guest
        .away(async {
            host.until(&guest_id, |one| one["link"] == "offline").await;
            host.say(&guest_id, "one").await;
            host.say(&guest_id, "two").await;
            host.say(&guest_id, "three").await;
            let taken = json!({ "coreId": guest_id, "requestId": "two" });
            host.core.ask::<AsItIs<CancelMessage>>(taken).await;
        })
        .await;
    guest.linked(&host_id).await;
    let all = host.talk(&guest_id).await;
    let all = &all[all.len() - 3..];
    assert_eq!(
        all,
        [said("out", "one", "delivered"), said("out", "two", "cancelled"), said("out", "three", "delivered")]
    );
    let all = guest.talk(&host_id).await;
    assert_eq!(all[all.len() - 2..], [said("in", "one", "delivered"), said("in", "three", "delivered")]);

    // Nobody finds one that was called and moved, until its new address is written down.
    let mut host = host
        .away(async {
            guest.until(&host_id, |one| one["link"] == "connecting").await;
            guest.say(&host_id, "four").await;
        })
        .await;
    let port = host.core.url.rsplit(':').next().unwrap().to_string();
    let url = format!("http://127.0.0.1:{port}");
    let moved = json!({ "coreId": host_id, "url": url, "name": "Ada at home", "trusted": true });
    let moved = guest.core.ask::<AsItIs<Update>>(moved).await;
    assert_eq!((&moved["url"], &moved["name"], &moved["trusted"]), (&json!(url), &json!("Ada at home"), &json!(true)));
    host.linked(&guest_id).await;
    assert_eq!(guest.talk(&host_id).await.last(), Some(&said("out", "four", "delivered")));
    // It says itself where it answers, if it is in a tailnet.
    let url = if host.is_shipped { url } else { format!("http://localhost:{port}") };
    guest.until(&host_id, |one| one["url"] == url && one["link"] == "connected").await;

    // One that has no contacts any more is left alone, and what it is told waits.
    host.core.set(json!({ "contacts": false })).await;
    guest.until(&host_id, |one| one["link"] == "connecting").await;
    guest.say(&host_id, "five").await;
    host.core.set(json!({ "contacts": true })).await;
    guest.core.ask::<AsItIs<Update>>(json!({ "coreId": host_id, "url": url })).await;
    assert_eq!(guest.talk(&host_id).await.last(), Some(&said("out", "five", "delivered")));

    guest.core.ask::<AsItIs<Remove>>(json!({ "coreId": host_id })).await;
    guest.until(&host_id, Value::is_null).await;
    host.until(&guest_id, |one| one["link"] == "offline").await;
    host.core.ask::<AsItIs<Remove>>(json!({ "coreId": guest_id })).await;

    // They meet again, and nothing of before is left.
    let (mut host, link) = host.invite().await;
    guest.core.ask::<AsItIs<Join>>(json!({ "link": link })).await;
    host.linked(&guest_id).await;
    assert_eq!(host.talk(&guest_id).await, []);
}

#[tokio::test]
async fn two_people_know_each_other() {
    know_each_other(Person::new("Ada").await, Person::new("Bob").await).await;
}

#[tokio::test]
async fn somebody_whose_boite_did_not_change_yet_comes_in() {
    let Some(shipped) = Person::shipped("Bob").await else { return };
    know_each_other(Person::new("Ada").await, shipped).await;
}

#[tokio::test]
async fn somebody_goes_to_a_boite_that_did_not_change_yet() {
    let Some(shipped) = Person::shipped("Ada").await else { return };
    know_each_other(shipped, Person::new("Bob").await).await;
}

/// Each takes the invitation of the other at once.
async fn cross(one: Person, other: Person) {
    for person in [&one, &other] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let ids = [one.id().await, other.id().await];
    let ((mut one, first), (mut other, second)) = (one.invite().await, other.invite().await);
    let [here, there] = [json!({ "link": second }), json!({ "link": first })];
    let (_, _) = tokio::join!(one.core.ask::<AsItIs<Join>>(here), other.core.ask::<AsItIs<Join>>(there));
    let roles = [one.linked(&ids[1]).await["role"].clone(), other.linked(&ids[0]).await["role"].clone()];
    let wanted = if ids[0] < ids[1] { ["host", "guest"] } else { ["guest", "host"] };
    assert_eq!(roles, wanted, "one link is enough");
    one.say(&ids[1], "hello").await;
    assert_eq!(one.talk(&ids[1]).await, [said("out", "hello", "delivered")]);
    other.say(&ids[0], "hello").await;
    assert_eq!(other.talk(&ids[0]).await[1], said("out", "hello", "delivered"));
}

#[tokio::test]
async fn two_people_invite_each_other() {
    cross(Person::new("Ada").await, Person::new("Bob").await).await;
    let Some(shipped) = Person::shipped("Ada").await else { return };
    cross(shipped, Person::new("Bob").await).await;
}

#[tokio::test]
async fn an_invitation_lets_one_person_in_once() {
    let [ada, bob, eve] = [Person::new("Ada").await, Person::new("Bob").await, Person::new("Eve").await];
    let off = bob.core.refused::<Join>(json!({ "link": "boite://contact#" })).await;
    assert_eq!(off.data.unwrap()["reason"], "contacts-off");
    for person in [&ada, &bob, &eve] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let (ada, link) = ada.invite().await;
    let why = |problem: api::Problem| problem.message;
    let by = |link: &str| json!({ "link": link });
    assert!(why(ada.core.refused::<Join>(by(&link)).await).contains("this core's own"));
    // The app tells by these words, and by the part they name, which of them it is.
    for (broken, field, words) in [
        ("https://example.test/#e30".into(), "link", "link: expected an invitation"),
        ("boite://contact#so/damaged".into(), "link", "link: expected base64url JSON"),
        ("boite://contact#e30".into(), "link.v", "link.v: expected 1 or 2"),
        (rewritten(&link, |said| said["t"] = json!("short")), "link.token", "link.token: expected 64 hex"),
        (rewritten(&link, |said| said["u"] = json!("ftp://desk")), "link.url", "link.url: expected "),
        (rewritten(&link, |said| said["e"] = json!(1)), "link", "link: this invitation expired; ask for a new one"),
    ] {
        let problem = bob.core.refused::<Join>(by(&broken)).await;
        assert!(problem.message.starts_with(words), "{}", problem.message);
        assert_eq!((problem.code, &problem.data.unwrap()["field"]), (-32602, &json!(field)), "{words}");
    }
    assert_eq!(
        why(bob.core.refused::<AnyInvite>(json!({ "share": "yes" })).await),
        "contacts.invite.share: expected true or false"
    );
    bob.core.ask::<Join>(by(&link)).await;
    let spent =
        "Ada refused the join: token: this invitation was already used, cancelled or expired; ask for a new one";
    assert_eq!(why(eve.core.refused::<Join>(by(&link)).await), spent);
    let (mut ada, again) = ada.invite().await;
    assert_eq!(
        why(bob.core.refused::<Join>(by(&again)).await),
        "link: already a contact; remove it first to link again"
    );
    assert_eq!(ada.core.call::<CancelInvites>(Empty {}).await.cancelled, 1);
    assert_eq!(why(eve.core.refused::<Join>(by(&again)).await), spent);

    // A machine of the same owner is none of theirs.
    let mut eve = eve;
    join(&mut ada.core, &mut eve.core).await;
    let (ada, link) = ada.invite().await;
    assert_eq!(why(eve.core.refused::<Join>(by(&link)).await), "link: that core is already one of your machines");
    // What a contact is told by is not for a stranger.
    let id = eve.id().await;
    assert_eq!(
        why(ada.core.refused::<Remove>(json!({ "coreId": id })).await),
        "coreId: expected the core id of one of this core's contacts"
    );
}
