//! What comes in at the door for contacts: what one of them said is heard once, and an answer has no more in it than what
//! is open when it goes out.

use super::{Person, letters::Desk, relay::list, rewritten};
use crate::{
    core::{commands, holds, soon, words},
    group::{AsItIs, join},
    mochis::born,
    talk::said,
};
use api::{
    contacts::{Join, Update},
    residents::View,
    talk::Get,
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    sync::{Arc, Mutex},
    thread,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    sync::watch,
};

const JOIN: &str = "POST /contacts/join";
const LINK: &str = "GET /coordination/contact/link";
pub const ASK: &str = "POST /agent-messages";

/// A road to the machine of somebody that keeps what was said on it.
pub struct Road {
    pub url: String,
    said: Arc<Mutex<Vec<Vec<u8>>>>,
    /// No link goes over it, so each thing is asked for itself.
    is_cut: watch::Sender<bool>,
}

impl Road {
    async fn to(there: &str) -> Self {
        Self::by("127.0.0.1", there).await.unwrap()
    }

    /// The same by another address of this machine, where it has that one.
    pub async fn by(address: &str, there: &str) -> std::io::Result<Self> {
        let listener = TcpListener::bind((address, 0)).await?;
        let url = format!("http://{}", listener.local_addr().unwrap());
        let there = there.split_once("//").unwrap().1.to_string();
        let (said, (is_cut, cut)) = (Arc::<Mutex<Vec<Vec<u8>>>>::default(), watch::channel(false));
        let kept = said.clone();
        host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                host::task::spawn(carry(stream, there.clone(), kept.clone(), cut.clone()));
            }
        });
        Ok(Self { url, said, is_cut })
    }

    /// How often that was asked here.
    pub fn times(&self, what: &str) -> usize {
        self.said.lock().unwrap().iter().filter(|said| said.starts_with(what.as_bytes())).count()
    }

    /// The last of them, as it came.
    fn last(&self, what: &str) -> Vec<u8> {
        let said = self.said.lock().unwrap();
        let last = said.iter().rfind(|said| said.starts_with(what.as_bytes())).unwrap();
        let head = last.windows(4).position(|end| end == b"\r\n\r\n").unwrap() + 4;
        // What goes over a link once it stands is none of what asked for it.
        if what == LINK { last[..head].to_vec() } else { last.clone() }
    }
}

async fn carry(mut near: TcpStream, there: String, said: Arc<Mutex<Vec<Vec<u8>>>>, mut cut: watch::Receiver<bool>) {
    let mut first = vec![0; 1 << 16];
    let count = near.read(&mut first).await.unwrap_or(0);
    first.truncate(count);
    let is_link = first.starts_with(b"GET ");
    if count == 0 || is_link && *cut.borrow() {
        return;
    }
    let mut far = TcpStream::connect(there).await.unwrap();
    far.write_all(&first).await.unwrap();
    let place = {
        let mut said = said.lock().unwrap();
        said.push(first);
        said.len() - 1
    };
    let (mut from_near, mut to_near) = near.split();
    let (mut from_far, mut to_far) = far.split();
    let there = async {
        let mut some = vec![0; 1 << 16];
        while let Ok(count @ 1..) = from_near.read(&mut some).await {
            said.lock().unwrap()[place].extend_from_slice(&some[..count]);
            if to_far.write_all(&some[..count]).await.is_err() {
                break;
            }
        }
    };
    tokio::select! {
        () = there => {}
        _ = tokio::io::copy(&mut from_far, &mut to_near) => {}
        _ = cut.wait_for(|is_cut| *is_cut && is_link) => {}
    }
}

/// Says that at the door of a machine, and gives how it answers.
fn knock(url: &str, said: &[u8]) -> u16 {
    let mut stream = std::net::TcpStream::connect(url.split_once("//").unwrap().1).unwrap();
    stream.write_all(said).unwrap();
    let mut answer = [0; 12];
    stream.read_exact(&mut answer).unwrap();
    std::str::from_utf8(&answer[9..]).unwrap().parse().unwrap()
}

/// Ada, and Bob who calls her over a road of the test.
async fn over_a_road() -> (Desk, Desk, Road) {
    let (host, mut guest) = (Person::new("Ada").await, Person::new("Bob").await);
    for person in [&host, &guest] {
        person.core.set(json!({ "contacts": true })).await;
    }
    let (host_id, guest_id) = (host.id().await, guest.id().await);
    let road = Road::to(&host.core.url).await;
    let (mut host, link) = host.invite().await;
    let link = rewritten(&link, |said| said["u"] = json!(road.url));
    guest.core.ask::<AsItIs<Join>>(json!({ "link": link })).await;
    host.linked(&guest_id).await;
    // She says where she answers. He goes on by the road.
    guest.until(&host_id, |one| one["link"] == "connected" && one["url"] != json!(road.url)).await;
    let before = road.times(LINK);
    guest.core.ask::<AsItIs<Update>>(json!({ "coreId": host_id, "url": road.url })).await;
    soon("he calls over the road", async || road.times(LINK) > before).await;
    guest.linked(&host_id).await;
    let ada = Desk::new(host, &host_id, "I paint the shed").await;
    let bob = Desk::new(guest, &guest_id, "I buy the paint").await;
    (ada, bob, road)
}

