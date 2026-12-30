//! What is left of a part once nobody reads the rest of it: what was said, what failed, and one line of all else.

use super::super::{is_native, light};
use crate::error::Result;
use api::messages::{Artifact, Document, File, Gone, Image, Outline, Part, Thinking, Tool, ToolStatus};
use serde_json::{Value, json};

/// An answer or a thought of so many bytes stays as it is: without it, the line that names it would say no less.
const SHORT: usize = 256;
/// So does what a call was given, up to here. Of more, each text keeps its first letters and each list its first items,
/// so many levels down.
const INPUT: usize = 1 << 10;
const LETTERS: usize = 300;
const ITEMS: usize = 32;
const LEVELS: usize = 4;
/// The files that a call names, each whole: the start of one would name another.
const PATHS: [&str; 4] = ["file_path", "path", "notebook_path", "grantRoot"];
/// Calls that ask, plan, or say something to a person or to another agent. A server may stand before their names.
const SAID: [&str; 9] = [
    "exitplanmode",
    "askuserquestion",
    "request_user_input",
    "boite_question",
    "boite_plan_set",
    "boite_delegate_spawn",
    "boite_delegate_send",
    "boite_contact_send",
    "boite_merge_back",
];
/// The same, typed in a shell after the name of the program.
const TYPED: [&str; 8] = [
    "delegate spawn",
    "delegate council",
    "send",
    "ask",
    "thread new",
    "threads ask",
    "workflow run",
    "workflow extend",
];

/// How long ago the turn of a part ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Age {
    Hour,
    Week,
}

/// What a part has from this age on, or `None` when that is all it has now. `head` is its light copy: the whole of it is
/// asked for when that says too little.
pub fn left(head: Part, age: Age, whole: impl FnOnce() -> Result<Part>) -> Result<Option<Part>> {
    Ok(match head {
        Part::Tool(head) => of_call(head, age, whole)?,
        _ if age == Age::Hour => None,
        Part::Thinking(thought) => title_of(thought),
        Part::Image(image) if image.outline.gone.is_none() => {
            Some(Part::Image(Image { data: String::new(), outline: gone(image.outline), ..image }))
        }
        Part::File(file) if file.outline.gone.is_none() && is_seen(&file.mime_type) => {
            Some(Part::File(File { data: String::new(), outline: gone(file.outline), ..file }))
        }
        Part::Artifact(made) if made.outline.gone.is_none() && is_seen(&made.mime_type) => {
            Some(Part::Artifact(Artifact { outline: gone(made.outline), ..made }))
        }
        Part::WindowCapture(mut taken) if taken.thumbnail.is_some() => {
            taken.thumbnail = None;
            Some(Part::WindowCapture(taken))
        }
        _ => None,
    })
}

fn of_call(head: Tool, age: Age, whole: impl FnOnce() -> Result<Part>) -> Result<Option<Part>> {
    let is_old = age == Age::Week;
    if head.gone == Some(Gone::Details) || !(is_old || shows(&head)) {
        return Ok(None);
    }
    let whole = match shows(&head) || head.input_deferred.is_some() {
        true => match whole()? {
            Part::Tool(call) => Some(call),
            _ => return Ok(None),
        },
        false => None,
    };
    let input = whole.as_ref().map_or(&head.input, |call| &call.input);
    if is_old && !stays(&head) && !is_typed(input) {
        let input = if input.to_string().len() > INPUT { start_of(input, LEVELS) } else { input.clone() };
        return Ok(line_of(head, input));
    }
    Ok(whole.and_then(without_pictures))
}

/// Whether a call is part of what was said: one that failed or was refused, that a person made, that gave work to an
/// agent, or that [says something](SAID).
fn stays(call: &Tool) -> bool {
    let has_failed =
        matches!(call.status, ToolStatus::Error | ToolStatus::Denied) || call.exit_code.is_some_and(|code| code != 0);
    let name = call.name.to_lowercase();
    let is_said = SAID.iter().any(|said| name.ends_with(said));
    has_failed || is_said || call.user_run.is_some() || is_native(call)
}

/// Whether what was run in a shell [says something](TYPED).
fn is_typed(input: &Value) -> bool {
    let command = match ["command", "cmd"].iter().find_map(|name| input.get(name)) {
        Some(Value::String(command)) => command.clone(),
        Some(Value::Array(words)) => words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "),
        _ => return false,
    };
    let is_name = |letter: char| letter.is_alphanumeric() || "-_".contains(letter);
    command.match_indices("boite ").any(|(at, name)| {
        let words = command[at + name.len()..].trim_start();
        !command[..at].ends_with(is_name)
            && TYPED.iter().any(|said| words.strip_prefix(said).is_some_and(|rest| !rest.starts_with(is_name)))
    })
}

fn is_seen(mime_type: &str) -> bool {
    mime_type.starts_with("image/") || mime_type.starts_with("video/")
}

fn gone(outline: Outline) -> Outline {
    Outline { data_deferred: None, gone: Some(true), ..outline }
}

