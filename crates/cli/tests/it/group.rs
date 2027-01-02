//! Several machines of one owner. Each scenario also runs with the Boite that this one takes over from on one side,
//! where it is installed: the machines of a group do not change on the same day.

mod network;
mod phones;
mod relay;

use crate::{
    core::{Core, Folder, commands, holds, soon, words},
    devices::{Phone, knock, refusal},
    talk::said,
    team::spawn,
    workspace::fetch,
};
use api::{
    ById, Empty, Method, ThreadId, Time, artifacts, code,
    core::{Hello, Principal},
    devices,
    group::{
        AddDevice, Create, Get, GetTicket, Group, HomeParams, Invite, Join, JoinParams, Leave, MachineParams,
        NameParams, Remove, Rename, RevokeDevice, SetBotsHome, SetSettingsHome, TicketParams, Updated,
    },
    letters::Address,
    messages::Part,
    panel::{Reveal, Revealed},
    permissions::Requested,
    settings,
    talk::{self, Changed, Check, Identity, ListContacts, Peer, Read, Search, SendParams, Trust, TrustParams, Untrust},
    threads::Archive,
    turns::Finished,
};
use client::Client;
use futures_util::{SinkExt, StreamExt};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use yawc::{Frame, Options, WebSocket};

/// A method whose answer is read as it is on the wire: a machine that did not change yet has words that this one
/// has not.
pub struct AsItIs<M>(M);

impl<M: Method> Method for AsItIs<M> {
    const NAME: &'static str = M::NAME;
    const CALLERS: api::Callers = M::CALLERS;
    type Params = M::Params;
    type Answer = Value;
}

/// A conversation, and the machine it is at.
#[derive(Clone)]
pub struct End {
    pub thread: ThreadId,
    core: String,
}

impl End {
    pub async fn new(core: &mut Core, folder: &Folder, id: &str) -> Self {
        core.ask::<settings::Set>(json!({ "coordinationReach": "group" })).await;
        let thread = core.thread(folder).await.id;
        core.turn(thread, "I paint the shed").await;
        Self { thread, core: id.into() }
    }

    pub fn address(&self) -> Address {
        Address { core_id: self.core.clone(), thread_id: self.thread.into() }
    }
}

/// A letter as its writer sees it.
pub async fn stands(core: &Core, from: &End, letter: &str) -> Value {
    let talk = core.call::<AsItIs<talk::Get>>(api::threads::ThreadParams { thread_id: from.thread }).await;
    assert_eq!(talk["self"]["coreId"], from.core, "an app knows each machine by its id");
    talk["messages"].as_array().unwrap().iter().find(|it| it["id"] == letter).unwrap().clone()
}

/// How a letter stands for whoever wrote it, once it is no longer on its way.
pub async fn settled(core: &mut Core, from: &End, letter: &str) -> Value {
    loop {
        let found = stands(core, from, letter).await;
        if !["queued", "received", "uncertain"].contains(&found["status"].as_str().unwrap()) {
            return found;
        }
        core.hear::<Changed>(|event| event.thread_id == from.thread).await;
    }
}