impl Road {
    /// From now on Bob asks each thing for itself.
    async fn cut(&self, bob: &mut Desk) {
        self.is_cut.send_replace(true);
        bob.until(|state| state["contacts"][0]["link"] != "connected").await;
    }
}

#[tokio::test]
async fn what_a_contact_said_is_heard_once() {
    let (ada, mut bob, road) = over_a_road().await;
    ada.open(&bob, false).await;
    road.cut(&mut bob).await;
    let sees = async |bob: &Desk| {
        let found = list(bob).await;
        assert_eq!((&found["agents"][0]["threadId"], &found["unavailable"]), (&json!(ada.thread), &json!([])));
    };
    sees(&bob).await;

    // Whoever heard it on the way and says it again is told nothing, and Bob is still heard.
    let [join, link, ask] = [JOIN, LINK, ASK].map(|what| road.last(what));
    for said in [&join, &link, &ask] {
        assert_eq!(knock(&ada.core().url, said), 403, "{}", String::from_utf8_lossy(&said[..40]));
    }
    sees(&bob).await;

    // Who tries on from one address is not even listened to after a while.
    let line = join.iter().position(|byte| *byte == b'\n').unwrap() + 1;
    let join = [&join[..line], b"X-Forwarded-For: 203.0.113.7\r\n", &join[line..]].concat();
    let mut answers = vec![];
    while !answers.contains(&429) {
        assert!(answers.len() < 30, "{answers:?}");
        thread::scope(|all| {
            let some = [0; 6].map(|_| all.spawn(|| knock(&ada.core().url, &join)));
            answers.extend(some.map(|one| one.join().unwrap()));
        });
    }
    assert_eq!(answers[..6], [403; 6]);
}

/// Whoever heard a question that was turned away could say it again a minute later, and spend that minute for Bob.
#[tokio::test]
async fn what_a_contact_asked_too_much_is_not_heard_later() {
    let (ada, mut bob, road) = over_a_road().await;
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"].as_array().is_some_and(|all| all.len() == 1)).await;
    road.cut(&mut bob).await;
    let mut asked = 0;
    while list(&bob).await["unavailable"] == json!([]) {
        asked += 1;
        assert!(asked <= 120, "he is still answered");
    }
    assert!(asked > 80, "he may ask more than {asked} times in a minute");
    assert_eq!(knock(&ada.core().url, &road.last(ASK)), 403);
}

/// An agent that names a conversation of its own machine asks no contact for it.
#[tokio::test]
async fn an_address_here_costs_a_contact_nothing() {
    let (ada, mut bob, road) = over_a_road().await;
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"].as_array().is_some_and(|all| all.len() == 1)).await;
    road.cut(&mut bob).await;
    let near = bob.core().thread(&bob.person.folder).await.id;
    bob.person.core.turn(near, &commands([format!("threads send @{} Hello", bob.thread)])).await;
    bob.hears("Hello").await;
    bob.core().rests(bob.thread).await;
    let letter = bob.core().ask::<Get>(json!({ "threadId": bob.thread })).await.messages.remove(0).letter.id;

    let before = road.times(ASK);
    let asks = [
        format!("threads read here/{near}"),
        format!("threads log {near}"),
        format!("threads send {near} One"),
        format!("threads send @{near} Two"),
        format!("threads reply {letter} Three"),
        format!("send {near} Four"),
        format!("thread show bob/{near}"),
        format!("threads wait {near} --timeout 0"),
        "threads wait --timeout 0".into(),
    ];
    let told = said(&mut bob.person.core, bob.thread, &commands(asks)).await;
    // Four are written, and what was read and what was shown last each have the first one in it.
    assert_eq!((told.matches("status: ").count(), road.times(ASK)), (6, before), "{told}");
    // The whole list is hers too.
    let told = said(&mut bob.person.core, bob.thread, &commands(["threads"])).await;
    holds(&told, &[&ada.thread.to_string()]);
    assert_eq!(road.times(ASK), before + 1);
}

