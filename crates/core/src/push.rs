//! Notifications on the devices of the person, by the push service of each browser.
//!
//! News is a row, written in the change it tells of and taken away in the one that hands it over, so it goes out
//! once or not at all. A request goes at once: nobody waits longer than they have to. The end of a turn waits for as
//! long as somebody looks at its conversation, on any screen, and is forgotten if they touch it. One that went well
//! also waits [a while](AT_COMPUTER) for a person who is at a computer, in whichever conversation.

mod seal;

use crate::{
    App, asks,
    devices::{self, LOOK, Paired},
    error::{Error, Result, log, refuse},
    group,
    logs::story,
    policy,
    router::{Ctx, Routes},
    settings::settings,
    store::{Db, Row, Tx},
    team, turns, web, words,
};
use api::{
    DONE, Done, SessionId, ThreadId, Time,
    accounts::{Period, QuotaAlert},
    logs::Level,
    permissions::Permission,
    policy::Rule,
    push::{
        self, Kind, Kinds, Label, Notification, Status, Subscribe, Subscribed, Subscription, Test, Unsubscribe, Values,
        Wanted, excerpt,
    },
    questions::{Question, told},
    secrets::SecretRequest,
    threads::Thread,
    turns::{Turn, TurnStatus},
    windows,
};
use base64::{Engine, prelude::BASE64_URL_SAFE_NO_PAD as BASE64};
use hyper::{
    Request, StatusCode, Uri,
    header::{AUTHORIZATION, CONTENT_ENCODING, CONTENT_TYPE},
};
use ring::{
    digest::{SHA256, digest},
    signature::KeyPair,
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::time::Duration;
use tokio::time::sleep;

/// The services of the browsers there are. An address of a device is somewhere this core sends to, so it cannot be
/// just anywhere.
const SERVICES: [&str; 2] = ["fcm.googleapis.com", "updates.push.services.mozilla.com"];
const FAMILIES: [&str; 2] = [".push.apple.com", ".notify.windows.com"];

/// How long what is done waits, from the end of its turn, for a person at a computer to see it there.
const AT_COMPUTER: Duration = Duration::from_secs(2 * 60);

pub fn routes(routes: &mut Routes) {
    routes.read::<Status>(|view, _| {
        let push = devices::own(view, view.caller)?.push;
        let public_key = BASE64.encode(view.app.keys.push.public_key());
        // One that hears of nothing shows its own notifications.
        let subscribed = push.is_some() && policy::check(Rule::NetworkPush).is_ok();
        let mut wanted = push.map(|push| push.wanted).unwrap_or_default();
        wanted.kinds = wanted.kinds.or(subscribed.then(|| Kind::ALL.into()));
        Ok(Subscribed { public_key, subscribed, wanted })
    });
    routes.write::<Subscribe>(subscribe);
    routes.write::<Kinds>(|tx, wanted| {
        let Paired { session, push: Some(push), .. } = devices::own(tx, tx.caller)? else { return Err(off()) };
        change(tx, session.id, Some(Subscription { wanted, ..push }))
    });
    routes.write::<Unsubscribe>(|tx, _| {
        let id = devices::own(tx, tx.caller)?.session.id;
        change(tx, id, None)
    });
    routes.call::<Test, _>(|Ctx { app, caller, .. }, _| async move {
        let paired = app.read(|view| devices::own(view, caller))?;
        let body = "Notifications are connected".into();
        let connected = Label::Connected;
        send(app, &paired, &note(None, "test".into(), body, Some(connected), None)).await?;
        Ok(DONE)
    });
}

fn off() -> Error {
    Error::Because("Turn on the notifications of this device first.".into(), json!({ "says": "push-off" }))
}

fn change(tx: &mut Tx, id: SessionId, push: Option<Subscription>) -> Result<Done> {
    tx.edit::<Paired>(id, |paired| paired.push = push)?;
    Ok(DONE)
}

fn subscribe(tx: &mut Tx, push: Subscription) -> Result<Done> {
    let paired = devices::own(tx, tx.caller)?;
    if let Some(home) = group::notified_by(tx, tx.app, &paired)? {
        refuse!(
            { "says": "push-home", "home": home },
            "notifications of this device come through {home}, the machine it was paired with: enable them there"
        );
    }
    let own = paired.session.id;
    let known = push.endpoint.parse::<Uri>().ok().filter(|to| {
        let bare = to.authority().is_some_and(|authority| Some(authority.as_str()) == to.host());
        let service = to.host().unwrap_or_default();
        let known = SERVICES.contains(&service) || FAMILIES.iter().any(|family| service.ends_with(family));
        to.scheme_str() == Some("https") && bare && known
    });
    if known.is_none() || push.endpoint.len() > 4096 {
        let services = "an Apple, Google, Mozilla or Windows push service";
        return Err(Error::Invalid(format!("push.subscribe endpoint must use HTTPS on {services}")));
    }
    for (name, key, size) in [("p256dh", &push.keys.p256dh, 65), ("auth", &push.keys.auth, 16)] {
        if BASE64.decode(key).map_or(0, |key| key.len()) != size {
            return Err(Error::Invalid(format!("push.subscribe keys.{name} must be a {size}-byte base64url key")));
        }
    }
    seal::seal(&push.keys, b"")
        .map_err(|_| Error::Invalid("push.subscribe keys.p256dh must be a valid P-256 public key".into()))?;
    // The same browser under a new link: the old device is not there any more.
    let same = "WHERE data ->> '$.push.endpoint' = ?1";
    for before in tx.rows::<Paired>(same, [&push.endpoint])? {
        change(tx, before.id(), None)?;
    }
    change(tx, own, Some(push))?;
    let paired = tx.get::<Paired>(own)?;
    group::subscribed(tx, &paired)?;
    Ok(DONE)
}

/// Something to tell, until it is handed over.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct News {
    /// None for what is about no conversation.
    thread_id: Option<ThreadId>,
    at: Time,
    /// When the turn began that it is the end of.
    #[serde(default)]
    since: Option<Time>,
    /// Without its title and its count, which can change until it leaves.
    note: Notification,
    /// Somebody has to answer.
    urgent: bool,
    /// Whoever hears of these kinds has already heard enough.
    covered: Vec<Kind>,
}