/// The agent of one machine finds that of another, reads what was said there and writes to it.
pub async fn write((near, from): (&mut Core, &End), (far, to): (&mut Core, &End), text: &str) {
    let page = json!({ "threadId": from.thread, "target": to.address() });
    let asked = serde_json::from_value(page.clone()).unwrap();
    let refused = near.client.call::<Read>(&asked).await.unwrap_err();
    assert!(refused.message.contains("not allowed to read"), "{}", refused.message);
    let peer = near.call::<Identity>(Empty {}).await;
    let peer = Peer { read_threads: Some(true), ..peer };
    assert_eq!(far.call::<Trust>(TrustParams { peer }).await.read_threads, Some(true));

    let found = near.ask::<ListContacts>(json!({ "threadId": from.thread })).await;
    assert_eq!(found.unavailable, [""; 0]);
    let contact = found.agents.into_iter().find(|one| one.thread_id == to.thread).expect("it is in the list");
    assert_eq!((contact.core_id, contact.title.is_empty()), (to.core.clone(), false));
    let found = near.ask::<Search>(json!({ "threadId": from.thread, "query": "paint shed" })).await.matches;
    let found = found.into_iter().find(|one| one.contact.core_id == to.core).expect("the words were said there");
    assert_eq!(found.contact.thread_id, to.thread);
    let page = near.ask::<Read>(page).await;
    assert_eq!((page.contact.core_id, &*page.entries[0].text), (to.core.clone(), "I paint the shed"));

    let params = SendParams {
        thread_id: from.thread,
        to: to.address(),
        text: text.into(),
        reply_to: None,
        request_id: text.into(),
    };
    let sent = near.call::<AsItIs<talk::Send>>(params.clone()).await;
    far.hear::<Finished>(|event| event.0.thread_id == to.thread).await;
    let heard = words(&far.first_messages(to.thread).await.last().unwrap().parts);
    assert!(heard.contains(text) && heard.contains("\"relation\":\"another machine\""), "{heard}");
    let again = near.call::<AsItIs<talk::Send>>(params).await;
    assert_eq!(again["id"], sent["id"], "the same request is the same letter");
    let sent = settled(near, from, sent["id"].as_str().unwrap()).await;
    assert_eq!((&sent["status"], &sent["relation"]), (&json!("delivered"), &json!("machine")));
    assert_eq!((&sent["from"]["coreId"], &sent["to"]["coreId"]), (&json!(from.core), &json!(to.core)));
    assert_eq!(sent["toProject"], "project");
}

/// The line to a machine through another one, on which nothing was said yet.
async fn dial(near: &Core, far: &str) -> WebSocket<TcpStream> {
    let host = near.url.trim_start_matches("http://");
    let stream = TcpStream::connect(host).await.unwrap();
    let path = format!("ws://{host}/group/relay/{far}/rpc").parse().unwrap();
    WebSocket::handshake(path, stream, Options::default()).await.unwrap()
}

/// What a machine answers to a client that says hello to it through another one, and the line to it.
pub async fn through(near: &Core, far: &str, hello: &Hello, relay: Value) -> (Value, WebSocket<TcpStream>) {
    let mut socket = dial(near, far).await;
    let mut params = json!(hello);
    params["relay"] = relay;
    let hello = json!({ "id": 1, "method": "hello", "params": params });
    socket.send(Frame::text(hello.to_string())).await.unwrap();
    let answer = serde_json::from_slice(socket.next().await.unwrap().payload()).unwrap();
    (answer, socket)
}

/// The group of a machine once it is as it should be.
async fn until(core: &mut Core, mut wanted: impl FnMut(&Option<Group>) -> bool) -> Option<Group> {
    loop {
        let group = core.call::<Get>(Empty {}).await;
        if wanted(&group) {
            return group;
        }
        core.hear::<Updated>(|_| true).await;
    }
}

/// Puts two machines in one group, by the invitation of the first. Gives their names.
pub async fn join(host: &mut Core, guest: &mut Core) -> (String, String) {
    host.call::<Create>(NameParams { name: "Home".into() }).await;
    let invite = host.call::<Invite>(Empty {}).await.invite;
    let own = host.client.call::<Join>(&JoinParams { invite: invite.clone() }).await.unwrap_err();
    assert_eq!(own.code, code::REFUSED);
    let joined = guest.call::<Join>(JoinParams { invite: invite.clone() }).await;
    assert_eq!((&*joined.name, joined.cores.len()), ("Home", 2));
    let group = until(host, |group| group.as_ref().unwrap().cores.len() == 2).await.unwrap();
    assert_eq!((&group.id, group.cores[0].core_id != group.cores[1].core_id), (&joined.id, true));
    (group.own, joined.own)
}

