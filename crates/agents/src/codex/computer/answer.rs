//! What a tool came to: words, pictures, and the same as values.
//!
//! No picture reaches an agent as text. Each is kept once by whoever asks, and its place stands where it was.

use crate::read::{list, string, words};
use serde_json::{Map, Value, json};

/// The most pictures of one answer that are kept, and the most each may weigh.
const PICTURES: usize = 16;
const HEAVIEST: usize = 32 << 20;
/// How deep the values of an answer are read.
const DEEPEST: usize = 32;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Answer {
    content: Vec<Value>,
    structured: Option<Value>,
    pub is_error: bool,
}

/// One picture, as it came: base64, and what it is.
pub struct Picture<'a> {
    pub data: &'a str,
    pub mime: &'a str,
}

/// An answer of an MCP server.
pub(super) fn of_mcp(told: &Value) -> Option<Answer> {
    let content = told["content"].as_array().filter(|blocks| blocks.iter().all(Value::is_object))?.clone();
    Some(Answer { content, structured: told.get("structuredContent").cloned(), is_error: told["isError"] == true })
}

impl Answer {
    /// A tool said no, in these words.
    pub(super) fn refusal(why: &str) -> Self {
        Self { content: vec![text(why.into())], structured: None, is_error: true }
    }

    /// Its words and its values. `keep` keeps a picture that is new, and says where, or `None` when it is none.
    pub fn read(&self, mut keep: impl FnMut(Picture<'_>) -> Option<String>) -> (String, Option<Value>) {
        let mut kept = Kept { keep: &mut keep, known: vec![], dropped: 0 };
        let mut said: Vec<String> = vec![];
        for block in &self.content {
            match words(&block["type"]) {
                "text" => said.extend(string(&block["text"])),
                "image" => drop(kept.block(block)),
                _ => {}
            }
        }
        let values = self.structured.as_ref().map(|values| kept.without_pictures(values, 0));
        if kept.dropped > 0 {
            let s = if kept.dropped == 1 { "" } else { "s" };
            let megabytes = HEAVIEST >> 20;
            said.push(format!(
                "({} image{s} not saved: at most {PICTURES} per answer, each under {megabytes} MB)",
                kept.dropped
            ));
        }
        (said.join("\n\n"), values)
    }
}

struct Kept<'a> {
    keep: &'a mut dyn FnMut(Picture<'_>) -> Option<String>,
    /// Where each picture is, by its data: an answer repeats them.
    known: Vec<(String, String)>,
    dropped: usize,
}

impl Kept<'_> {
    fn picture(&mut self, data: &str, mime: &str) -> Option<String> {
        let is_base64 = !data.is_empty()
            && data
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte.is_ascii_whitespace() || b"+/=".contains(&byte));
        if !is_base64 {
            return None;
        }
        if let Some((_, place)) = self.known.iter().find(|(known, _)| known == data) {
            return Some(place.clone());
        }
        if self.known.len() >= PICTURES || data.len() / 4 * 3 > HEAVIEST {
            self.dropped += 1;
            return None;
        }
        let place = (self.keep)(Picture { data, mime })?;
        self.known.push((data.into(), place.clone()));
        Some(place)
    }

    fn block(&mut self, block: &Value) -> Option<String> {
        self.picture(words(&block["data"]), block["mimeType"].as_str().unwrap_or("image/png"))
    }

    fn without_pictures(&mut self, value: &Value, depth: usize) -> Value {
        match value {
            _ if depth > DEEPEST => Value::Null,
            Value::String(text) => match data_url(text) {
                Some((mime, data)) => self.picture(data, mime).unwrap_or("(image dropped)".into()).into(),
                None => value.clone(),
            },
            Value::Array(list) => list.iter().map(|item| self.without_pictures(item, depth + 1)).collect(),
            Value::Object(_) if value["type"] == "image" && value["data"].is_string() => match self.block(value) {
                Some(path) => json!({ "type": "image", "path": path }),
                None => json!({ "type": "image", "dropped": true }),
            },
            Value::Object(fields) => {
                let read = |(name, item): (&String, _)| (name.clone(), self.without_pictures(item, depth + 1));
                Value::Object(fields.iter().map(read).collect::<Map<_, _>>())
            }
            _ => value.clone(),
        }
    }
}