fn note(
    thread_id: Option<ThreadId>,
    tag: String,
    body: String,
    label: Option<Label>,
    kind: Option<Kind>,
) -> Notification {
    Notification { title: "Boite".into(), body, thread_id, tag, label, values: None, kind, badge: None, core: None }
}

pub fn permission(tx: &mut Tx, asked: &Permission) -> Result<()> {
    request(tx, asked.thread_id, format!("request-{}", asked.id), &push::permission(asked), Kind::Approvals)
}

pub fn question(tx: &mut Tx, asked: &Question) -> Result<()> {
    request(tx, asked.thread_id, format!("request-{}", asked.id), &told::head(&asked.text), push::question(asked))
}

/// Only that somebody is wanted.
pub fn secret(tx: &mut Tx, asked: &SecretRequest) -> Result<()> {
    request(tx, asked.thread_id, format!("request-{}", asked.id), "", Kind::Questions)
}

/// An agent wants to look at the window of a program. That is in no list of what waits, by which a device takes away the
/// others.
pub fn capture(tx: &mut Tx, thread: ThreadId, asked: &windows::Ask) -> Result<()> {
    let what = format!("Wants to capture {}", asked.process);
    request(tx, thread, format!("window-{}", asked.request_id), &what, Kind::Approvals)
}

fn request(tx: &mut Tx, thread: ThreadId, tag: String, what: &str, kind: Kind) -> Result<()> {
    let (body, label) = match excerpt(what) {
        empty if empty.is_empty() => ("Needs your answer".into(), Some(Label::NeedsYou)),
        body => (body, None),
    };
    let note = note(Some(thread), tag, body, label, Some(kind));
    tell(tx, News { thread_id: Some(thread), at: tx.now, since: None, note, urgent: true, covered: vec![] })
}

