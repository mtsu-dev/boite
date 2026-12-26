//! The notices that tell an outside agent to look: each says that there is something to read, and not what.

use super::{
    check_open, live,
    talk::{Item, Kind, State, Talk},
};
use crate::{
    App,
    error::{Result, log, refuse},
    mochis::Mochi,
    router::Ctx,
    store::{Document, Tx},
    timers::{self, Timer},
    token, web,
};
use api::{
    RemoteId, Time,
    remote::{Access, AccessParams, Outcome, Tried, Went},
};
use hyper::{
    Request, StatusCode, Uri,
    header::{CONTENT_TYPE, USER_AGENT},
};
use serde_json::json;
use std::{env, time::Duration};
use tokio::time::timeout;

const MINUTE: Duration = Duration::from_secs(60);
/// How long the other side has to take one, and what is waited before it is sent again.
const PATIENCE: Duration = Duration::from_secs(10);
const AGAIN: [Duration; 3] = [Duration::from_secs(1), Duration::from_secs(5), Duration::from_secs(30)];

/// The hosts on the person's own network that a notice may go to, and without encryption.
fn is_allowed(host: &str) -> bool {
    let allowed = env::var("BOITE_REMOTE_NOTICE_ALLOWED_HOSTS").unwrap_or_default();
    allowed
        .split(',')
        .any(|one| one.trim().trim_matches(['[', ']']).eq_ignore_ascii_case(host.trim_matches(['[', ']'])))
}

/// Where a notice may be sent, as it is kept.
pub fn address(url: &str) -> Result<String> {
    let uri = url.parse::<Uri>().ok().filter(|_| url.len() <= 2048 && !url.contains('#'));
    let is_good = |uri: &Uri| {
        let host = uri.host().unwrap_or_default();
        let way = uri.scheme_str() == Some("https") || uri.scheme_str() == Some("http") && is_allowed(host);
        way && !host.is_empty() && !uri.authority().is_some_and(|authority| authority.as_str().contains('@'))
    };
    match uri.filter(is_good) {
        Some(uri) => Ok(uri.to_string()),
        None => refuse!(
            "value.notifyUrl: expected an HTTPS URL without a user name, password or fragment, up to 2048 characters"
        ),
    }
}

/// The name and the value of a line such as `Authorization: Bearer abc`. What is wrong with it is said without it.
pub fn header(line: &str) -> Result<(&str, &str)> {
    const OURS: [&str; 8] = [
        "host",
        "content-length",
        "cookie",
        "transfer-encoding",
        "content-type",
        "user-agent",
        "idempotency-key",
        "connection",
    ];
    let Some((name, value)) = line.split_once(':') else {
        refuse!("value.notifyHeader: expected one header line, such as Authorization: Bearer <token>");
    };
    let (name, value) = (name.trim(), value.trim());
    let is_plain = |letter: char| letter.is_ascii_alphanumeric() || letter == '-';
    if name.is_empty() || name.len() > 64 || !name.chars().all(is_plain) {
        refuse!("value.notifyHeader: expected a header name of 1 to 64 letters, digits or hyphens");
    }
    if OURS.contains(&&*name.to_lowercase()) {
        refuse!("value.notifyHeader: {name} is set by Boite; expected another header, such as Authorization");
    }
    if value.is_empty() || value.len() > 4096 || !value.bytes().all(|byte| (b' '..=b'~').contains(&byte)) {
        refuse!("value.notifyHeader: expected a value of 1 to 4096 printable ASCII characters");
    }
    Ok((name, value))
}

/// The person sees at once how a notice goes.
pub async fn test(Ctx { app, .. }: Ctx, AccessParams { access_id }: AccessParams) -> Result<Tried> {
    let access = app.read(|view| {
        check_open(view)?;
        view.get::<Access>(access_id)
    })?;
    if access.notify.url.is_none() {
        refuse!({ "says": "remote-notify" }, "Set a notify URL before testing it.");
    }
    let (cursor, at) = (token::id::<25>("test-"), Time::now());
    let notice = Item { cursor, request_id: None, kind: Kind::Test, state: State::Done, text: String::new(), at };
    let (outcome, _) = post(app, &access, &notice).await?;
    app.write(|tx| {
        let access = stamp(tx, access_id, |access| &mut access.last_notice, outcome)?.unwrap_or(access);
        Ok(Tried { access, outcome })
    })
}

/// The first notice that has not arrived goes out.
pub fn due(tx: &mut Tx, id: RemoteId) -> Result<()> {
    let mut talk = Talk::of(tx, id)?;
    let Some((access, _)) = live(tx, id)? else {
        (talk.outbox, talk.tries) = (vec![], 0);
        return talk.keep(tx, id);
    };
    let Some(notice) = talk.outbox.first().cloned() else { return Ok(()) };
    // A core that ends before it has the answer leaves it to the next one.
    timers::set(tx, &Timer::Notice(id), tx.now + PATIENCE * 2)?;
    tx.then(move |app| drop(host::task::spawn(deliver(app, access, notice))));
    Ok(())
}