/// What a `data:` address holds, when that is a picture or anything else in base64.
fn data_url(text: &str) -> Option<(&str, &str)> {
    let (mime, data) = text.strip_prefix("data:")?.split_once(";base64,")?;
    (mime.contains('/') && !data.is_empty()).then_some((mime, data))
}

fn text(text: String) -> Value {
    json!({ "type": "text", "text": text })
}

/// What the client of Windows gave for a tool, as the broker of macOS would say it: words for an agent, and the values.
pub fn windows(tool: &str, value: &Value) -> Answer {
    let read = match tool {
        "list_apps" => apps(value),
        "list_windows" => value.as_array().and_then(|list| {
            let lines: Option<Vec<String>> = list.iter().map(window).collect();
            Some((lines?.join("\n"), vec![], json!({ "windows": value })))
        }),
        "get_window" => window(value).map(|line| (line, vec![], json!({ "window": value }))),
        "get_window_state" => state(value),
        _ => return Answer { content: vec![text("ok".into())], ..Answer::default() },
    };
    // One that nobody knows yet still reaches whoever asked.
    let (said, pictures, values) = read.unwrap_or_else(|| (value.to_string(), vec![], value.clone()));
    let content = [text(said)].into_iter().chain(pictures).collect();
    Answer { content, structured: Some(values), is_error: false }
}

type Read = (String, Vec<Value>, Value);

fn window(window: &Value) -> Option<String> {
    let (app, id) = (window["app"].as_str()?, window["id"].as_number()?);
    let title = window["title"].as_str().map(|title| format!(" - {}", Value::from(title))).unwrap_or_default();
    Some(format!("{id} - {app}{title}"))
}

fn apps(value: &Value) -> Option<Read> {
    let line = |app: &Value| {
        let id = app["id"].as_str()?;
        let name = app["displayName"].as_str().map(|name| format!("{name} - ")).unwrap_or_default();
        let running = if app["isRunning"] == true { " [running]" } else { "" };
        let windows: Vec<String> = list(&app["windows"]).filter_map(window).collect();
        let windows = if windows.is_empty() { String::new() } else { format!(" - windows: {}", windows.join("; ")) };
        Some(format!("{name}{id}{running}{windows}"))
    };
    let lines: Option<Vec<String>> = value.as_array()?.iter().map(line).collect();
    Some((lines?.join("\n"), vec![], json!({ "apps": value })))
}