/// What a machine gives for a device to come in with.
pub async fn link(core: &Core) -> String {
    let link = core.call::<AddDevice>(Empty {}).await.url;
    link.split_once("?grant=").unwrap().1.split_once('#').unwrap().0.into()
}

/// A machine lets in a phone with the link it gives.
async fn add(phone: &Phone, core: &Core) -> Client {
    let (client, welcome, _) = Client::open(&core.url, &phone.offer(&link(core).await)).await.unwrap();
    assert_eq!(welcome.device.as_ref(), Some(&phone.id));
    client
}

/// One machine lets in a phone, which then says hello at the other.
async fn let_in(phone: &Phone, near: &Core, far: &mut Core, far_id: &str) {
    add(phone, near).await;
    let known = |group: &Option<Group>| group.as_ref().unwrap().devices.iter().any(|it| it.id == phone.id);
    until(far, known).await;
    let (_, welcome, _) = Client::open(&far.url, &phone.proof(far_id, Time::now())).await.unwrap();
    assert_eq!(welcome.principal, Principal::Session);
    let sessions = far.call::<devices::List>(Empty {}).await;
    assert!(
        sessions.iter().any(|known| known.role == devices::Role::Device && known.group),
        "it paired elsewhere: {sessions:?}"
    );
}

/// A window is asked to show what is on another machine, and on this one as if it knew of no other.
async fn show(core: &mut Core, own: &str, other: &str) {
    let on = |id: &str| json!({ "target": { "kind": "agent", "agentId": "painter", "coreId": id } });
    for (id, told) in [(other, json!(other)), (own, Value::Null)] {
        core.ask::<Reveal>(on(id)).await;
        let Revealed { target } = core.hear::<Revealed>(|_| true).await;
        assert_eq!(json!(target)["coreId"], told);
    }
    core.refused::<Reveal>(on(&"0".repeat(64))).await;
}