async fn deliver(app: &'static App, access: Access, notice: Item) {
    let sent = post(app, &access, &notice).await.and_then(|(outcome, again)| {
        app.write(|tx| {
            if stamp(tx, access.id, |access| &mut access.last_notice, outcome)?.is_some() {
                went(tx, access.id, &notice.cursor, again)?;
            }
            Ok(())
        })
    });
    if let Err(error) = sent {
        log!("a notice of {}: {error:?}", access.id);
    }
}

/// A notice was sent: it goes `again` a little later, or makes place for the next one.
fn went(tx: &mut Tx, id: RemoteId, cursor: &str, again: bool) -> Result<()> {
    let mut talk = Talk::of(tx, id)?;
    if talk.outbox.first().is_none_or(|first| first.cursor != cursor) {
        return Ok(());
    }
    let next = if let Some(wait) = AGAIN.get(talk.tries).filter(|_| again) {
        talk.tries += 1;
        Some(tx.now + *wait)
    } else {
        talk.outbox.remove(0);
        talk.tries = 0;
        (!talk.outbox.is_empty()).then_some(tx.now)
    };
    match next {
        Some(at) => timers::set(tx, &Timer::Notice(id), at)?,
        None => timers::unset(tx, &Timer::Notice(id))?,
    }
    talk.keep(tx, id)
}

/// Sends a notice, and answers also whether it is worth another try.
async fn post(app: &'static App, access: &Access, notice: &Item) -> Result<(Outcome, bool)> {
    let went = |outcome, status, again| Ok((Outcome { at: Time::now(), outcome, status }, again));
    let Some(url) = &access.notify.url else { return went(Went::Refused, None, false) };
    let uri = url.parse::<Uri>()?;
    let host = uri.host().unwrap_or_default();
    let spot = if is_allowed(host) {
        None
    } else {
        match web::public(host, uri.port_u16().unwrap_or(443)).await {
            Ok(Some(spot)) if uri.scheme_str() == Some("https") => Some(spot),
            Ok(_) => return went(Went::Refused, None, false),
            Err(_) => return went(Went::Failed, None, true),
        }
    };
    let mochi = app.read(|view| view.get::<Mochi>(access.agent_id))?;
    let mut body = json!({ "event": notice.kind, "mochi": mochi.name(), "access": access.id, "cursor": notice.cursor,
        "at": notice.at.iso() });
    if let Some(request) = &notice.request_id {
        body["requestId"] = json!(request);
    }
    let mut request = Request::post(url)
        .header(CONTENT_TYPE, "application/json")
        .header(USER_AGENT, "Boite")
        .header("idempotency-key", format!("{}:{}", access.id, notice.cursor));
    if let Some(line) = app.mcp.safe.remote(access.id).header {
        let (name, value) = header(&line)?;
        request = request.header(name, value);
    }
    match timeout(PATIENCE, web::open_at(request.body(serde_json::to_vec(&body)?)?, spot)).await {
        Ok(Ok(answer)) => {
            let status = answer.status();
            let again = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            went(if status.is_success() { Went::Ok } else { Went::Failed }, Some(status.as_u16()), again)
        }
        _ => went(Went::Failed, None, true),
    }
}

/// Notes how a call or a notice went, once a minute as long as it goes the same way. What came slowly says nothing over
/// what came after it.
pub fn stamp(
    tx: &mut Tx,
    id: RemoteId,
    last: impl Fn(&mut Access) -> &mut Option<Outcome>,
    now: Outcome,
) -> Result<Option<Access>> {
    let Some(mut access) = tx.find::<Access>(id)? else { return Ok(None) };
    let is_news = |before: Outcome| (before.outcome, before.status) != (now.outcome, now.status);
    let is_due = |before: Outcome| before.at <= now.at && is_news(before) || before.at + MINUTE <= now.at;
    if last(&mut access).is_none_or(is_due) {
        *last(&mut access) = Some(now);
        access.config_revision.get_or_insert(access.revision);
        access.revision += 1;
        access.updated_at = tx.now;
        tx.put(&access)?;
    }
    Ok(Some(access))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_goes_to_an_address_that_hides_nothing() {
        let cases = [
            ("https://bot.example/hook?a=1", true),
            ("http://bot.example/hook", false),
            ("https://user:word@bot.example/", false),
            ("https://bot.example/#part", false),
            ("bot.example", false),
            ("https:///hook", false),
        ];
        for (url, is_good) in cases {
            assert_eq!(address(url).is_ok(), is_good, "{url}");
        }
    }

    #[test]
    fn a_header_is_one_that_boite_does_not_set() {
        let cases = [
            ("Authorization: Bearer abc", true),
            ("X-Key:abc", true),
            ("Authorization", false),
            (": abc", false),
            ("Host: other", false),
            ("X Key: abc", false),
            ("X-Key:", false),
            ("X-Key: a\r\nHost: b", false),
        ];
        for (line, is_good) in cases {
            assert_eq!(header(line).is_ok(), is_good, "{line}");
        }
    }
}