fn state(value: &Value) -> Option<Read> {
    let mut lines = vec![format!("window: {}", window(&value["window"])?)];
    let (mut pictures, mut shots) = (vec![], vec![]);
    for shot in list(&value["screenshots"]).filter(|shot| shot.is_object()) {
        let mut about = shot.clone();
        let url = about.as_object_mut().and_then(|about| about.remove("url"));
        let picture = url.as_ref().and_then(Value::as_str).and_then(data_url);
        let picture = picture.map(|(mime, data)| json!({ "type": "image", "data": data, "mimeType": mime }));
        let pair = |one: &str, other: &str| Some((shot[one].as_number()?, shot[other].as_number()?));
        let size = pair("width", "height").map(|(width, height)| format!(" {width}x{height}")).unwrap_or_default();
        let place = pair("originX", "originY").map(|(x, y)| format!(" at ({x}, {y})")).unwrap_or_default();
        let depth = shot["zIndex"].as_number().map_or("0".into(), ToString::to_string);
        lines.push(format!("screenshot {}:{size}{place} z={depth}", words(&shot["id"])));
        about["image"] = json!(picture);
        shots.push(about);
        pictures.extend(picture);
    }
    let seen = &value["accessibility"];
    for name in ["focused_element", "selected_text", "document_text"] {
        lines.extend(seen[name].as_str().map(|text| format!("{name}: {text}")));
    }
    let selected: Vec<String> = list(&seen["selected_elements"])
        .map(|element| string(element).unwrap_or_else(|| element.to_string()))
        .collect();
    if !selected.is_empty() {
        lines.push(format!("selected_elements:\n{}", selected.join("\n")));
    }
    lines.extend(seen["tree"].as_str().map(|tree| format!("accessibility tree:\n{tree}")));
    let seen = if seen.is_object() { seen.clone() } else { Value::Null };
    let values = json!({ "window": value["window"], "accessibility": seen, "screenshots": shots });
    Some((lines.join("\n"), pictures, values))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PNG: &str = "iVBORw0KGgo=";

    /// Keeps every picture in a folder that is not there.
    fn read(answer: &Answer) -> (String, Option<Value>, Vec<String>) {
        let mut kept = vec![];
        let (said, values) = answer.read(|picture| {
            kept.push(format!("{} {}", picture.mime, picture.data));
            Some(format!("/pictures/{}", kept.len()))
        });
        (said, values, kept)
    }

    #[test]
    fn a_picture_is_kept_once_and_never_said() {
        let picture = json!({ "type": "image", "data": PNG, "mimeType": "image/png" });
        let told = json!({
            "content": [{ "type": "text", "text": "tree" }, picture],
            "structuredContent": { "shot": format!("data:image/png;base64,{PNG}"), "other": picture },
        });
        let (said, values, kept) = read(&of_mcp(&told).unwrap());
        assert_eq!((said.as_str(), kept), ("tree", vec![format!("image/png {PNG}")]));
        let expected = json!({ "shot": "/pictures/1", "other": { "type": "image", "path": "/pictures/1" } });
        assert_eq!(values, Some(expected));

        let many: Vec<_> = (0..18).map(|at| json!({ "type": "image", "data": format!("{at:04}") })).collect();
        let (said, _, kept) = read(&of_mcp(&json!({ "content": many })).unwrap());
        assert_eq!((kept.len(), &*said), (16, "(2 images not saved: at most 16 per answer, each under 32 MB)"));
        assert_eq!(of_mcp(&json!({ "content": ["a"] })), None);
    }

    #[test]
    fn what_windows_gives_reads_as_its_own_server_says_it() {
        let note = json!({ "app": "notepad", "id": 7, "title": "Untitled" });
        let app = json!({ "id": "notepad", "displayName": "Notepad", "isRunning": true, "windows": [note] });
        assert_eq!(
            read(&windows("list_apps", &json!([app]))).0,
            r#"Notepad - notepad [running] - windows: 7 - notepad - "Untitled""#
        );
        assert_eq!(read(&windows("list_windows", &json!([note]))).0, r#"7 - notepad - "Untitled""#);
        let shot = json!({ "id": "s1", "url": format!("data:image/png;base64,{PNG}"), "width": 2, "height": 2 });
        let value = json!({ "window": { "app": "notepad", "id": 7 }, "screenshots": [shot],
            "accessibility": { "tree": "1 OK button" } });
        let (said, values, kept) = read(&windows("get_window_state", &value));
        assert_eq!(said, "window: 7 - notepad\nscreenshot s1: 2x2 z=0\naccessibility tree:\n1 OK button");
        assert_eq!(kept, [format!("image/png {PNG}")]);
        assert_eq!(values.unwrap()["screenshots"][0]["image"], json!({ "type": "image", "path": "/pictures/1" }));
        assert_eq!(read(&windows("click", &Value::Null)).0, "ok");
        assert_eq!(read(&windows("list_apps", &json!({ "new": 1 }))).0, r#"{"new":1}"#);
    }
}
