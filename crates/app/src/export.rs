//! A conversation as a text in Markdown, to copy or to keep in a file: who said what, and when. What an agent did
//! between its words is left out.

use crate::{
    app::Order,
    dialogs,
    link::Link,
    menu,
    outside::{self, SENDS},
    said::is_by_script,
    sheet::Setter,
    shown,
    store::{Message, News, page},
    texts::{ERROR, EXPORT, MODEL, PROJECT, QUESTION, SEND_TO, SYSTEM, Text},
    theme::icon,
    web::points,
    words::Words,
};
use api::{
    MessageId, ThreadId, Time,
    messages::{Light, List, ListParams, Part, Role},
    questions::{QuestionAnswer, QuestionOption},
    threads::Thread,
};
use chrono::{DateTime, SecondsFormat, Utc};
use egui::Ui;

const COPY: Text = Text("Copy Markdown", "Copier le Markdown");
const SAVE: Text = Text("Markdown (.md)", "Markdown (.md)");
pub const BRANCH: Text = Text("Branch", "Branche");
const EXPORTED: Text = Text("Exported", "Exporté");
const USER: Text = Text("User", "Utilisateur");
const SCRIPT: Text = Text("Script", "Script");
const ASSISTANT: Text = Text("Assistant", "Assistant");
const ANSWER: Text = Text("Answer", "Réponse");
const ATTACHMENT: Text = Text("Attachment", "Pièce jointe");
/// How many messages are asked for at once.
const PAGE: usize = 200;
/// The letters of a title that go in the name of a file.
const NAME: usize = 60;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    Clipboard,
    File,
    /// Another program, which the person chooses.
    Others,
}

/// One that is read, from its last messages to its first.
pub struct Export {
    pub thread: ThreadId,
    pub to: To,
    messages: Vec<Message>,
}

impl Export {
    pub fn of(thread: ThreadId, to: To) -> Self {
        Self { thread, to, messages: Vec::new() }
    }

    /// Reads what comes before that message, or the last ones.
    pub fn read(mut self, link: &Link, before: Option<MessageId>) {
        let (thread_id, limit, light) = (self.thread, Some(PAGE), Light::default());
        let params = ListParams { thread_id, before, after: None, from: None, limit, max_bytes: None, light };
        link.ask::<List>(params, move |answer| {
            self.messages.splice(0..0, page(&answer.messages));
            News::Exported(Box::new(self), answer.before)
        });
    }

    pub fn text(&self, words: &Words, thread: &Thread, project: Option<&str>) -> String {
        let model = thread
            .model
            .as_ref()
            .map_or(thread.provider_id.clone(), |model| format!("{model} ({})", thread.provider_id));
        let known = [
            (PROJECT, project.map(Into::into)),
            (MODEL, Some(model)),
            (BRANCH, thread.branch.clone()),
            (EXPORTED, Some(written(Time::now()))),
        ];
        let known =
            known.into_iter().filter_map(|(name, value)| Some(plain(&format!("{}: {}", words.say(name), value?))));
        let mut text = format!("# {}\n\n{}\n", plain(&thread.title), known.collect::<Vec<_>>().join(" · "));
        for message in &self.messages {
            let parts: Vec<_> = message.parts.iter().filter_map(|part| said(words, part)).collect();
            if !parts.is_empty() {
                let who = words.say(match message.head.role {
                    Role::User if is_by_script(message) => SCRIPT,
                    Role::User => USER,
                    Role::Assistant => ASSISTANT,
                    Role::System => SYSTEM,
                });
                let when = written(message.head.created_at);
                text.push_str(&format!("\n## {who} · {when}\n\n{}\n", parts.join("\n\n")));
            }
        }
        text
    }
}

/// The line of the menu of a conversation.
pub fn choose(ui: &mut Ui, set: &Setter, thread: ThreadId, orders: &mut Vec<Order>) {
    let line = menu::more(ui, set, icon::DOWNLOAD, set.words.say(EXPORT));
    menu::further(ui, set, &line, |ui| {
        for (mark, name, to) in [(icon::COPY, COPY, To::Clipboard), (icon::FILE_TEXT, SAVE, To::File)] {
            if menu::item(ui, set, mark, set.words.say(name)) {
                orders.push(Order::Export(thread, to));
            }
        }
        if SENDS && menu::item(ui, set, icon::SHARE, set.words.say(SEND_TO)) {
            orders.push(Order::Export(thread, To::Others));
        }
    });
}

/// Has the person choose where the file goes, in the window their system has for it.
pub fn save(link: &Link, title: &str, text: String) {
    let file = dialogs::place(name(title));
    link.later(move || async move {
        let Some(file) = file.await else { return News::Done };
        file.write(text.as_bytes()).await.map_or_else(|problem| News::Refused(problem.to_string()), |()| News::Done)
    });
}

/// Has the system give it to another program, as a file: a text can be too long for it.
pub fn send(link: &Link, title: &str, text: String) {
    let name = name(title);
    link.aside(move || match shown::put(&name, text.as_bytes()) {
        Ok(path) => {
            outside::sends(&path);
            News::Done
        }
        Err(problem) => News::Refused(problem.to_string()),
    });
}

