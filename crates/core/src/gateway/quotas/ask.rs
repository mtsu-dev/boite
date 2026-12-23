//! What Douane answers when it is asked how much of its plans is used. Nothing of an answer goes in an error: a page of
//! a gateway can repeat the key.

use super::super::Address;
use crate::{
    error::{Error, Result},
    web,
};
use bytes::Bytes;
use http_body_util::LengthLimitError;
use hyper::{
    Method, Request, Response, StatusCode,
    header::{ACCEPT, ALLOW, AUTHORIZATION},
};
use serde_json::Value;
use std::time::Duration;

const PATIENCE: Duration = Duration::from_secs(15);
const LARGEST: usize = 1 << 20;

/// Its page, or nothing from an older one, which has none. With `refresh` it reads every account before it answers.
pub async fn ask(to: &Address, refresh: bool) -> Result<Option<Value>> {
    let page = if refresh { "quotas?refresh=1" } else { "quotas" };
    let answer = get(to, Method::GET, format!("{}/{page}", to.api)).await?;
    match answer.status() {
        StatusCode::NOT_FOUND => Ok(None),
        StatusCode::UNAUTHORIZED => Err(Error::Unavailable(to.refused())),
        status if !status.is_success() => {
            Err(Error::Unavailable(format!("Douane quotas returned HTTP {}.", status.as_u16())))
        }
        _ if answer.body().is_empty() => Err(Error::Unavailable("Douane quotas returned an empty response.".into())),
        _ => {
            let said: Value = serde_json::from_slice(answer.body())
                .map_err(|_| Error::Unavailable("Douane quotas returned invalid JSON.".into()))?;
            if !said["providers"].is_array() {
                let message = "Douane quotas expected an object with a providers array.";
                return Err(Error::Unavailable(message.into()));
            }
            Ok(Some(said))
        }
    }
}

/// Whether it has the pages that Muse's own program asks for. An older one has accounts of Meta without them, and
/// nothing is posted to find out.
pub async fn serves_muse(to: &Address) -> bool {
    let base = format!("{}/muse-code", to.root());
    let is_model = |row: &Value| {
        row["id"].as_str().is_some_and(|id| !id.is_empty()) && row["metadata"]["muse-code"]["name"].is_string()
    };
    let has_models = get(to, Method::GET, format!("{base}/models")).await.is_ok_and(|answer| {
        let said: Value = serde_json::from_slice(answer.body()).unwrap_or_default();
        answer.status().is_success() && said["data"].as_array().is_some_and(|rows| rows.iter().any(is_model))
    });
    has_models
        && get(to, Method::OPTIONS, format!("{base}/responses")).await.is_ok_and(|answer| {
            let allowed = answer.headers().get(ALLOW).and_then(|methods| methods.to_str().ok()).unwrap_or_default();
            (answer.status().is_success() || answer.status() == StatusCode::METHOD_NOT_ALLOWED)
                && allowed.split(',').any(|method| method.trim().eq_ignore_ascii_case("POST"))
        })
}

async fn get(to: &Address, method: Method, address: String) -> Result<Response<Bytes>> {
    let request = Request::builder()
        .method(method)
        .uri(address)
        .header(AUTHORIZATION, format!("Bearer {}", to.key()))
        .header(ACCEPT, "application/json")
        .body(vec![])?;
    let away = || Error::Unavailable("Douane quotas could not reach the configured API URL.".into());
    match web::whole(web::open(request), PATIENCE, LARGEST).await {
        // The key goes nowhere but where its owner sent it.
        Ok(answer) if answer.status().is_redirection() => Err(away()),
        Ok(answer) => Ok(answer),
        Err(error) if error.is::<LengthLimitError>() => {
            Err(Error::Unavailable(format!("Douane quotas response exceeded {LARGEST} bytes.")))
        }
        Err(_) => Err(away()),
    }
}