/// A plan is nearly used up.
pub fn limit(tx: &mut Tx, alert: &QuotaAlert) -> Result<()> {
    let percent = (100.0 - alert.window.used_percent).floor().max(0.0) as u32;
    let (name, label) = match alert.period {
        Period::Weekly => ("Weekly", Label::LimitWeekly),
        Period::FiveHour => ("5-hour", Label::LimitFiveHour),
    };
    let (tag, body) =
        (format!("limit-{}-{}", alert.account_id, alert.window.id), format!("{name} limit: {percent}% left"));
    let note = Notification {
        title: push::limit(alert),
        values: Some(Values { percent: percent.to_string() }),
        ..note(None, tag, body, Some(label), Some(Kind::Limits))
    };
    tell(tx, News { thread_id: None, at: tx.now, since: None, note, urgent: true, covered: vec![] })
}

/// A turn is over. A stop is the person's own doing, and the result of a helper is for the agent that asked.
pub fn finished(tx: &mut Tx, turn: &Turn) -> Result<()> {
    let (thread, id) = (turn.thread_id, turn.id);
    let failed = turn.status == TurnStatus::Error;
    let about = tx.get::<Thread>(thread)?;
    if !(failed || turn.status == TurnStatus::Done)
        || turns::is_upkeep(turn)
        || team::is_child(tx, &about)?
        || !failed && team::is_awaiting(tx, thread)?
        || !is_heard(tx)?
    {
        return Ok(());
    }
    let (body, label, kind, covered) = if failed {
        // Its own words are often those of a program.
        ("The agent encountered an error".into(), Some(Label::Failed), Kind::Errors, vec![])
    } else {
        let open = asks::questions(tx, Some(thread))?;
        let covered = open.iter().filter(|asked| asked.turn_id == id).map(push::question).collect();
        let said = "SELECT head ->> 'text' FROM messages JOIN parts ON message = messages.seq WHERE turn = ?1
            AND messages.data ->> 'role' = 'assistant' AND head ->> 'type' = 'text' ORDER BY messages.seq DESC, idx DESC";
        let said = tx.all(said, [id], |row| row.get::<_, String>(0))?;
        let last = said.iter().map(|said| excerpt(said)).find(|said| !said.is_empty());
        let label = last.is_none().then_some(Label::Done);
        // The words of a mochi are for its person, where a conversation only says that it is done.
        let is_direct = last.is_some() && about.agent_session_id.is_some();
        let kind = if is_direct { Kind::Direct } else { Kind::Finished };
        (last.unwrap_or_else(|| "Done".into()), label, kind, covered)
    };
    let note = note(Some(thread), format!("turn-{id}"), body, label, Some(kind));
    tell(tx, News { thread_id: Some(thread), at: tx.now, since: turn.started_at, note, urgent: false, covered })
}

fn is_heard(tx: &Tx) -> Result<bool> {
    let here = tx.one::<i64>("SELECT 1 FROM sessions WHERE data ->> 'push' IS NOT NULL LIMIT 1", [])?;
    Ok(here.is_some() || !group::away(tx, tx.app)?.is_empty())
}

fn tell(tx: &mut Tx, mut news: News) -> Result<()> {
    if is_heard(tx)? {
        let about = news.thread_id.map(|thread| tx.get::<Thread>(thread)).transpose()?;
        // What a helper asks is answered in the conversation it works for.
        news.note.thread_id = about.as_ref().and_then(|thread| thread.parent_thread_id).or(news.thread_id);
        if about.is_some_and(|thread| thread.is_private()) {
            // A device keeps what it showed for longer than such a conversation lasts.
            let label = if news.note.kind == Some(Kind::Finished) { Label::Done } else { Label::NeedsYou };
            news.note.body = "Incognito conversation".into();
            news.note.label.get_or_insert(label);
        }
        tx.insert("INSERT INTO news (data) VALUES (?1)", [serde_json::to_string(&news)?])?;
        tx.then(|app| app.news.notify_one());
    }
    Ok(())
}