/// What a file is called after its conversation and the day.
fn name(title: &str) -> String {
    let words = title.split(|letter: char| !letter.is_alphanumeric()).filter(|word| !word.is_empty());
    let title: String = words.collect::<Vec<_>>().join("-").to_lowercase().chars().take(NAME).collect();
    let title = if title.is_empty() { "conversation" } else { title.trim_end_matches('-') };
    format!("{title}-{}.md", Utc::now().format("%Y-%m-%d"))
}

fn written(at: Time) -> String {
    let at: DateTime<Utc> = DateTime::from_timestamp_millis(at.0).unwrap_or_default();
    at.to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// A part in Markdown, when it is one that a person reads.
fn said(words: &Words, part: &Part) -> Option<String> {
    let file = |name: Option<&str>, kind: &str| {
        let name = name.filter(|name| !name.is_empty()).unwrap_or(words.say(ATTACHMENT));
        Some(format!("- {}", plain(&format!("{name} ({kind})"))))
    };
    match part {
        Part::Text(text) => {
            let text = points::shown(text);
            (!text.is_empty()).then(|| closed(text))
        }
        Part::Image(image) => file(image.alt.as_deref(), &image.mime_type),
        Part::File(one) => file(one.name.as_deref(), &one.mime_type),
        Part::Artifact(one) => file(Some(&one.name), &one.mime_type),
        Part::Question { text, options, answer, .. } => {
            let answer = answer.as_ref().and_then(Option::as_ref);
            Some(quoted(words, QUESTION, &asked(words, text, options, answer)))
        }
        Part::Error { message } => (!message.is_empty()).then(|| quoted(words, ERROR, message)),
        _ => None,
    }
}

/// A question, what there was to pick and what the person answered.
fn asked(words: &Words, text: &str, options: &[QuestionOption], answer: Option<&QuestionAnswer>) -> String {
    let mut lines = vec![text.to_string()];
    lines.extend(options.iter().map(|option| match &option.description {
        Some(about) => format!("- {}: {about}", option.label),
        None => format!("- {}", option.label),
    }));
    if let Some(answer) = answer {
        let label =
            |id: &String| options.iter().find(|option| option.id == *id).map_or(id.clone(), |one| one.label.clone());
        let said: Vec<_> = answer.option_ids.iter().map(label).chain(answer.text.clone()).collect();
        lines.push(format!("{}: {}", words.say(ANSWER), said.join("\n")));
    }
    lines.join("\n")
}

fn quoted(words: &Words, name: Text, text: &str) -> String {
    let lines: Vec<_> = text.lines().map(|line| format!("> {}", plain(line))).collect();
    format!("**{}**\n\n{}", words.say(name), lines.join("\n"))
}

/// On one line, without anything that Markdown reads as its own.
fn plain(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    for letter in text.split_whitespace().collect::<Vec<_>>().join(" ").chars() {
        match letter {
            '&' => plain.push_str("&amp;"),
            '<' => plain.push_str("&lt;"),
            '>' => plain.push_str("&gt;"),
            '\\' | '`' | '*' | '_' | '[' | ']' | '#' | '~' => plain.extend(['\\', letter]),
            _ => plain.push(letter),
        }
    }
    plain
}

/// A text whose last block of code is closed: the messages after it would be in it otherwise.
fn closed(text: &str) -> String {
    let mut open: Option<&str> = None;
    for line in text.lines() {
        let line = line.trim();
        let mark = line.chars().next().filter(|mark| matches!(mark, '`' | '~'));
        let fence = mark.map_or("", |mark| &line[..line.len() - line.trim_start_matches(mark).len()]);
        open = match open {
            Some(begun) if line == fence && fence.starts_with(begun) => None,
            None if fence.len() >= 3 && !line[fence.len()..].contains('`') => Some(fence),
            open => open,
        };
    }
    open.map_or_else(|| text.into(), |fence| format!("{}\n{fence}", text.trim_end_matches('\n')))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_of_code_left_open_does_not_take_what_follows() {
        assert_eq!(closed("Look:\n```rust\nfn main() {}"), "Look:\n```rust\nfn main() {}\n```");
        assert_eq!(closed("~~~~\n~~~\ntext\n"), "~~~~\n~~~\ntext\n~~~~");
        for whole in ["```\na\n```", "`a` and ```b```", "````\n```\n````"] {
            assert_eq!(closed(whole), whole);
        }
    }

    #[test]
    fn a_question_is_said_with_its_answer() {
        let option = |id: &str, label: &str| QuestionOption { id: id.into(), label: label.into(), description: None };
        let answer = QuestionAnswer { option_ids: vec!["b".into()], text: Some("soon".into()), ..Default::default() };
        let text = asked(Words::of("en"), "Which one?", &[option("a", "This"), option("b", "That")], Some(&answer));
        assert_eq!(text, "Which one?\n- This\n- That\nAnswer: That\nsoon");
        assert_eq!(quoted(Words::of("fr"), ERROR, "a <b>\n*c*"), "**Erreur**\n\n> a &lt;b&gt;\n> \\*c\\*");
    }

    #[test]
    fn a_file_is_called_after_its_conversation() {
        assert!(name("Écrire la carte / v2").starts_with("écrire-la-carte-v2-20"));
        assert!(name("...").starts_with("conversation-20"));
    }
}
