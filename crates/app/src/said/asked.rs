//! What became of what an agent asked: a line with its sign, and the question behind it once it has its answer.

use super::{Laid, Scene};
use crate::{
    app::Order,
    asks,
    decision::Verdict,
    markdown::{self, Tier},
    runs::{self, Fold},
    sheet::{Act, Look, Setter, Sheet},
    store::{Conversation, Message},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon},
    web::points,
};
use api::{
    messages::{Part, Role},
    questions::{QuestionAnswer, told},
};
use egui::{
    Align2, Color32, Galley, Pos2, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::sync::Arc;

const WITHDRAWN: Text = Text("Withdrawn by the agent: {}", "Retirée par l'agent\u{a0}: {}");
const ANSWERED: Text = Text("You answered: {}", "Vous avez répondu\u{a0}: {}");
const BY_SCRIPT: Text = Text("A script answered: {}", "Un script a répondu\u{a0}: {}");
/// The answer to one that the agent did not wait for is a message of the person, further down.
const ASKED: Text = Text("Asked you: {}", "Vous a demandé\u{a0}: {}");
const FILES: Text = Text("Files given: {}", "Fichiers joints\u{a0}: {}");
const LEFT: f32 = 33.0;

/// The question that a prompt answers and what it says of it: an agent that did not wait hears both.
pub fn answers<'a>(open: &Conversation, prompt: &'a str) -> Option<(&'a str, &'a str)> {
    let said = prompt.strip_prefix("> ")?;
    let parts = open.messages.iter().flat_map(|message| &message.parts);
    let mut asked = parts.filter_map(|part| if let Part::Question { text, .. } = part { Some(text) } else { None });
    // It may have empty lines of its own.
    let known = asked.find(|asked| is_to(prompt, asked)).map(String::len);
    // It may stand before all that is known here. A person who quotes something marks each line of it.
    let before = || said.find("\n\n").filter(|end| open.before.is_some() && !said[..*end].contains("\n>"));
    let end = known.or_else(before)?;
    Some((&said[..end], said[end..].trim_start())).filter(|(asked, given)| !asked.is_empty() && !given.is_empty())
}

/// Whether a prompt is what the core makes of an answer to this question.
fn is_to(prompt: &str, asked: &str) -> bool {
    let said = prompt.strip_prefix("> ").and_then(|said| said.strip_prefix(asked));
    said.is_some_and(|after| after.starts_with("\n\n"))
}

/// Whether the answer to a question is a message of the person. A command that waited for it had it otherwise.
fn is_told(open: &Conversation, asked: &str) -> bool {
    let told = open.messages.iter().rev().filter(|message| message.head.role == Role::User);
    let mut told = told.flat_map(|message| &message.parts);
    told.any(|part| matches!(part, Part::Text(text) if is_to(points::shown(text), asked)))
}