/// Somebody says that they read a conversation, and hears no more of what ended there. Who is asked still is.
pub fn read(tx: &mut Tx, thread: ThreadId) -> Result<()> {
    tx.execute("DELETE FROM news WHERE thread = ?1 AND NOT data ->> 'urgent'", [thread])?;
    Ok(())
}

impl News {
    /// Until when it waits. `watched` is how long its conversation is looked at, and `at_computer` any other.
    fn waits(&self, now: Time, watched: Option<Time>, at_computer: Option<Time>) -> Option<Time> {
        if self.urgent {
            return None;
        }
        let at_computer = at_computer.filter(|_| self.note.kind == Some(Kind::Finished));
        let at_computer = at_computer.map(|until| until.min(self.at + AT_COMPUTER));
        watched.max(at_computer).filter(|until| *until > now)
    }
}

/// Hands over what is due, whenever there is news or a look at a conversation is over.
pub fn start(app: &'static App) {
    let began = Time::now();
    host::task::spawn(async move {
        loop {
            let next = hand_over(app, began).unwrap_or_else(|error| {
                log!("notifications: {error:?}");
                None
            });
            tokio::select! {
                () = app.news.notified() => {}
                () = sleep(next.map_or_else(Default::default, |next| next - Time::now())), if next.is_some() => {}
            }
        }
    });
}

/// Gives the moment to look again, if something waits for somebody who looks.
fn hand_over(app: &'static App, began: Time) -> Result<Option<Time>> {
    if app.read(|view| view.one::<i64>("SELECT 1 FROM news LIMIT 1", []))?.is_none() {
        return Ok(None);
    }
    let (due, through, next) = app.write(|tx| {
        let mut next: Option<Time> = None;
        let (mut due, mut through) = (vec![], vec![]);
        let read = |row: &rusqlite::Row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?));
        for (seq, news) in tx.all("SELECT seq, data FROM news ORDER BY seq", [], read)? {
            let news: News = serde_json::from_str(&news)?;
            // What a helper asks leads to the conversation that it works for, and is said there too.
            let shown = [news.thread_id, news.note.thread_id].into_iter().flatten();
            let looks: Vec<_> =
                shown.flat_map(|thread| tx.app.hub.lock().looking(thread).collect::<Vec<_>>()).collect();
            // Whoever was at a computer when the last core ended has yet to come back to this one.
            let returning = (news.since.unwrap_or(news.at) < began).then(|| began + LOOK);
            let at_computer = tx.app.hub.lock().at_computer().max(returning);
            let watched = looks.iter().map(|(_, until)| *until).max();
            // A core that ends sends its clients away. Nobody left for that: the next one has what waits. It says that
            // it ends before they go, so this is asked once they were counted.
            if !news.urgent && app.ending.borrow().is_some() {
                continue;
            }
            if let Some(until) = news.waits(tx.now, watched, at_computer) {
                next = Some(next.map_or(until, |next| next.min(until)));
                continue;
            }
            tx.execute("DELETE FROM news WHERE seq = ?1", [seq])?;
            let note = match news.thread_id {
                None => news.note,
                Some(id) => {
                    let Some(thread) = tx.find::<Thread>(id)? else { continue };
                    let title = if thread.is_private() { news.note.title } else { words::start(&thread.title, 200) };
                    Notification { title, ..news.note }
                }
            };
            // A device hears nothing of an incognito conversation of somebody else, and counts none.
            let note_for = |paired: &Paired| -> Result<Option<Notification>> {
                let (live, who) = (tx.app.hub.lock().live().clone(), paired.caller());
                if news.thread_id.is_some_and(|thread| live.hides(thread, who)) {
                    return Ok(None);
                }
                let badge = badge(tx, news.thread_id, &live.hidden(who))?;
                Ok(Some(Notification { badge: Some(badge), ..note.clone() }))
            };
            for paired in tx.rows::<Paired>("WHERE data ->> 'push' IS NOT NULL", [])? {
                let looks = looks.iter().any(|(who, _)| devices::is(*who, paired.id()));
                let wants = paired.push.as_ref().is_some_and(|push| wants(&push.wanted, note.kind, &news.covered));
                if wants
                    && !looks
                    && let Some(note) = note_for(&paired)?
                {
                    due.push((paired, note));
                }
            }
            for away in group::away(tx, tx.app)? {
                if !looks.iter().any(|(who, _)| devices::is(*who, away.paired.id()))
                    && let Some(note) = note_for(&away.paired)?
                {
                    through.push((away, note, news.covered.clone()));
                }
            }
        }
        Ok((due, through, next))
    })?;
    for (away, note, covered) in through {
        host::task::spawn(group::forward(app, away, note, covered));
    }
    for (paired, note) in due {
        host::task::spawn(async move { send(app, &paired, &note).await });
    }
    Ok(next)
}

