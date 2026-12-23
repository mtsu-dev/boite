//! The services that listen for a key. [`hear`] is the one place where a sound leaves this machine.

use super::sound::form;
use crate::{error::Error, policy, web};
use api::speech::Service;
use base64::prelude::{BASE64_STANDARD, Engine};
use hyper::{
    Request, StatusCode,
    header::{AUTHORIZATION, CONTENT_TYPE},
};
use serde::Deserialize;
use serde_json::json;
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(60);
const LARGEST: usize = 512 << 10;

pub struct Trouble {
    /// Why there is no text.
    pub why: Error,
    /// The service does not take this key.
    pub is_key: bool,
}

#[derive(Deserialize)]
struct Said {
    text: String,
}

/// The text of a recording, by a service, unless the administrator keeps them here. What a service says of a failure is
/// not repeated: that can hold anything.
pub async fn hear(service: Service, key: &str, language: &str, sound: &[u8]) -> Result<String, Trouble> {
    policy::check_sound().map_err(|why| Trouble { why, is_key: false })?;
    let trouble = |text: String| Trouble { why: Error::Refused(text), is_key: false };
    let refused = |text: String| Trouble { why: Error::Refused(text), is_key: true };
    let name = match service {
        Service::Groq => "groq",
        Service::Openrouter => "openrouter",
    };
    let request = request(service, key, language, sound)
        .map_err(|_| refused(format!("speech: the key of {name} has letters that no key has.")))?;
    let answer = web::whole(web::open(request), LIMIT, LARGEST).await;
    let answer = answer.map_err(|_| trouble(format!("speech: {name} could not be reached.")))?;
    match answer.status() {
        StatusCode::OK => serde_json::from_slice::<Said>(answer.body())
            .map(|said| said.text)
            .map_err(|_| trouble(format!("speech: {name} answered something that is no text."))),
        status @ (StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) => {
            let status = status.as_u16();
            Err(refused(format!(
                "speech: {name} refused the key (HTTP {status}); save a working one in the Voice settings."
            )))
        }
        StatusCode::TOO_MANY_REQUESTS => {
            Err(trouble(format!("speech: {name} takes no more for now (HTTP 429). Try again later.")))
        }
        status => Err(trouble(format!("speech: {name} answered HTTP {status}."))),
    }
}

fn request(service: Service, key: &str, language: &str, sound: &[u8]) -> hyper::http::Result<Request<Vec<u8>>> {
    let (address, kind, body) = match service {
        Service::Groq => {
            let mut fields = vec![("model", "whisper-large-v3-turbo"), ("response_format", "json")];
            fields.extend((!language.is_empty()).then_some(("language", language)));
            let (kind, body) = form(&fields, sound);
            ("https://api.groq.com/openai/v1/audio/transcriptions", kind, body)
        }
        Service::Openrouter => {
            let mut body = json!({
                "model": "openai/whisper-large-v3-turbo",
                "input_audio": { "data": BASE64_STANDARD.encode(sound), "format": "wav" },
            });
            if !language.is_empty() {
                body["language"] = language.into();
            }
            let kind = "application/json".into();
            ("https://openrouter.ai/api/v1/audio/transcriptions", kind, body.to_string().into_bytes())
        }
    };
    Request::post(address).header(AUTHORIZATION, format!("Bearer {key}")).header(CONTENT_TYPE, kind).body(body)
}