/// Whether a call still has pictures. Its light copy may have only their names.
fn shows(head: &Tool) -> bool {
    head.gone.is_none()
        && head.documents.iter().any(|document| {
            matches!(document, Document::Image { data, .. } if !data.is_empty() || head.documents_deferred.is_some())
        })
}

fn without_pictures(mut call: Tool) -> Option<Part> {
    let mut had = false;
    for document in &mut call.documents {
        if let Document::Image { data, .. } = document {
            had |= !data.is_empty();
            data.clear();
        }
    }
    call.gone = Some(Gone::Pictures);
    had.then_some(Part::Tool(call))
}

/// What names a call and says how it went. The light copy has all of that but the `input`.
fn line_of(head: Tool, input: Value) -> Option<Part> {
    let mut call =
        Tool { input, output_deferred: None, input_deferred: None, documents_deferred: None, ..head.clone() };
    call.output = call.output.filter(|output| head.output_deferred.is_none() && output.len() <= SHORT);
    if let Some(Some(text)) = &mut call.input_text {
        text.truncate(text.floor_char_boundary(LETTERS));
    }
    call.documents.iter_mut().for_each(light::empty);
    let had_more = call != head;
    call.gone = Some(Gone::Details);
    had_more.then_some(Part::Tool(call))
}

fn title_of(thought: Thinking) -> Option<Part> {
    let is_long = thought.text_deferred.is_some() || thought.text.len() > SHORT;
    is_long.then(|| {
        let title = thought.title.or_else(|| light::title(&thought.text));
        Part::Thinking(Thinking { title, text: String::new(), text_deferred: None, ..thought })
    })
}

