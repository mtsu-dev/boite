//! What a broker answers, as an agent reads it: its texts, and each of its pictures as a file, never as text.
//!
//! The words for the values of Windows come from codex-computer-use-mcp, MIT, Copyright (c) 2026 Thomas Mustier:
//! `THIRD_PARTY_NOTICES.md`.

use crate::{attachments::in_background, error::Result, token};
use api::{
    Time,
    desktop::computer::{Did, Image, System},
};
use base64::prelude::{BASE64_STANDARD as BASE64, Engine};
use serde_json::{Map, Value, json};
use std::{collections::HashMap, fmt::Write as _, io::Write as _, path::PathBuf};

/// The most pictures of one answer, and the most bytes of each.
const PICTURES: usize = 16;
const LARGEST: usize = 32 << 20;
/// How deep a value is read.
const DEPTH: usize = 32;

/// An answer as the tools of an agent give it: blocks of text and of pictures, and a value for programs.
#[derive(Default)]
pub struct Answer {
    pub content: Vec<Map<String, Value>>,
    pub structured: Option<Value>,
    pub is_error: bool,
}

fn block(value: Value) -> Map<String, Value> {
    let Value::Object(block) = value else { return Map::new() };
    block
}

fn words(text: &str) -> Vec<Map<String, Value>> {
    vec![block(json!({ "type": "text", "text": text }))]
}

/// It did not want to, and says why.
pub fn refusal(why: &str) -> Answer {
    Answer { content: words(why), structured: None, is_error: true }
}

/// What the client of Windows gave for a tool. A value of a shape that is not known is given as it is.
pub fn of_windows(tool: &str, value: Value) -> Answer {
    let known = match tool {
        "list_apps" => apps(&value).map(|text| (words(&text), json!({ "apps": value }))),
        "list_windows" => windows(&value).map(|all| (words(&all.join("\n")), json!({ "windows": value }))),
        "get_window" => window(&value).map(|line| (words(&line), json!({ "window": value }))),
        "get_window_state" => state(&value),
        _ => return Answer { content: words("ok"), ..Answer::default() },
    };
    let (content, structured) = known.unwrap_or_else(|| (words(&value.to_string()), value));
    Answer { content, structured: Some(structured), is_error: false }
}

/// A window as a line: its number, its program and its title.
fn window(value: &Value) -> Option<String> {
    let (id, app) = (value["id"].as_number()?, value["app"].as_str()?);
    let title = value["title"].as_str().map(|title| format!(" - {}", json!(title)));
    Some(format!("{id} - {app}{}", title.unwrap_or_default()))
}

fn windows(value: &Value) -> Option<Vec<String>> {
    value.as_array()?.iter().map(window).collect()
}

fn apps(value: &Value) -> Option<String> {
    let line = |app: &Value| {
        let id = app["id"].as_str()?;
        let name = app["displayName"].as_str().map(|name| format!("{name} - ")).unwrap_or_default();
        let running = if app["isRunning"] == true { " [running]" } else { "" };
        let windows: Vec<_> = app["windows"].as_array().into_iter().flatten().filter_map(window).collect();
        let windows = if windows.is_empty() { String::new() } else { format!(" - windows: {}", windows.join("; ")) };
        Some(format!("{name}{id}{running}{windows}"))
    };
    Some(value.as_array()?.iter().map(line).collect::<Option<Vec<_>>>()?.join("\n"))
}

/// A window with its pictures and the tree of what is in it.
fn state(value: &Value) -> Option<(Vec<Map<String, Value>>, Value)> {
    let mut text = format!("window: {}", window(&value["window"])?);
    let (mut pictures, mut shots) = (vec![], vec![]);
    for shot in value["screenshots"].as_array().into_iter().flatten().filter_map(Value::as_object) {
        let mut shot = shot.clone();
        let url = shot.remove("url");
        let picture = url.as_ref().and_then(Value::as_str).and_then(data_url);
        let picture = picture.map(|(kind, data)| json!({ "type": "image", "data": data, "mimeType": kind }));
        let number = |name| shot.get(name).filter(|value: &&Value| value.is_number());
        let pair = |one, other| Some((number(one)?, number(other)?));
        let id = shot.get("id").and_then(Value::as_str).unwrap_or_default();
        let _ = write!(text, "\nscreenshot {id}:");
        if let Some((width, height)) = pair("width", "height") {
            let _ = write!(text, " {width}x{height}");
        }
        if let Some((x, y)) = pair("originX", "originY") {
            let _ = write!(text, " at ({x}, {y})");
        }
        let _ = write!(text, " z={}", number("zIndex").unwrap_or(&json!(0)));
        shot.insert("image".into(), picture.clone().unwrap_or_default());
        pictures.extend(picture.map(block));
        shots.push(shot);
    }
    let seen = Some(&value["accessibility"]).filter(|seen| seen.is_object());
    if let Some(seen) = seen {
        for name in ["focused_element", "selected_text", "document_text"] {
            if let Some(what) = seen[name].as_str() {
                let _ = write!(text, "\n{name}: {what}");
            }
        }
        let plain = |value: &Value| value.as_str().map_or_else(|| value.to_string(), String::from);
        let chosen: Vec<_> = seen["selected_elements"].as_array().into_iter().flatten().map(plain).collect();
        if !chosen.is_empty() {
            let _ = write!(text, "\nselected_elements:\n{}", chosen.join("\n"));
        }
        if let Some(tree) = seen["tree"].as_str() {
            let _ = write!(text, "\naccessibility tree:\n{tree}");
        }
    }
    let content = words(&text).into_iter().chain(pictures).collect();
    Some((content, json!({ "window": value["window"], "accessibility": seen, "screenshots": shots })))
}

