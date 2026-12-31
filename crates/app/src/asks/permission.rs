//! A call that an agent waits to make: what it does and why, on a card with every way to answer it.

use super::{ASKED_BY, call, card, well};
use crate::{
    app::{Order, Shown},
    chords, decision, diff,
    sheet::{Look, Setter, Sheet, meta},
    texts::{ALLOW_ONCE, ALWAYS_ALLOW, DENY, OPEN, Text},
    theme::{Face, TEXT_META, Theme, icon, pad},
    words::Words,
};
use api::{
    messages::Decision,
    permissions::{self, Permission, Scope},
    steps::Deed,
    threads::Thread,
};
use egui::{Align2, Id, Key, Modifiers, pos2, text::LayoutJob, vec2};
use serde_json::Value;

const ALWAYS_IN: Text = Text("Always in {}", "Toujours dans {}");
const ONCE_KEY: Text = Text("Lets this one call run (Enter)", "Laisser passer cet appel seul (Entrée)");
const ALWAYS_KEY: Text = Text(
    "Lets this same call run without asking again in this conversation, until its mode changes (Shift+Enter)",
    "Laisser passer ce même appel sans redemander dans cette conversation, tant que son mode ne change pas (Maj+Entrée)",
);
const FOLDER_KEY: Text = Text(
    "Lets {tool} run without asking anywhere in {path}, in this conversation, until its mode changes (Ctrl+Shift+Enter)",
    "Laisser {tool} agir sans redemander partout dans {path}, dans cette conversation, tant que son mode ne change pas (Ctrl+Maj+Entrée)",
);
const DENY_KEY: Text = Text("Deny (Esc)", "Refuser (Échap)");
/// The lines of a change on the card. The rest of a longer one is behind its `i`.
const MOST: usize = 60;
/// The lines of a reason.
const REASON: usize = 3;

/// The call an agent waits to make, and the answers to it. One of a subagent is `of` it.
pub fn permission(set: &Setter, asked: &Permission, of: Option<&Thread>, width: f32) -> Sheet {
    let (theme, words) = (set.theme, set.words);
    let (mut body, wide) = (Sheet::default(), width - 2.0 * pad::IN);
    if let Some(of) = of {
        body.mark(Align2::CENTER_CENTER, pos2(8.0, 12.0), set.icon(icon::BOT, 14.0, theme.muted));
        let by = Theme::text(Face::Text, TEXT_META, theme.muted);
        body.mark(Align2::LEFT_CENTER, pos2(22.0, 12.0), set.line(words.fill(ASKED_BY, &of.title), by, wide - 120.0));
        body.button(set, wide, 12.0, words.say(OPEN), Look::Bare, Order::Show(Shown::Thread(of.id)));
        body.size.y = 32.0;
    }
    let command = command(&asked.input);
    let said = asked.description.as_deref().filter(|why| !why.is_empty() && command.as_deref() != Some(*why));
    if let Some(why) = said {
        let mut job = LayoutJob::single_section(why.into(), Theme::text(Face::Text, TEXT_META, theme.muted));
        job.wrap.max_width = wide - 2.0;
        // What runs as root has its folder and its warnings there.
        job.wrap.max_rows = if decision::is_root(asked) { usize::MAX } else { REASON };
        let top = body.size.y;
        body.text(pos2(1.0, top), set.job(job));
        body.size.y += 10.0;
    }
    let top = body.size.y;
    match change(asked) {
        Some((path, lines)) => {
            body.place(&well(set, path, wide), vec2(0.0, top));
            let shown = diff::sheet(set, path, &lines[..lines.len().min(MOST)], wide, 7);
            let top = body.size.y + 8.0;
            body.place(&shown, vec2(0.0, top));
            if lines.len() > MOST {
                let more = meta(set, words.more_lines(lines.len() - MOST), theme.muted);
                let top = body.size.y + 4.0;
                body.mark(Align2::LEFT_TOP, pos2(11.0, top), more);
            }
        }
        // The reason says it already, and the raw call is behind the `i`.
        None if said.is_some() && command.is_none() && !is_shown(asked) => {}
        None => body.place(&well(set, command.as_deref().unwrap_or(&call(asked)), wide), vec2(0.0, top)),
    }
    let raw = serde_json::to_string_pretty(&asked.input).unwrap_or_default();
    let sign = sign(asked);
    let title = decision::title(words, asked);
    let choices = Verdict::all(asked).map(|verdict| verdict.choice(words, asked)).collect();
    let mut sheet = card(set, (sign, &title), Some(format!("{}\n{raw}", asked.tool_name)), &body, choices, width);
    sheet.about(Id::unique(asked.id));
    sheet
}

