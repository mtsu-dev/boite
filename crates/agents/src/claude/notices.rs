//! What Claude Code says of itself beside the answer: something of the conversation was lost, or another model took over.
//! The turn goes on.

use crate::read::{list, words};
use api::messages::Part;
use serde_json::{Value, json};

/// How many letters of the details a conversation keeps.
const MOST: usize = 500;

/// The line that a conversation shows for it, if it is worth one.
pub(super) fn read(line: &Value) -> Option<Part> {
    let subtype = words(&line["subtype"]);
    let (notice, detail) = match subtype {
        "session_writes_lost" => writes_lost(line),
        "file_attachments_missing" => attachments_missing(line),
        "instruction_size_warning" => instructions_large(line)?,
        "mirror_error" => mirror_failed(line),
        "model_refusal_fallback" => model_fallback(line)?,
        _ => return None,
    };
    Some(Part::Notice { notice, detail: format!("{subtype}: {detail}").chars().take(MOST).collect() })
}

/// The model that answers in the place of the one that refused, unless it only did so for an agent of its own.
pub(super) fn fell_back(line: &Value) -> Option<&str> {
    let is_ours = line["subtype"] == "model_refusal_fallback" && line["scope"] != "local";
    said(&line["fallback_model"]).filter(|_| is_ours)
}

fn writes_lost(line: &Value) -> (Value, String) {
    let (code, lost) = (said(&line["error_code"]), all(&line["lost"]));
    let cause = match code {
        Some("ENOSPC") => "disk_full",
        Some("EDQUOT") => "quota",
        _ => "other",
    };
    // One that nobody knows yet is taken for the worst, the conversation itself.
    let transcript = lost.is_empty() || lost.iter().any(|lost| *lost != "global_config");
    let named = |what, names: Vec<_>| (!names.is_empty()).then(|| format!("{what} {}", names.join(", ")));
    let sessions = named("sessions", all(&line["transcript_session_ids"]));
    let detail = [Some(code.unwrap_or("unknown error").into()), named("lost", lost), sessions];
    (json!({ "kind": "writes_lost", "cause": cause, "transcript": transcript }), joined(detail))
}

fn attachments_missing(line: &Value) -> (Value, String) {
    let file = |file: &Value| {
        format!("{} ({})", said(&file["file_uuid"]).unwrap_or("?"), said(&file["reason"]).unwrap_or("?"))
    };
    let files = list(&line["missing"]).map(file).collect::<Vec<_>>();
    let missing = files.len().max(1) as u64;
    let sent = line["sent_count"].as_u64().unwrap_or(missing).max(missing);
    let message = said(&line["message_uuid"]).map(|message| format!("message {message}"));
    let detail = [message, (!files.is_empty()).then(|| files.join(", "))];
    (json!({ "kind": "attachments_missing", "missing": missing, "sent": sent }), joined(detail))
}

fn instructions_large(line: &Value) -> Option<(Value, String)> {
    let (chars, limit) = line["total_chars"].as_u64().zip(line["total_limit_chars"].as_u64())?;
    let files = line["file_count"].as_u64().unwrap_or(1);
    let counted = format!("{chars} chars in {files} {}, limit {limit}", if files == 1 { "file" } else { "files" });
    let largest = line["largest_chars"].as_u64().map(|largest| format!("largest {largest}"));
    let notice = json!({ "kind": "instructions_large", "chars": chars, "limit": limit, "files": files });
    Some((notice, joined([Some(counted), largest])))
}

fn mirror_failed(line: &Value) -> (Value, String) {
    let key = &line["key"];
    let named = |what: &str, field: &str| said(&key[field]).map(|name| format!("{what}{name}"));
    let place = [named("project ", "projectKey"), named("session ", "sessionId"), named("", "subpath")];
    let place = place.into_iter().flatten().collect::<Vec<_>>().join(", ");
    let detail = [Some(said(&line["error"]).unwrap_or("unknown error").into()), (!place.is_empty()).then_some(place)];
    (json!({ "kind": "mirror_failed" }), joined(detail))
}

fn model_fallback(line: &Value) -> Option<(Value, String)> {
    let (from, to) = said(&line["original_model"]).zip(fell_back(line))?;
    let category = said(&line["api_refusal_category"]).map(|category| format!("category {category}"));
    let notice = json!({ "kind": "model_fallback", "from": from, "to": to });
    Some((notice, joined([Some(format!("{from} to {to}")), category])))
}

fn joined(said: impl IntoIterator<Item = Option<String>>) -> String {
    said.into_iter().flatten().collect::<Vec<_>>().join("; ")
}

fn said(value: &Value) -> Option<&str> {
    value.as_str().map(str::trim).filter(|text| !text.is_empty())
}

fn all(value: &Value) -> Vec<&str> {
    list(value).filter_map(said).collect()
}