/// The kind and the data of `data:image/png;base64,..`.
fn data_url(url: &str) -> Option<(&str, &str)> {
    let (kind, data) = url.strip_prefix("data:")?.split_once(";base64,")?;
    (kind.contains('/') && !data.is_empty()).then_some((kind, data))
}

/// Writes the pictures of an answer in a folder of its conversation, which is made for them.
pub async fn saved(folder: PathBuf, tool: &str, system: System, answer: Answer, approvals: u32) -> Result<Did> {
    let tool = tool.to_string();
    in_background(move || {
        host::private_folder(&folder)?;
        let mut pictures = Pictures { folder, tool: tool.replace('_', "-"), ..Pictures::default() };
        let mut texts = vec![];
        for block in &answer.content {
            match block.get("type").and_then(Value::as_str) {
                Some("text") => texts.extend(block.get("text").and_then(Value::as_str).map(String::from)),
                Some("image") => drop(pictures.block(block)?),
                _ => {}
            }
        }
        let structured = answer.structured.map(|value| pictures.taken_from(value, 0)).transpose()?;
        if pictures.dropped > 0 {
            let (left, s) = (pictures.dropped, if pictures.dropped == 1 { "" } else { "s" });
            let most = LARGEST >> 20;
            texts.push(format!("({left} image{s} not saved: at most {PICTURES} per answer, each under {most} MB)"));
        }
        let (is_error, text, images) = (answer.is_error, texts.join("\n\n"), pictures.written);
        Ok(Did { tool, platform: system, is_error, text, images, structured, approvals })
    })
    .await
}

#[derive(Default)]
struct Pictures {
    folder: PathBuf,
    tool: String,
    written: Vec<Image>,
    /// Each is written once, however often an answer has it.
    known: HashMap<String, PathBuf>,
    dropped: usize,
}

impl Pictures {
    fn block(&mut self, block: &Map<String, Value>) -> Result<Option<PathBuf>> {
        let text = |name| block.get(name).and_then(Value::as_str);
        let Some(data) = text("data") else { return Ok(None) };
        self.write(data, text("mimeType").unwrap_or("image/png"))
    }

    /// Where a picture was written, unless it is none or one too many.
    fn write(&mut self, data: &str, kind: &str) -> Result<Option<PathBuf>> {
        let hash = token::hash(data);
        if let Some(path) = self.known.get(&hash) {
            return Ok(Some(path.clone()));
        }
        let data: String = data.split_ascii_whitespace().collect();
        if self.written.len() >= PICTURES || data.len() / 4 * 3 > LARGEST + 3 {
            self.dropped += 1;
            return Ok(None);
        }
        let Some(bytes) = BASE64.decode(&data).ok().filter(|bytes| !bytes.is_empty()) else { return Ok(None) };
        let kind = kind.to_lowercase();
        let end = match kind.as_str() {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpg",
            "image/webp" => "webp",
            "image/gif" => "gif",
            _ => "bin",
        };
        let path = self.folder.join(format!("{}-{}-{}.{end}", Time::now().0, self.tool, token::id::<6>("")));
        host::private_file(&path)?.write_all(&bytes)?;
        self.known.insert(hash, path.clone());
        self.written.push(Image { path: path.clone(), mime_type: kind, bytes: bytes.len() });
        Ok(Some(path))
    }