/// All of the command that is to be allowed.
pub fn command(input: &Value) -> Option<String> {
    let command = ["command", "cmd"].iter().find_map(|key| input.get(key))?;
    let words = || command.as_array().map(|words| words.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
    command.as_str().map(|command| command.trim().to_string()).or_else(words)
}

/// The file that the call writes, and the lines it changes there.
fn change(asked: &Permission) -> Option<(&str, Vec<(diff::Side, &str)>)> {
    let text = |key: &str| asked.input.get(key).and_then(Value::as_str);
    if Deed::named(&asked.tool_name) != Some(Deed::Edit) {
        return None;
    }
    let path = ["file_path", "path", "notebook_path"].iter().find_map(|key| text(key))?;
    let (old, new) = match (text("old_string"), text("new_string")) {
        (None, None) => ("", text("content").or_else(|| text("contents"))?),
        (old, new) => (old.unwrap_or_default(), new.unwrap_or_default()),
    };
    Some((path, diff::lines(old, new)))
}

/// Whether the card shows what the call is about, beside its reason.
fn is_shown(asked: &Permission) -> bool {
    matches!(Deed::named(&asked.tool_name), Some(Deed::Command | Deed::Search | Deed::Web))
}

fn sign(asked: &Permission) -> char {
    match Deed::named(&asked.tool_name) {
        _ if command(&asked.input).is_some() => icon::TERMINAL,
        Some(Deed::Read) => icon::FILE,
        Some(Deed::Edit) => icon::PENCIL,
        Some(Deed::Search) => icon::SEARCH,
        Some(Deed::Web) => icon::GLOBE,
        Some(Deed::Agent) => icon::BOT,
        Some(Deed::Command) => icon::TERMINAL,
        Some(Deed::Other) | None => icon::WRENCH,
    }
}

/// A button that answers: its sign, what it says, all of it when that is cut, what it does in a sentence, and its look.
pub struct Choice {
    pub sign: Option<char>,
    pub name: String,
    pub whole: String,
    pub hint: String,
    pub look: Look,
    pub order: Order,
}

impl Choice {
    pub fn plain(name: &str, look: Look, order: Order) -> Self {
        Self { sign: None, name: name.into(), whole: name.into(), hint: String::new(), look, order }
    }
}

/// What a person can answer to a call.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Once,
    /// The same call is made without asking for the rest of the conversation.
    Always,
    /// So is any of the same tool in the folder it is about.
    Folder,
    Deny,
}

impl Verdict {
    /// What a key says while nothing is written. A command run as root is allowed on its card only, which shows all of
    /// it.
    pub fn typed(asked: &Permission, key: Key, held: Modifiers) -> Option<Self> {
        let verdict = match key {
            Key::Enter if held == Modifiers::NONE => Self::Once,
            Key::Enter if held == Modifiers::SHIFT => Self::Always,
            Key::Enter if held.matches_exact(Modifiers::COMMAND | Modifiers::SHIFT) => Self::Folder,
            Key::Escape if held == Modifiers::NONE => Self::Deny,
            _ => return None,
        };
        (verdict == Self::Deny || !decision::is_root(asked) && verdict.suits(asked)).then_some(verdict)
    }

    /// The core refuses to allow for good what runs as root.
    fn suits(self, asked: &Permission) -> bool {
        match self {
            Self::Once | Self::Deny => true,
            Self::Always => !decision::is_root(asked),
            Self::Folder => !decision::is_root(asked) && asked.folder.is_some(),
        }
    }

