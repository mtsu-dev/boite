//! The page where a provider says how much of a plan is used, asked with the sign-in that its agent keeps.

use crate::{
    error::{Result, refuse},
    web,
};
use api::{Time, accounts::Window};
use bytes::Bytes;
use hyper::{
    Request, Response, StatusCode,
    header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE},
};
use jiff::Timestamp;
use percent_encoding::{NON_ALPHANUMERIC, utf8_percent_encode};
use serde_json::Value;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: usize = 4 << 20;

/// An answer, whatever its status. One that sends elsewhere is none: a sign-in goes nowhere but where it belongs.
pub async fn send(request: Request<Vec<u8>>) -> Option<Response<Bytes>> {
    let answer = web::whole(web::open(request), PATIENCE, LARGEST).await.ok()?;
    (!answer.status().is_redirection()).then_some(answer)
}

/// What the page of `name` says. Nothing when it does not take the token, which may be one to renew.
pub async fn read(name: &str, address: &str, token: &str, more: Option<(&str, &str)>) -> Result<Option<Value>> {
    let request =
        Request::get(address).header(AUTHORIZATION, format!("Bearer {token}")).header(ACCEPT, "application/json");
    let request = more.into_iter().fold(request, |request, (name, value)| request.header(name, value));
    let Some(answer) = send(request.body(vec![])?).await else {
        refuse!(
            { "says": "limits-offline", "name": name },
            "{name} usage request failed. Check the connection and retry."
        );
    };
    match answer.status() {
        StatusCode::UNAUTHORIZED => Ok(None),
        StatusCode::FORBIDDEN => expired(name),
        status if !status.is_success() => refuse!(
            { "says": "limits-http", "name": name, "status": status.as_u16() },
            "{name} usage returned HTTP {}. Retry in five minutes.",
            status.as_u16()
        ),
        _ => match serde_json::from_slice(answer.body()) {
            Ok(said) => Ok(Some(said)),
            Err(_) => {
                refuse!({ "says": "limits-unreadable", "name": name }, "{name} returned an invalid usage response.")
            }
        },
    }
}

pub fn expired<T>(name: &str) -> Result<T> {
    refuse!(
        { "says": "limits-signed-out", "name": name },
        "{name} login expired or has no subscription access. Reconnect in Providers."
    )
}

/// A request for a token, with its fields as a form.
pub fn form(address: &str, fields: &[(&str, &str)]) -> Result<Request<Vec<u8>>> {
    let encode = |text: &str| utf8_percent_encode(text, NON_ALPHANUMERIC).to_string();
    let body: Vec<_> = fields.iter().map(|(name, value)| format!("{name}={}", encode(value))).collect();
    let request = Request::post(address)
        .header(CONTENT_TYPE, "application/x-www-form-urlencoded")
        .header(ACCEPT, "application/json");
    Ok(request.body(body.join("&").into_bytes())?)
}

/// A window as most providers tell of one: its end in seconds, in milliseconds or as a date.
pub fn window(id: &str, label: &str, used: f64, end: &Value) -> Window {
    let resets_at = match end {
        Value::Number(at) => at.as_f64().map(|at| if at < 1e12 { at * 1000.0 } else { at } as i64),
        Value::String(at) => at.parse::<Timestamp>().ok().map(Timestamp::as_millisecond),
        _ => None,
    };
    let used_percent = used.clamp(0.0, 100.0);
    let (id, label, resets_at) = (id.into(), label.into(), resets_at.map(Time));
    Window { id, label, used_percent, resets_at, duration_ms: None, primary: None, outside_percent: None }
}