/// Which of the questions of a message have their answer further down: that may come after it is laid out.
pub(super) fn told_below(open: &Conversation, message: &Message) -> Vec<bool> {
    let late = message.parts.iter().filter_map(|part| match part {
        Part::Question { text, answer: Some(Some(_)), r#async: Some(true), .. } => Some(is_told(open, text)),
        _ => None,
    });
    late.collect()
}

/// Two inks on one line, which ends where its room does.
fn line(set: &Setter, parts: [(&str, Color32); 2], width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for (said, ink) in parts {
        job.append(said, 0.0, Theme::text(Face::Text, TEXT_META, ink));
    }
    job.wrap = TextWrapping::truncate_at_width(width);
    set.job(job)
}

/// The sign of what was asked, then the words.
fn row(set: &Setter, (mark, ink): (char, Color32), said: Arc<Galley>) -> Sheet {
    let mut sheet = Sheet::default();
    sheet.mark(Align2::CENTER_CENTER, pos2(15.5, runs::MIDDLE), set.icon(mark, 15.0, ink));
    sheet.text(pos2(LEFT, runs::MIDDLE - said.size().y / 2.0), said);
    sheet.size.y = runs::LINE;
    sheet
}

/// A permission no call stands for: what was decided, and of what.
pub fn permission(set: &Setter, verdict: Verdict, tool: &str, width: f32) -> Sheet {
    let (theme, words) = (set.theme, set.words);
    let (mark, _, ink) = verdict.look(theme);
    let said = words.fill(verdict.receipt(), "");
    let about = crate::decision::unnamed(words, tool);
    row(set, (mark, ink), line(set, [(&said, theme.foreground), (&about, theme.muted)], width - LEFT))
}

/// A question that no longer waits.
pub(super) fn question(scene: &Scene, message: &Message, index: usize, width: f32, laid: &mut Laid) -> Option<Sheet> {
    let (set, theme, words) = (scene.set, scene.set.theme, scene.set.words);
    let part = &message.parts[index];
    let sign = (icon::ASKS, theme.subtle);
    let receipt = asks::decision::receipt(words, part).or_else(|| asks::setting::receipt(words, scene.store, part));
    if let Some((said, more)) = receipt {
        let mut sheet = row(set, sign, line(set, [(&said, theme.foreground), ("", theme.muted)], width - LEFT - 28.0));
        if let Some(more) = more {
            sheet.tool(set, pos2(width - 11.0, runs::MIDDLE), icon::INFO, more, Act::Tells);
        }
        return Some(sheet);
    }
    let Part::Question { text, options, answer: Some(answer), withdrawn, r#async, .. } = part else { return None };
    let Some(answer) = answer else {
        let says = if *withdrawn == Some(true) { WITHDRAWN } else { Verdict::Unanswered.receipt() };
        let said = words.fill(says, told::head(text));
        return Some(row(set, sign, line(set, [(&said, theme.muted), ("", theme.muted)], width - LEFT)));
    };
    let given = given(answer, |id| options.iter().find(|one| one.id == *id).map_or(id, |one| &one.label).into());
    let files = answer.attachments.iter().flatten().filter_map(|file| file.name.clone()).collect::<Vec<_>>().join(", ");
    let files = (!files.is_empty()).then(|| words.fill(FILES, files));
    let fold = Fold::Step((message.head.id, index));
    let open = scene.folds.contains(&fold);
    let answered = if answer.by_script == Some(true) { BY_SCRIPT } else { ANSWERED };
    let (says, short) = match (r#async, given.is_empty()) {
        (Some(true), _) if is_told(scene.open, text) => (ASKED, told::head(text)),
        (_, true) => (answered, files.clone().unwrap_or_default()),
        (_, false) => (answered, given.clone()),
    };
    let whole = words.fill(says, &short);
    let said = line(set, [(&words.fill(says, ""), theme.muted), (&short, theme.foreground)], width - LEFT - 28.0);
    let mut sheet = Sheet::default();
    let right = LEFT + said.size().x;
    let place = Rect::from_min_size(Pos2::ZERO, vec2(right + 28.0, runs::LINE));
    sheet.press(place, whole, Look::Bare, Order::Fold(fold));
    sheet.mark(Align2::CENTER_CENTER, pos2(15.5, runs::MIDDLE), set.icon(sign.0, 15.0, sign.1));
    sheet.mark(Align2::LEFT_CENTER, pos2(LEFT, runs::MIDDLE), said);
    let chevron = set.icon(if open { icon::CHEVRON_DOWN } else { icon::CHEVRON_RIGHT }, 12.0, theme.muted);
    let mut more = Sheet::default();
    more.mark(Align2::CENTER_CENTER, pos2(right + 14.0, runs::MIDDLE), chevron);
    sheet.aside(place, more);
    sheet.size.y = runs::LINE;
    if open {
        let top = sheet.size.y + 4.0;
        let put = |sheet: &mut Sheet, said: &str, face| {
            let said = set.text(said, Theme::text(face, TEXT_META, theme.foreground), width - LEFT);
            sheet.text(pos2(LEFT, sheet.size.y + 4.0), said);
        };
        let told::Told { head, body } = told::cut(text);
        put(&mut sheet, &head, Face::Medium);
        if !body.is_empty() {
            let (from, tier) = (Some((message.head.id, index)), Tier::Plan);
            let told = markdown::Told { from, folds: scene.folds, streams: false, begins: false, tier, files: true };
            let known = laid.prose.entry(index).or_default();
            let body = markdown::answer(set, &body, width - LEFT, theme.foreground, known, Some(&told));
            let top = sheet.size.y + 6.0;
            sheet.place(&body, vec2(LEFT, top));
            sheet.size.y = top + body.size.y + 4.0;
        }
        for said in [Some(&given), files.as_ref()].into_iter().flatten().filter(|said| !said.is_empty()) {
            put(&mut sheet, said, Face::Text);
        }
        let rail = Rect::from_min_max(pos2(15.0, top), pos2(16.0, sheet.size.y + 4.0));
        sheet.fill(rail, 0, theme.border, Color32::TRANSPARENT);
        sheet.size.y += 4.0;
    }
    Some(sheet)
}

/// What was picked, then what was written.
fn given(answer: &QuestionAnswer, label: impl Fn(&String) -> String) -> String {
    let picked = answer.option_ids.iter().map(label).collect::<Vec<_>>().join(", ");
    let written = answer.text.as_deref().unwrap_or_default().trim();
    match (picked.is_empty(), written.is_empty()) {
        (false, false) => format!("{picked}: {written}"),
        (true, _) => written.into(),
        (false, true) => picked,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::said::talk::{Talk, painted, text};
    use serde_json::json;

    #[test]
    fn what_a_script_sent_says_so() {
        let said = |client: &str| {
            let sent = json!({ "type": "text", "text": "Hello", "sentFrom": { "client": client, "device": null } });
            let open = Talk::default().turn("a", None, &json!({})).says("a", "user", 0, &[sent]).open();
            painted(&open, |scene| super::super::asked(scene, &open.messages[0]))
        };
        assert!(said("script").iter().any(|line| line == "Sent by a script"), "{:?}", said("script"));
        assert!(!said("shell").iter().any(|line| line == "Sent by a script"));
    }

    #[test]
    fn what_a_script_answered_says_so() {
        let card = json!({ "type": "question", "questionId": api::QuestionId::new(), "text": "Now?", "options": [],
            "allowText": true, "multiple": false, "answer": { "optionIds": [], "text": "Yes", "byScript": true } });
        let open = Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[card]).open();
        let said = crate::said::talk::told(&open, &[]);
        assert!(said.iter().any(|line| line.contains("A script answered: ")), "{said:?}");
    }

    #[test]
    fn what_a_person_quotes_is_theirs() {
        let asked = json!({
            "type": "question", "questionId": api::QuestionId::new(), "text": "Now?\n\nOr later?", "options": [], "allowText": true,
            "multiple": false, "async": true, "answer": { "optionIds": [], "text": "Now" },
        });
        let to = "> Now?\n\nOr later?\n\nNow";
        let talk = Talk::default().turn("a", None, &json!({})).says("a", "assistant", 0, &[asked]);
        let mut open = talk.open();
        assert_eq!(told_below(&open, &open.messages[0]), [false], "a command waited for it");
        assert_eq!(answers(&open, to), Some(("Now?\n\nOr later?", "Now")));
        assert_eq!(answers(&open, "> It is warm\n\nIt is not"), None);
        // What it answers may be further up than what is known.
        open.before = Some(open.messages[0].head.id);
        assert_eq!(answers(&open, "> When?\n\nNow"), Some(("When?", "Now")));
        assert_eq!(answers(&open, "> It is warm\n> It is cut\n\nIt is not"), None);

        open.messages.extend(Talk::default().says("a", "user", 1, &[text(to)]).messages);
        assert_eq!(told_below(&open, &open.messages[0]), [true]);
    }
}
