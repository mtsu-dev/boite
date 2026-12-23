//! What OpenCode is told in its inline configuration, which is above every file of the person.

use serde_json::{Map, Value, json};

/// The variable it reads it from.
pub const INLINE: &str = "OPENCODE_CONFIG_CONTENT";

/// The configuration that is there, which may have comments and a comma too many. `None` when it is not one: OpenCode
/// refuses it as well, and it stays as it is.
pub fn read(text: Option<&str>) -> Option<Map<String, Value>> {
    match text {
        Some(text) if !text.trim().is_empty() => serde_json::from_str(&strict(text)).ok(),
        Some(_) | None => Some(Map::new()),
    }
}

/// The object at a name, made if it is not one.
pub fn section<'a>(config: &'a mut Map<String, Value>, name: &str) -> &'a mut Map<String, Value> {
    let place = config.entry(name).or_insert_with(|| json!({}));
    if !place.is_object() {
        *place = json!({});
    }
    place.as_object_mut().expect("it is one now")
}

/// Whether OpenCode 2 may sum up a conversation beside the answer.
pub fn compacts_beside(config: &mut Map<String, Value>, may: bool) {
    section(config, "experimental").insert("background_compaction".into(), json!(may));
}

/// The servers of Boite, and how much of the window is to stay free.
pub fn lead(config: &mut Map<String, Value>, servers: &Map<String, Value>, buffer: Option<u64>) {
    if !servers.is_empty() {
        let has_group = config.get("mcp").is_some_and(|told| told["servers"].is_object());
        let mcp = section(config, "mcp");
        let place = if has_group { section(mcp, "servers") } else { mcp };
        place.extend(servers.clone());
    }
    if let Some(buffer) = buffer {
        section(config, "compaction").insert("buffer".into(), json!(buffer));
    }
}

/// The servers as the protocol names them, as OpenCode reads them.
pub fn servers(told: &Value) -> Map<String, Value> {
    let server = |told: &Value| {
        let header = |header: &Value| Some((header["name"].as_str()?.to_string(), header["value"].clone()));
        let headers: Map<_, _> = crate::read::list(&told["headers"]).filter_map(header).collect();
        let server =
            json!({ "type": "remote", "url": told["url"], "headers": headers, "oauth": false, "enabled": true });
        Some((told["name"].as_str()?.to_string(), server))
    };
    crate::read::list(told).filter_map(server).collect()
}

/// The same JSON without its comments, nor a comma before what closes.
fn strict(text: &str) -> String {
    let (mut out, mut chars) = (String::new(), text.chars().peekable());
    let mut is_text = false;
    while let Some(next) = chars.next() {
        match next {
            '\\' if is_text => {
                out.push(next);
                out.extend(chars.next());
                continue;
            }
            '"' => is_text = !is_text,
            '/' if !is_text && chars.peek() == Some(&'/') => {
                while chars.next_if(|next| *next != '\n').is_some() {}
                continue;
            }
            '/' if !is_text && chars.peek() == Some(&'*') => {
                let mut last = ' ';
                for next in chars.by_ref().skip(1) {
                    if last == '*' && next == '/' {
                        break;
                    }
                    last = next;
                }
                continue;
            }
            '}' | ']' if !is_text => {
                let kept = out.trim_end();
                if kept.ends_with(',') {
                    out.truncate(kept.len() - 1);
                }
            }
            _ => {}
        }
        out.push(next);
    }
    out
}
