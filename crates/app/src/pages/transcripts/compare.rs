//! The days of each mode beside those of the others. Those that are the person's own are written there.

use super::{Hand, IMAGES, MODES, Mode, days, policy};
use crate::{
    form::{Field, Form},
    texts::Text,
    theme::{Face, TEXT_META, Theme},
    tip,
    words::Words,
};
use api::{rules::Whole, settings::TranscriptPolicy};
use egui::{Rect, pos2, vec2};

pub const TITLE: Text = Text("Compare", "Comparer");
const NEVER: Text = Text("never", "jamais");
const AT_ONCE: Text = Text("at once", "aussitôt");
const WRONG: Text =
    Text("Enter a whole number between 0 and 3650 days.", "Saisissez un nombre entier entre 0 et 3650 jours.");
const USAGE: Text = Text("Usage and costs", "Usage et coûts");
const ALWAYS: Text = Text("always kept", "toujours gardés");
/// Each delay with what it does.
const FIELDS: [(Text, Text); 4] = [
    (
        Text("Quiet conversation, compacted", "Conversation sans activité, compactée"),
        Text(
            "The conversation stays open in the app. Replying to it starts a fresh agent session from what the app shows.",
            "La conversation reste ouverte dans l'app. Y répondre démarre une session d'agent neuve à partir de ce que l'app affiche.",
        ),
    ),
    (
        Text("Deleted conversation, compacted", "Conversation supprimée, compactée"),
        Text(
            "Until then it restores as it was. After, it leaves the app and stays readable for audits, by you and by agents.",
            "Avant ce délai elle se restaure telle quelle. Après, elle quitte l'app et reste lisible pour les audits, par vous et par les agents.",
        ),
    ),
    (
        Text("Deleted conversation, erased", "Conversation supprimée, effacée"),
        Text(
            "The conversation leaves the disk. Its usage stays counted.",
            "La conversation quitte le disque. Son usage reste compté.",
        ),
    ),
    (
        IMAGES,
        Text(
            "Captures and attached images of a deleted conversation, removed from its history. Where each one stood stays noted.",
            "Captures et images jointes d'une conversation supprimée, retirées de son historique. La place de chacune reste notée.",
        ),
    ),
];
const ROW: f32 = 40.0;

type Days = Option<Whole<0, 3650>>;

fn all(policy: &mut TranscriptPolicy) -> [&mut Days; 4] {
    let TranscriptPolicy { idle_compact_days, deleted_compact_days, deleted_erase_days, images_erase_days } = policy;
    [idle_compact_days, deleted_compact_days, deleted_erase_days, images_erase_days]
}

/// What one of the days of a policy is for, by its key.
pub(in super::super) fn delay(key: &str) -> Option<Text> {
    let all = ["idleCompactDays", "deletedCompactDays", "deletedEraseDays", "imagesEraseDays"];
    let nth = all.iter().position(|one| *one == key)?;
    Some(FIELDS[nth].0)
}

/// How long it waits.
pub(in super::super) fn when(words: &Words, wait: Option<u32>) -> String {
    match wait {
        None => words.say(NEVER).into(),
        Some(0) => words.say(AT_ONCE).into(),
        Some(wait) => days(words, wait),
    }
}

/// What was written as days: nothing is never.
fn read(text: &str) -> Result<Days, ()> {
    match text.trim() {
        "" => Ok(None),
        text => text.parse().ok().filter(|days| *days <= 3650).map(|days| Some(Whole(days))).ok_or(()),
    }
}

pub(super) fn show(form: &mut Form, mine: &mut Hand, (picked, custom): (Option<Mode>, TranscriptPolicy)) {
    let words = form.view.set.words;
    if !form.unfold(words.say(TITLE)) {
        mine.wrong = false;
        return;
    }
    let (set, theme) = (form.view.set, form.view.set.theme);
    let write = |form: &Form, place: Rect, text: &str, ink| {
        let text = set.line(text, Theme::text(Face::Text, TEXT_META, ink), place.width() - 6.0);
        form.read(place.center() - text.size() / 2.0, text, ink);
    };
    let head = form.more(32.0);
    let first = (head.width() * 0.36).max(150.0);
    let wide = (head.width() - first) / 4.0;
    let cell = |row: Rect, nth: usize| {
        Rect::from_min_size(pos2(row.left() + first + wide * nth as f32, row.top()), vec2(wide, row.height()))
    };
    for (nth, (mode, name, _)) in MODES.iter().enumerate() {
        let ink = if picked == Some(*mode) { theme.foreground } else { theme.muted };
        write(form, cell(head, nth), words.say(*name), ink);
    }
    let mut edited = custom;
    mine.wrong = false;
    for (field, (name, about)) in FIELDS.iter().enumerate() {
        let row = form.more(ROW);
        let name = words.say(*name);
        let said = set.line(name, Theme::text(Face::Text, TEXT_META, theme.foreground), first - tip::ROOM);
        let end = pos2(row.left() + said.size().x, row.center().y);
        form.read(row.left_center() - vec2(0.0, said.size().y / 2.0), said, theme.foreground);
        tip::show(form.ui, set, end, name, &[("", words.say(*about))]);
        for (nth, (mode, ..)) in MODES.iter().enumerate() {
            let value = *all(&mut policy(*mode, custom))[field];
            if *mode == Mode::Custom && picked == Some(Mode::Custom) {
                let place = cell(row, nth).shrink2(vec2(4.0, 3.0));
                let value = value.map(|days| days.0.to_string()).unwrap_or_default();
                let look = Field { hint: words.say(NEVER), stays: true, ..Field::default() };
                form.write(place, name, &value, look);
                match form.held(name).map(read) {
                    Some(Ok(days)) => *all(&mut edited)[field] = days,
                    Some(Err(())) => mine.wrong = true,
                    None => {}
                }
                continue;
            }
            let said = when(words, value.map(|days| days.0));
            write(form, cell(row, nth), &said, if value.is_none() { theme.subtle } else { theme.foreground });
        }
    }
    if mine.wrong {
        form.remark(words.say(WRONG), theme.danger);
    } else if edited != custom {
        mine.custom = Some(edited);
        mine.changed = form.ui.input(|input| input.time);
    }
    form.fact(words.say(USAGE), words.say(ALWAYS));
}