/// Each lets in a device that the other then knows, and hears of what the other changes until one is sent away.
async fn live(mut host: Core, mut guest: Core, folders: &[Folder; 2]) {
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    show(&mut host, &host_id, &guest_id).await;
    show(&mut guest, &guest_id, &host_id).await;
    let phones = [Phone::new(), Phone::new()];
    let_in(&phones[0], &host, &mut guest, &guest_id).await;
    let_in(&phones[1], &guest, &mut host, &host_id).await;

    // The app of one machine goes to the other with a ticket, good for that one and once.
    for (near, far, far_id) in [(&host, &guest, &guest_id), (&guest, &host, &host_id)] {
        let ticket = near.call::<GetTicket>(TicketParams { core_id: far_id.clone(), url: None }).await;
        // By any address of its machine.
        let port = |url: &str| url.rsplit(':').next().unwrap().to_string();
        assert_eq!(port(&ticket.url), port(&far.url));
        let hello = Hello { ticket: Some(ticket.ticket), ..Phone::new().offer("") };
        let hello = Hello { grant: None, device: None, nonce: None, ..hello };
        let (_, welcome, _) = Client::open(&far.url, &hello).await.unwrap();
        assert_eq!(welcome.principal, Principal::Owner);
        assert_eq!(refusal(far, &hello).await.code, code::UNAUTHORIZED);
        assert_eq!(refusal(near, &hello).await.code, code::UNAUTHORIZED);
        let session = welcome.session.expect("it has a token from then on");
        Client::connect(&far.url, &session.token, "desk").await.unwrap();
        let sessions = far.call::<devices::List>(Empty {}).await;
        assert!(sessions.iter().find(|known| known.id == session.id).unwrap().group);
    }

    let proof = |id: &String| json!(phones[0].proof(id, Time::now()).device);
    for (near, near_id, far_id) in [(&host, &host_id, &guest_id), (&guest, &guest_id, &host_id)] {
        let hello = || phones[0].proof(far_id, Time::now());
        let (there, line) = through(near, far_id, &hello(), proof(near_id)).await;
        assert_eq!((&there["result"]["principal"], &there["error"]), (&json!("session"), &Value::Null), "{there}");
        // It is at this machine too, for as long as it goes through it.
        let is_here = async || {
            let group = near.call::<Get>(Empty {}).await.unwrap();
            group.devices.iter().find(|known| known.id == phones[0].id).unwrap().online == Some(true)
        };
        soon("it is here", is_here).await;
        drop(line);
        soon("it is gone", async || !is_here().await).await;
        let (there, _) = through(near, far_id, &hello(), json!("a guess")).await;
        assert!(there["error"].is_object(), "{there}");
    }

    let ends = [End::new(&mut host, &folders[0], &host_id).await, End::new(&mut guest, &folders[1], &guest_id).await];
    write((&mut host, &ends[0]), (&mut guest, &ends[1]), "Is the shed blue?").await;
    write((&mut guest, &ends[1]), (&mut host, &ends[0]), "It is green.").await;
    // One that may not read any more is still in the group, and answers.
    guest.call::<Untrust>(MachineParams { core_id: host_id.clone() }).await;
    host.refused::<Read>(json!({ "threadId": ends[0].thread, "target": ends[1].address() })).await;
    host.call::<Check>(MachineParams { core_id: guest_id.clone() }).await;

    guest.call::<Rename>(NameParams { name: "House".into() }).await;
    until(&mut host, |group| group.as_ref().unwrap().name == "House").await;
    // Something that stands before the host serves its page to a phone nobody knows: the guest lets that page in too.
    let page = "Host: box.example\r\nOrigin: https://box.example";
    let [near, far] = [&host, &guest].map(|core| core.url.strip_prefix("http://").unwrap().to_string());
    host.set(json!({ "browserOrigins": ["https://box.example"] })).await;
    assert_ne!(knock(&far, page), 4001);
    assert_eq!(knock(&near, page), 4001);
    until(&mut guest, |_| knock(&far, page) == 4001).await;
    host.call::<RevokeDevice>(ById { id: phones[1].id.clone() }).await;
    until(&mut guest, |group| group.as_ref().unwrap().devices.len() == 1).await;
    let gone = refusal(&guest, &phones[1].proof(&guest_id, Time::now())).await;
    assert_eq!(gone.data.unwrap()["reason"], "device-revoked");

    // Either says whose settings count and who has the mochis, and the machine that goes has no role any more.
    let home = |id: &String| HomeParams { core_id: Some(id.clone()) };
    assert_eq!(host.call::<SetSettingsHome>(home(&guest_id)).await.settings_home.as_ref(), Some(&guest_id));
    until(&mut guest, |group| group.as_ref().unwrap().settings_home.as_ref() == Some(&guest_id)).await;
    guest.call::<SetBotsHome>(home(&host_id)).await;
    until(&mut host, |group| group.as_ref().unwrap().bots_home.as_ref() == Some(&host_id)).await;
    let nobody = host.client.call::<SetBotsHome>(&home(&"nobody".into())).await.unwrap_err();
    assert_eq!(nobody.code, code::INVALID_PARAMS);
    guest.call::<SetBotsHome>(HomeParams { core_id: None }).await;
    until(&mut host, |group| group.as_ref().unwrap().bots_home.is_none()).await;

    // The phone that the guest let in is not lost with it, but one is a guest no more.
    let left = host.call::<Remove>(MachineParams { core_id: guest_id.clone() }).await;
    assert_eq!(left.settings_home, None);
    until(&mut guest, Option::is_none).await;
    let gone = refusal(&guest, &phones[0].proof(&guest_id, Time::now())).await;
    assert_eq!(gone.data.unwrap()["reason"], "ungrouped");
    Client::open(&host.url, &phones[0].proof(&host_id, Time::now())).await.unwrap();

    // It comes back with a new invitation, and leaves by itself.
    let invite = host.call::<Invite>(Empty {}).await.invite;
    guest.call::<Join>(JoinParams { invite }).await;
    guest.call::<Leave>(Empty {}).await;
    until(&mut host, |group| group.as_ref().unwrap().cores.len() == 1).await;
}