/// Nor does a mochi that writes to one of a project it looks after elsewhere, which it names with its machine.
#[tokio::test]
async fn an_address_in_the_group_costs_a_contact_nothing() {
    let (ada, mut bob, road) = over_a_road().await;
    let mut barn = Person::new("Barn").await;
    barn.core.set(json!({ "groupBots": true })).await;
    let there = barn.core.thread(&barn.folder).await.id;
    join(&mut bob.person.core, &mut barn.core).await;
    ada.open(&bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"].as_array().is_some_and(|all| all.len() == 1)).await;
    let (_, mochi) = born(&mut bob.person.core, &bob.person.folder, "Pixel").await;
    soon("the project there is its own", async || {
        let shown = bob.core().ask::<View>(json!({ "threadId": mochi })).await.projects;
        shown.iter().any(|project| project.machine.is_some())
    })
    .await;
    road.cut(&mut bob).await;

    let before = road.times(ASK);
    said(&mut bob.person.core, mochi, &commands([format!("send barn/{there} The ink is dry.")])).await;
    soon("it hears the mochi", async || {
        barn.core.messages(there).await.iter().any(|message| words(&message.parts).contains("The ink is dry."))
    })
    .await;
    assert_eq!(road.times(ASK), before);
}

/// A machine that takes its time: nothing of it runs until this goes.
#[cfg(unix)]
struct Still(u32);

#[cfg(unix)]
impl Still {
    fn new(core: &crate::core::Core) -> Self {
        let still = Self(core.pid());
        still.signal("-STOP");
        still
    }

    fn signal(&self, signal: &str) {
        let done = std::process::Command::new("kill").args([signal, &self.0.to_string()]).status().unwrap();
        assert!(done.success() || thread::panicking());
    }
}

#[cfg(unix)]
impl Drop for Still {
    fn drop(&mut self) {
        self.signal("-CONT");
    }
}

/// Ada answers once her other machine did. She changes her mind meanwhile, and Bob puts away a work of his own, which is
/// still found as that.
#[cfg(unix)]
#[tokio::test]
async fn what_is_closed_while_an_answer_is_made_is_not_in_it() {
    use super::relay;
    use api::{
        contacts::CloseProject,
        talk::Search,
        threads::{Archive, ArchiveParams},
    };
    use std::time::Duration;

    let (mut ada, mut bob, road) = over_a_road().await;
    let mut barn = Person::new("Barn").await;
    let barn_id = barn.id().await;
    join(&mut ada.person.core, &mut barn.core).await;
    barn.core.set(json!({ "contacts": true })).await;
    let barn = Desk::new(barn, &barn_id, "I paint the barn").await;
    ada.open(&bob, true).await;
    relay::open(&ada, &barn, &bob, true).await;
    bob.until(|state| state["contacts"][0]["offers"].as_array().is_some_and(|all| all.len() == 2)).await;
    road.cut(&mut bob).await;
    let other = bob.person.core.thread(&bob.person.folder).await.id;
    bob.person.core.turn(other, "I paint the fence").await;
    let words = json!({ "threadId": bob.thread, "query": "paint" });
    let found = bob.core().ask::<AsItIs<Search>>(words.clone()).await["matches"].clone();
    let hers = found.as_array().unwrap().iter().filter(|one| one["coreId"] == json!(ada.id)).count();
    assert!(hers == 2 && found.to_string().contains(&other.to_string()), "{found}");
    // Once she was asked, and asks the barn.
    let is_asked = async |before: usize| {
        soon("she is asked", async || road.times(ASK) > before).await;
        tokio::time::sleep(Duration::from_millis(500)).await;
    };

    let (still, before) = (Still::new(barn.core()), road.times(ASK));
    let (found, ()) = tokio::join!(bob.core().ask::<AsItIs<Search>>(words), async {
        is_asked(before).await;
        let closed = json!({ "coreId": bob.id, "projectId": ada.project });
        ada.core().ask::<AsItIs<CloseProject>>(closed).await;
        bob.core().call::<Archive>(ArchiveParams { thread_id: other, archived: None, only_if_idle: false }).await;
        drop(still);
    });
    // One of her other machine has more behind its id.
    let is_of = |one: &Value, id: api::ThreadId| one["threadId"].as_str().unwrap().starts_with(&id.to_string());
    let of = |id: api::ThreadId| found["matches"].as_array().unwrap().iter().find(|one| is_of(one, id));
    assert!(of(barn.thread).is_some() && of(ada.thread).is_none(), "{found}");
    assert_eq!(of(other).unwrap()["away"], "archived");

    let (still, before) = (Still::new(barn.core()), road.times(ASK));
    let (found, ()) = tokio::join!(list(&bob), async {
        is_asked(before).await;
        ada.core().set(json!({ "contacts": false })).await;
        drop(still);
    });
    assert_eq!((&found["agents"], &found["unavailable"]), (&json!([]), &json!(["Ada"])));
}