/// News of another machine for a device of this one: whether it is subscribed. Its icon counts what waits at both.
pub fn relayed(app: &'static App, from: &str, paired: Paired, note: Notification, covered: &[Kind]) -> Result<bool> {
    let Some(push) = &paired.push else { return Ok(false) };
    if wants(&push.wanted, note.kind, covered) {
        let badge =
            note.badge.unwrap_or_default() + app.read(|view| badge(view, None, &view.live.hidden(paired.caller())))?;
        // It never takes the place of news of this machine.
        let tag = format!("{}:{}", &from[..16], note.tag);
        let note = Notification { tag, badge: Some(badge), core: Some(from.into()), ..note };
        host::task::spawn(async move { send(app, &paired, &note).await });
    }
    Ok(true)
}

/// The first of them in the words of `threads_calling`.
const WAITING: &str = "SELECT count(*) FROM (
    SELECT id FROM threads INDEXED BY threads_calling
      WHERE NOT archived AND (data ->> 'unread' OR data ->> 'status' = 'waiting')
    UNION SELECT id FROM threads WHERE NOT archived AND id IN (SELECT ?1 UNION ALL SELECT thread FROM questions))
    WHERE id NOT IN (SELECT value FROM json_each(?2))";

/// How many conversations wait for the person, this one with them if there is one, and none of the hidden ones.
fn badge(db: &Db, thread: Option<ThreadId>, hidden: &[ThreadId]) -> Result<u32> {
    Ok(db.one(WAITING, (thread, serde_json::to_string(hidden)?))?.unwrap_or_default())
}

fn wants(wanted: &Wanted, kind: Option<Kind>, covered: &[Kind]) -> bool {
    if covered.iter().any(|other| wants(wanted, Some(*other), &[])) {
        return false;
    }
    let Some(kind) = kind else { return true };
    match (&wanted.phone_kinds, &wanted.kinds) {
        (Some(kinds), _) => kinds.contains(&kind),
        (None, Some(kinds)) => kinds.contains(&kind.wide()),
        (None, None) => true,
    }
}