    /// The value with the path of each picture in its place.
    fn taken_from(&mut self, value: Value, depth: usize) -> Result<Value> {
        Ok(match value {
            _ if depth > DEPTH => Value::Null,
            Value::String(text) => match data_url(&text) {
                Some((kind, data)) => {
                    self.write(data, kind)?.map_or_else(|| json!("(image dropped)"), |path| json!(path))
                }
                None => Value::String(text),
            },
            Value::Array(all) => {
                all.into_iter().map(|one| self.taken_from(one, depth + 1)).collect::<Result<Vec<_>>>()?.into()
            }
            Value::Object(block) if block.get("type") == Some(&json!("image")) && block.contains_key("data") => {
                match self.block(&block)? {
                    Some(path) => json!({ "type": "image", "path": path }),
                    None => json!({ "type": "image", "dropped": true }),
                }
            }
            Value::Object(all) => {
                let all = all.into_iter().map(|(name, one)| Ok((name, self.taken_from(one, depth + 1)?)));
                Value::Object(all.collect::<Result<_>>()?)
            }
            other => other,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{env, fs, process};

    fn said(answer: &Answer) -> &str {
        answer.content[0]["text"].as_str().unwrap()
    }

    #[test]
    fn the_values_of_windows_become_lines() {
        let window = json!({ "app": "Notepad", "id": 7, "title": "a \"b\"" });
        let apps = json!([
            { "id": "notepad", "displayName": "Notepad", "isRunning": true, "windows": [window, 3] },
            { "id": "calc" },
        ]);
        let told = of_windows("list_apps", apps.clone());
        assert_eq!(said(&told), "Notepad - notepad [running] - windows: 7 - Notepad - \"a \\\"b\\\"\"\ncalc");
        assert_eq!(told.structured, Some(json!({ "apps": apps })));
        assert_eq!(said(&of_windows("list_windows", json!([window]))), "7 - Notepad - \"a \\\"b\\\"\"");
        assert_eq!(said(&of_windows("get_window", json!({ "app": "Paint", "id": 8 }))), "8 - Paint");
        assert_eq!(said(&of_windows("click", Value::Null)), "ok");
        // Another version may say something else.
        let odd = of_windows("list_apps", json!({ "new": 1 }));
        assert_eq!((said(&odd), odd.structured.clone()), (r#"{"new":1}"#, Some(json!({ "new": 1 }))));
    }

    #[test]
    fn a_window_is_told_with_its_pictures_and_its_tree() {
        let value = json!({
            "window": { "app": "Notepad", "id": 7 },
            "screenshots": [{ "id": "s1", "width": 80, "height": 60, "originX": 1, "originY": -2, "zIndex": 3, "url": "data:image/png;base64,aGk=" }],
            "accessibility": { "focused_element": "@2", "selected_elements": ["one", 2], "tree": "@1 window" },
        });
        let told = of_windows("get_window_state", value);
        let text = "window: 7 - Notepad\nscreenshot s1: 80x60 at (1, -2) z=3\nfocused_element: @2\nselected_elements:\n\
                    one\n2\naccessibility tree:\n@1 window";
        assert_eq!(said(&told), text);
        assert_eq!(told.content[1]["data"], "aGk=");
        let structured = told.structured.unwrap();
        assert_eq!(structured["screenshots"][0]["image"]["mimeType"], "image/png");
        assert!(structured["screenshots"][0].get("url").is_none());
    }

    #[tokio::test]
    async fn each_picture_is_one_file_and_never_text() {
        let folder = env::temp_dir().join(format!("boite-answers-{}", process::id()));
        let picture = |data: &str| json!({ "type": "image", "data": data, "mimeType": "image/png" });
        let mut content = vec![block(json!({ "type": "text", "text": "first" })), block(picture("aGk="))];
        content.push(block(json!({ "type": "text", "text": "second" })));
        let structured = json!({ "shot": picture("aGk="), "url": "data:image/jpeg;base64,aG8=", "n": [1, null] });
        let answer = Answer { content, structured: Some(structured), is_error: false };
        let did = saved(folder.clone(), "get_app_state", System::Macos, answer, 2).await.unwrap();
        assert_eq!((did.text.as_str(), did.images.len(), did.approvals), ("first\n\nsecond", 2, 2));
        assert_eq!(fs::read(&did.images[0].path).unwrap(), b"hi");
        assert!(did.images[0].path.to_string_lossy().contains("-get-app-state-"));
        let structured = did.structured.unwrap();
        assert_eq!(structured["shot"], json!({ "type": "image", "path": did.images[0].path }));
        assert_eq!((&structured["url"], &structured["n"]), (&json!(did.images[1].path), &json!([1, null])));

        let many = (0..18).map(|at| block(picture(&BASE64.encode([at])))).collect();
        let answer = Answer { content: many, ..Answer::default() };
        let did = saved(folder.clone(), "click", System::Windows, answer, 0).await.unwrap();
        assert_eq!(did.images.len(), PICTURES);
        assert_eq!(did.text, "(2 images not saved: at most 16 per answer, each under 32 MB)");
        fs::remove_dir_all(folder).unwrap();
    }
}