#[tokio::test]
async fn a_machine_goes_by_the_name_its_owner_gave_it() {
    let folder = Folder::new();
    let named = [("BOITE_MACHINE_NAME", " Build server ".to_string())];
    let core = Core::start_with(&folder, named).await;
    let (_, welcome, _) = Client::connect(&core.url, &core.token, "test").await.unwrap();
    assert_eq!(welcome.core.hostname, "Build server", "to the apps");
    assert_eq!(core.call::<Identity>(Empty {}).await.name, "Build server", "to the agents of the others");
    let group = core.call::<Create>(NameParams { name: "Home".into() }).await;
    assert_eq!(group.cores[0].name, "Build server", "to the group");
    core.stop().await;
}

#[tokio::test]
async fn two_machines_are_one_group() {
    let folders = [Folder::new(), Folder::new()];
    live(Core::start(&folders[0]).await, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn a_machine_that_did_not_change_yet_joins() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[1]).await else { return };
    live(Core::start(&folders[0]).await, shipped, &folders).await;
}

#[tokio::test]
async fn a_new_machine_joins_those_that_did_not_change_yet() {
    let folders = [Folder::new(), Folder::new()];
    let Some(shipped) = Core::shipped(&folders[0]).await else { return };
    live(shipped, Core::start(&folders[1]).await, &folders).await;
}

#[tokio::test]
async fn a_machine_that_was_off_hears_what_it_missed() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (_, guest_id) = join(&mut host, &mut guest).await;
    guest.crash().await;
    host.call::<Rename>(NameParams { name: "House".into() }).await;
    let mut guest = Core::start(&folders[1]).await;
    until(&mut guest, |group| group.as_ref().unwrap().name == "House").await;

    // It is removed while it is off, by a machine that is gone when it comes back and tells it later.
    guest.crash().await;
    host.call::<Remove>(MachineParams { core_id: guest_id }).await;
    let mut guest = Core::start(&folders[1]).await;
    until(&mut guest, Option::is_none).await;
}

/// One that works for the agent of another machine is found, read and written to as that agent is.
#[tokio::test]
async fn an_agent_finds_the_subagents_of_another_machine() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    let near = End::new(&mut host, &folders[0], &host_id).await;
    let far = End::new(&mut guest, &folders[1], &guest_id).await;
    let peer = Peer { read_threads: Some(true), ..host.call::<Identity>(Empty {}).await };
    guest.call::<Trust>(TrustParams { peer }).await;
    let child = spawn(&guest, far.thread, "I sand the door\n/allow rest").await;
    guest.hear::<Requested>(|asked| asked.0.thread_id == child).await;

    let to = End { thread: child, core: guest_id };
    let found = host.ask::<ListContacts>(json!({ "threadId": near.thread })).await;
    assert!(found.agents.iter().any(|one| one.thread_id == child), "{found:?}");
    let found = host.ask::<Search>(json!({ "threadId": near.thread, "query": "sand door" })).await.matches;
    assert!(found.iter().any(|one| one.contact.thread_id == child), "{found:?}");
    let page = host.ask::<Read>(json!({ "threadId": near.thread, "target": to.address() })).await;
    assert_eq!((page.contact.thread_id == child, page.entries.is_empty()), (true, false), "{page:?}");
    let letter = json!({ "threadId": near.thread, "to": to.address(), "text": "Is it smooth?", "requestId": "1" });
    let sent = host.ask::<talk::Send>(letter).await.id;
    assert_eq!(settled(&mut host, &near, &sent).await["status"], "delivered");
}