    /// What there is to press, from the right.
    pub fn all(asked: &Permission) -> impl Iterator<Item = Self> {
        [Self::Once, Self::Always, Self::Folder, Self::Deny].into_iter().filter(|verdict| verdict.suits(asked))
    }

    pub fn choice(self, words: &Words, asked: &Permission) -> Choice {
        let folder = asked.folder.as_deref().unwrap_or_default();
        let last = folder.trim_end_matches(['/', '\\']).rsplit(['/', '\\']).next().unwrap_or(folder);
        let (name, hint) = match self {
            Self::Once => (ALLOW_ONCE, ONCE_KEY),
            Self::Always => (ALWAYS_ALLOW, ALWAYS_KEY),
            Self::Folder => (ALWAYS_IN, FOLDER_KEY),
            Self::Deny => (DENY, DENY_KEY),
        };
        Choice {
            sign: None,
            name: words.fill(name, last),
            whole: words.fill(name, folder),
            hint: chords::here(words.say(hint)).replace("{tool}", &asked.tool_name).replace("{path}", folder),
            look: if self == Self::Once { Look::Primary } else { Look::Outline },
            order: self.on(asked),
        }
    }

    pub fn on(self, asked: &Permission) -> Order {
        Order::tell::<permissions::Answer>(permissions::AnswerParams {
            request_id: asked.id,
            decision: if self == Self::Deny { Decision::Deny } else { Decision::Allow },
            always: matches!(self, Self::Always | Self::Folder),
            scope: (self == Self::Folder).then_some(Scope::Folder),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::{RequestId, ThreadId, Time, TurnId};
    use serde_json::json;

    fn asked(tool: &str, input: Value, folder: Option<&str>) -> Permission {
        Permission {
            id: RequestId::new(),
            thread_id: ThreadId::new(),
            turn_id: TurnId::new(),
            tool_name: tool.into(),
            input,
            description: None,
            created_at: Time(0),
            folder: folder.map(Into::into),
        }
    }

    #[test]
    fn a_key_answers_the_call_that_waits() {
        let bash = asked("Bash", Value::Null, None);
        let wide = Modifiers::COMMAND | Modifiers::SHIFT;
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::NONE), Some(Verdict::Once));
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::SHIFT), Some(Verdict::Always));
        assert_eq!(Verdict::typed(&bash, Key::Escape, Modifiers::NONE), Some(Verdict::Deny));
        assert_eq!(Verdict::typed(&bash, Key::Enter, Modifiers::ALT), None);
        assert_eq!(Verdict::typed(&bash, Key::Enter, wide), None, "it is about no folder");
        let edit = asked("Edit", Value::Null, Some("/work/reports"));
        assert_eq!(Verdict::typed(&edit, Key::Enter, wide), Some(Verdict::Folder));
        assert_eq!(Verdict::Folder.choice(Words::of("en"), &edit).name, "Always in reports");
        // Its card alone shows the whole of it.
        let root = asked("RootCommand", Value::Null, Some("/etc"));
        assert_eq!(Verdict::typed(&root, Key::Enter, Modifiers::NONE), None);
        assert_eq!(Verdict::typed(&root, Key::Enter, wide), None);
        assert_eq!(Verdict::typed(&root, Key::Escape, Modifiers::NONE), Some(Verdict::Deny));
        let count = |asked| Verdict::all(asked).count();
        assert_eq!((count(&bash), count(&edit), count(&root)), (3, 4, 2));
    }

    #[test]
    fn a_change_is_seen_before_it_is_allowed() {
        let edit =
            asked("Edit", json!({ "file_path": "a.rs", "old_string": "one\ntwo", "new_string": "one\n2" }), None);
        let (path, lines) = change(&edit).unwrap();
        assert_eq!((path, lines), ("a.rs", vec![(diff::Side::Gone, "two"), (diff::Side::Come, "2")]));
        assert!(change(&asked("Bash", json!({ "command": "ls" }), None)).is_none());
        assert_eq!(command(&json!({ "command": ["git", "push"] })).as_deref(), Some("git push"));
    }
}