async fn send(app: &'static App, paired: &Paired, note: &Notification) -> Result<()> {
    let Some(push) = &paired.push else { return Err(off()) };
    policy::check(Rule::NetworkPush)?;
    let service: Uri = push.endpoint.parse()?;
    let service = service.host().unwrap_or_default();
    let owner = app.read(|view| settings(view))?.public_url;
    let owner = owner.as_ref().map_or("https://github.com/mtsu-dev/boite", |own| &own.0);
    let core = note.core.clone().or_else(|| paired.has_key().then(|| app.keys.id.clone()));
    let sealed = seal::seal(&push.keys, &serde_json::to_vec(&Notification { core, ..note.clone() })?)?;
    let request = Request::post(&push.endpoint)
        .header(AUTHORIZATION, seal::sign(&app.keys.push, &format!("https://{service}"), owner)?)
        .header(CONTENT_ENCODING, "aes128gcm")
        .header(CONTENT_TYPE, "application/octet-stream")
        // Half a day, for a phone that was off or without a network for a night.
        .header("ttl", "43200")
        // Android keeps any other one until the phone is taken in hand, and each of these is for a person to read.
        .header("urgency", "high")
        // It takes the place of an older one about the same thing that still waits there.
        .header("topic", &BASE64.encode(digest(&SHA256, note.tag.as_bytes()))[..32])
        .body(sealed)?;
    let status = match web::send(request).await {
        Ok(answer) if answer.status().is_success() => return Ok(()),
        Ok(answer) => Some(answer.status()),
        Err(_) => None,
    };
    let id = paired.id();
    if matches!(status, Some(StatusCode::NOT_FOUND | StatusCode::GONE)) {
        app.write(|tx| {
            let now = tx.find::<Paired>(id)?.and_then(|paired| paired.push);
            let same = now.is_some_and(|now| now.endpoint == push.endpoint);
            if same { change(tx, id, None).map(drop) } else { Ok(()) }
        })?;
    }
    // Nothing else: the rest of the address is the device's own, and an error can hold it.
    let why = status.map_or_else(|| "it did not answer".into(), |status| status.as_u16().to_string());
    let message = format!("A notification for {id} by {service} failed: {why}");
    story::told(Level::Warn, "push", "push.failed", message, serde_json::Value::Null);
    refuse!({ "says": "push-failed", "why": why }, "The notification could not be delivered: {why}.")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_is_done_waits_for_a_person_at_a_computer_and_not_for_long() {
        let news = |kind, urgent| {
            let note = note(None, String::new(), String::new(), None, Some(kind));
            News { thread_id: None, at: Time(0), since: None, note, urgent, covered: vec![] }
        };
        let after = |seconds: i64| Time(seconds * 1000);
        let done = news(Kind::Finished, false);
        assert_eq!(done.waits(after(1), None, None), None);
        assert_eq!(done.waits(after(1), None, Some(after(25))), Some(after(25)));
        assert_eq!(done.waits(after(26), None, Some(after(25))), None, "they left");
        assert_eq!(done.waits(after(119), None, Some(after(144))), Some(after(120)));
        assert_eq!(done.waits(after(120), None, Some(after(145))), None, "that is long enough");
        assert_eq!(done.waits(after(120), Some(after(145)), None), Some(after(145)), "they look at it");
        for (kind, urgent) in [(Kind::Errors, false), (Kind::Direct, false), (Kind::Questions, true)] {
            assert_eq!(news(kind, urgent).waits(after(1), None, Some(after(25))), None, "{kind:?}");
        }
    }

    #[test]
    fn a_notification_counts_those_that_wait_without_opening_the_others() {
        let db = Db::empty();
        let put = |table: &str, id: ThreadId, row: serde_json::Value| {
            let sql = format!("INSERT INTO {table} (id, data) VALUES (?1, ?2)");
            db.all(&sql, (id, row.to_string()), |_| Ok(())).unwrap();
        };
        let [read, unread, waits, asks, away] = [(); 5].map(|()| ThreadId::new());
        put("threads", read, json!({ "archived": false, "unread": false, "status": "idle" }));
        put("threads", unread, json!({ "archived": false, "unread": true, "status": "waiting" }));
        put("threads", waits, json!({ "archived": false, "status": "waiting" }));
        put("threads", asks, json!({ "archived": false, "status": "running" }));
        put("threads", away, json!({ "archived": true, "unread": true, "status": "idle" }));
        put("questions", asks, json!({ "threadId": asks }));
        assert_eq!(badge(&db, None, &[]).unwrap(), 3);
        assert_eq!(badge(&db, Some(read), &[]).unwrap(), 4);
        assert_eq!(badge(&db, None, &[unread]).unwrap(), 2);
        assert_eq!([unread, asks, away].map(|thread| badge(&db, Some(thread), &[]).unwrap()), [3; 3]);
        let plan = db.plan(WAITING);
        assert!(plan.contains("INDEX threads_calling"), "{plan}");
        assert_eq!(plan.matches("SCAN threads").count(), 1, "{plan}");
    }
}