/// No list has it any more, so the address that the search prints is all there is to read it by.
#[tokio::test]
async fn an_agent_reads_what_another_machine_put_away() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    let near = End::new(&mut host, &folders[0], &host_id).await;
    let far = End::new(&mut guest, &folders[1], &guest_id).await;
    guest.ask::<Archive>(json!({ "threadId": far.thread, "onlyIfIdle": true })).await;
    let line = format!("{guest_id}/{}  ", far.thread);
    let find = commands(["threads find paint shed"]);
    let told = said(&mut host, near.thread, &find).await;
    assert!(!told.contains(&line), "nobody let it read there:\n{told}");

    let peer = Peer { read_threads: Some(true), ..host.call::<Identity>(Empty {}).await };
    guest.call::<Trust>(TrustParams { peer }).await;
    let told = said(&mut host, near.thread, &find).await;
    holds(&told, &[&line, "done: to read only"]);
    let read = commands([format!("threads read {guest_id}/{}", far.thread)]);
    holds(&said(&mut host, near.thread, &read).await, &["done: to read only", "I paint the shed"]);

    // Typed without its machine, it may be at the one that does not answer.
    guest.crash().await;
    let read = commands([format!("threads read {}", far.thread)]);
    holds(&said(&mut host, near.thread, &read).await, &["unavailable, so not searched: "]);
}

#[tokio::test]
async fn a_letter_waits_for_a_machine_that_is_off() {
    let folders = [Folder::new(), Folder::new()];
    let (mut host, mut guest) = (Core::start(&folders[0]).await, Core::start(&folders[1]).await);
    let (host_id, guest_id) = join(&mut host, &mut guest).await;
    let near = End::new(&mut host, &folders[0], &host_id).await;
    let far = End::new(&mut guest, &folders[1], &guest_id).await;
    guest.crash().await;
    host.refused::<Check>(json!({ "coreId": guest_id })).await;

    let letter = json!({ "threadId": near.thread, "to": far.address(), "text": "Are you up?", "requestId": "1" });
    let sent = host.ask::<talk::Send>(letter).await.id;
    host.hear::<Changed>(|_| true).await;
    let found = host.ask::<ListContacts>(json!({ "threadId": near.thread })).await;
    assert_eq!((found.agents.len(), found.unavailable.len()), (0, 1), "it is named, and nobody there is listed");
    // It has the address by which the other one knows it, since that one comes back with another.
    let port = host.url.rsplit(':').next().unwrap().to_string();
    host.crash().await;

    let mut host = Core::start_as(&folders[0], &["--port", &port], []).await;
    host.subscribe(near.thread).await;
    let mut guest = Core::start(&folders[1]).await;
    assert_eq!(settled(&mut host, &near, &sent).await["status"], "delivered");

    // Whoever does not reach the machine of a file fetches it through the other one.
    let film = [&b"0123456789"[..], &[0; api::attachments::LARGEST as usize]].concat();
    std::fs::write(folders[1].path().join("project/film.mp4"), film).unwrap();
    guest.rests(far.thread).await;
    guest.turn(far.thread, "/run boite attach film.mp4").await;
    let messages = guest.first_messages(far.thread).await;
    let letters = messages.iter().filter(|message| message.head.role == api::messages::Role::System).count();
    assert_eq!(letters, 1, "it came once");
    let film = messages.iter().find_map(|message| match message.parts.last()?.read().ok()? {
        Part::Artifact(film) => Some((message.head.id, film.id)),
        _ => None,
    });
    let (message, film) = film.expect("it is attached");
    let read = json!({ "threadId": far.thread, "messageId": message, "artifactId": film });
    let path = format!("/group/relay/{guest_id}{}", guest.ask::<artifacts::Read>(read).await.url);
    assert_eq!(fetch(&host.url, &path, "Range: bytes=2-4\r\n"), ("206".into(), "234".into()));
    assert_eq!(fetch(&host.url, &format!("/group/relay/{guest_id}/health"), "").0, "404");

    // The reader leaves the group, and nothing goes to it any more.
    host.call::<Remove>(MachineParams { core_id: guest_id }).await;
    let letter = json!({ "threadId": near.thread, "to": far.address(), "text": "Bye", "requestId": "2" });
    assert!(host.refused::<talk::Send>(letter).await.message.contains("not trusted"));
}