fn start_of(value: &Value, levels: usize) -> Value {
    match value {
        Value::String(text) => json!(text[..text.floor_char_boundary(LETTERS)]),
        Value::Array(_) if levels == 0 => json!([]),
        Value::Object(_) if levels == 0 => json!({}),
        Value::Array(items) => {
            let (first, others) = items.split_at(items.len().min(ITEMS));
            // A patch may be of many files: each is still named.
            let named = others.iter().filter(|item| item.get("path").is_some()).map(|item| {
                let names =
                    ["path", "kind"].into_iter().filter_map(|name| Some((name.into(), item.get(name)?.clone())));
                start_of(&Value::Object(names.collect()), levels - 1)
            });
            first.iter().map(|item| start_of(item, levels - 1)).chain(named).collect()
        }
        Value::Object(fields) => {
            let short = |(name, value): (&String, &Value)| {
                let is_path = PATHS.contains(&name.as_str()) && value.is_string();
                (name.clone(), if is_path { value.clone() } else { start_of(value, levels - 1) })
            };
            Value::Object(fields.iter().map(short).collect())
        }
        plain => plain.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::messages::{pack, unpack};
    use api::messages::Role;

    /// What is left of a part that the journal has, and of what is left of that.
    fn after(part: &Part, age: Age) -> Option<Part> {
        let (head, body) = pack(part, Role::Assistant, serde_json::to_string(part).unwrap()).unwrap();
        let read = |part: &Part| serde_json::from_str::<Part>(&serde_json::to_string(part).unwrap()).unwrap();
        let left = left(unpack(&head, None).unwrap(), age, || unpack(&head, body)).unwrap()?;
        assert!(super::left(read(&left), age, || Ok(read(&left))).unwrap().is_none(), "nothing leaves twice");
        Some(left)
    }

    fn call(change: impl FnOnce(&mut Tool)) -> Part {
        let output = Some("line\n".repeat(200));
        let mut call = Tool { name: "Bash".into(), status: ToolStatus::Done, output, ..Tool::default() };
        change(&mut call);
        Part::Tool(call)
    }

    fn picture(data: &str) -> Document {
        Document::Image { mime_type: "image/png".into(), data: data.into(), alt: Some("page.png".into()) }
    }

    fn tool(part: Option<Part>) -> Tool {
        let Some(Part::Tool(call)) = part else { panic!("a call") };
        call
    }

    #[test]
    fn an_old_call_keeps_what_names_it() {
        let input =
            json!({ "at": 7, "command": "a".repeat(5000), "edits": vec![json!({ "text": "b".repeat(400) }); 40] });
        let old_text = "old".repeat(30_000);
        let diff = |old_text: String| Document::Diff { path: "a.rs".into(), old_text, new_text: String::new() };
        let old = call(|call| (call.input, call.documents) = (input, vec![diff(old_text)]));
        assert!(after(&old, Age::Hour).is_none());
        let left = tool(after(&old, Age::Week));
        assert_eq!((left.gone, left.output, left.documents), (Some(Gone::Details), None, vec![diff(String::new())]));
        assert_eq!((left.output_deferred, left.input_deferred, left.documents_deferred), (None, None, None));
        assert_eq!((left.input["command"].as_str().unwrap().len(), &left.input["at"]), (300, &json!(7)));
        assert!(left.input["edits"].as_array().unwrap().len() <= 32);

        let short = call(|call| (call.input, call.output) = (json!({ "command": "ls" }), Some("a.rs".into())));
        assert!(after(&short, Age::Week).is_none(), "one that weighs nothing stays whole");
    }

    /// The light copy of a patch that long has its first files only.
    #[test]
    fn an_old_patch_still_names_every_file() {
        let of = |at: usize| json!({ "path": format!("src/{at}.rs"), "kind": { "type": "update" }, "diff": "@@".repeat(400) });
        let input = json!({ "changes": (0..100).map(of).collect::<Vec<_>>() });
        let left = tool(after(&call(|call| (call.name, call.input) = ("ApplyPatch".into(), input)), Age::Week));
        let changes = left.input["changes"].as_array().unwrap();
        let is_named = |(at, change): (usize, &Value)| {
            change["path"] == format!("src/{at}.rs") && change["kind"]["type"] == "update"
        };
        assert!(changes.len() == 100 && changes.iter().enumerate().all(is_named));
        assert!(left.input.to_string().len() < 20_000);
        let deep = format!("{}a.rs", "deep/".repeat(80));
        let input = json!({ "file_path": deep, "content": "x".repeat(2000) });
        let left = tool(after(&call(|call| (call.name, call.input) = ("Write".into(), input)), Age::Week));
        assert!(left.input["file_path"] == deep && left.input["content"].as_str().unwrap().len() == LETTERS);
    }

    #[test]
    fn what_was_said_to_an_agent_in_a_shell_stays() {
        let brief = "Look at the shed. ".repeat(2000);
        let ran = |command: &str| call(|call| call.input = json!({ "command": command.replace("{}", &brief) }));
        for said in [
            "boite delegate spawn \"{}\"",
            "cd shed && boite send thr_1 \"{}\" --wait",
            "cat > plan.json <<'EOF'\n{}\nEOF\n/usr/bin/boite workflow run plan.json",
        ] {
            assert!(after(&ran(said), Age::Week).is_none(), "{said}");
        }
        for other in ["boite threads read thr_1 # {}", "boite sendoff {}", "my-boite send {}"] {
            assert!(after(&ran(other), Age::Week).is_some(), "{other}");
        }
        let words = json!({ "command": ["bash", "-lc", "boite ask \"Which door?\""] });
        assert!(after(&call(|call| call.input = words), Age::Week).is_none());
    }

    #[test]
    fn what_is_part_of_the_conversation_stays_whole() {
        let kept: [fn(&mut Tool); 5] = [
            |call| call.status = ToolStatus::Error,
            |call| call.exit_code = Some(1),
            |call| call.name = "Task".into(),
            |call| call.name = "ExitPlanMode".into(),
            |call| call.name = "mcp__boite__boite_delegate_spawn".into(),
        ];
        for change in kept {
            assert!(after(&call(change), Age::Week).is_none());
        }
        assert!(after(&call(|call| call.exit_code = Some(0)), Age::Week).is_some());
        assert!(after(&Part::from("word ".repeat(5000)), Age::Week).is_none());
    }

    #[test]
    fn the_pictures_of_a_call_leave_before_its_words() {
        let data = "A".repeat(100_000);
        let documents = vec![picture(&data), Document::Markdown { title: None, text: "said".into() }];
        let shot = call(|call| call.documents = documents);
        let left = tool(after(&shot, Age::Hour));
        assert_eq!((left.gone, left.output.as_ref().map(String::len)), (Some(Gone::Pictures), Some(1000)));
        assert_eq!(left.documents, [picture(""), Document::Markdown { title: None, text: "said".into() }]);
        assert_eq!(tool(after(&Part::Tool(left), Age::Week)).gone, Some(Gone::Details));

        // Even those of one that stays.
        let failed = call(|call| (call.exit_code, call.documents) = (Some(1), vec![picture(&data)]));
        let left = tool(after(&failed, Age::Week));
        assert_eq!((left.gone, left.output.map(|output| output.len())), (Some(Gone::Pictures), Some(1000)));
    }

    #[test]
    fn an_old_thought_keeps_its_title() {
        let thought = |text: &str| Part::Thinking(Thinking { text: text.into(), ..Thinking::default() });
        let long = thought(&format!("**The plan**\n\n{}", "word ".repeat(200)));
        assert!(after(&long, Age::Hour).is_none());
        let Some(Part::Thinking(left)) = after(&long, Age::Week) else { panic!("a thought") };
        assert_eq!((&*left.text, left.title.as_deref()), ("", Some("The plan")));
        assert_eq!((left.text_deferred, left.omitted), (None, None));
        assert!(after(&thought("Yes."), Age::Week).is_none());
    }

    #[test]
    fn a_file_that_nobody_looks_at_stays() {
        let file = |mime_type: &str| {
            let (name, mime_type) = (Some("it".into()), mime_type.into());
            Part::File(File { mime_type, data: "AAAA".into(), name, source: None, outline: Outline::default() })
        };
        assert!(after(&file("application/pdf"), Age::Week).is_none());
        assert!(after(&file("video/mp4"), Age::Hour).is_none());
        let Some(Part::File(left)) = after(&file("video/mp4"), Age::Week) else { panic!("a file") };
        assert_eq!((&*left.data, left.outline.gone, left.name.as_deref()), ("", Some(true), Some("it")));
    }
}
