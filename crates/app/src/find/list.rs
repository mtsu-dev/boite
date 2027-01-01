//! Every place where the words are, by its day, its time, who said it and what is around it.

use super::{Bar, Hit, MOST, ROW, read, row_id};
use crate::{
    app::View,
    said::is_by_script,
    sheet::{Look, press},
    store::Conversation,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_META, Theme},
};
use api::messages::Role;
use egui::{EventFilter, Key, Modifiers, RichText, ScrollArea, Sense, Ui, pos2, text::LayoutJob, vec2};
use std::collections::HashMap;

const MORE: Text =
    Text("{} more: narrow the search to see them", "{} de plus\u{a0}: précisez la recherche pour les voir");

/// The words before a place, those that were looked for, and the words after them, on one line.
fn excerpt(text: &str, at: usize, long: usize) -> (String, String, String) {
    let letters: Vec<char> = text.chars().collect();
    // What was found may have been in more words than there are by now.
    let at = at.min(letters.len());
    let long = long.min(letters.len() - at);
    let flat = |from: usize, to: usize| letters[from..to].iter().collect::<String>().replace(char::is_whitespace, " ");
    let mut from = at.saturating_sub(28);
    if from > 0 {
        from = letters[from..at].iter().position(|letter| *letter == ' ').map_or(from, |space| from + space + 1);
    }
    let (end, last) = (at + long, letters.len());
    let mut to = (end + 72).min(last);
    if to < last {
        to = letters[end..to].iter().rposition(|letter| *letter == ' ').map_or(to, |space| end + space);
    }
    let dots = |cut: bool| if cut { "..." } else { "" };
    (format!("{}{}", dots(from > 0), flat(from, at)), flat(at, end), format!("{}{}", flat(end, to), dots(to < last)))
}

impl Bar {
    /// The day that each line of the list opens, if it does.
    pub(super) fn days(&self, view: &View, open: &Conversation) -> Vec<Option<String>> {
        let at: HashMap<_, _> =
            open.messages.iter().map(|message| (message.head.id, message.head.created_at)).collect();
        let mut last = String::new();
        let day = |hit: &Hit| {
            let day = at.get(&hit.message).map_or(String::new(), |at| view.set.words.day(*at));
            (day != last).then(|| {
                last.clone_from(&day);
                day
            })
        };
        self.hits.iter().take(MOST).map(day).collect()
    }

    pub(super) fn list(&mut self, ui: &mut Ui, view: &View, open: &Conversation, days: &[Option<String>]) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let of: HashMap<_, _> = open.messages.iter().map(|message| (message.head.id, message)).collect();
        let focused = ui.memory(egui::Memory::focused);
        let on = (0..days.len()).find(|nth| focused == Some(row_id(*nth)));
        if let Some(on) = on {
            let vertical_arrows = true;
            ui.memory_mut(|memory| {
                memory.set_focus_lock_filter(row_id(on), EventFilter { vertical_arrows, ..<_>::default() });
            });
            let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
            let to = match () {
                () if pressed(Key::ArrowDown) => Some((on + 1).min(days.len() - 1)),
                () if pressed(Key::ArrowUp) => Some(on.saturating_sub(1)),
                () if pressed(Key::Home) => Some(0),
                () if pressed(Key::End) => Some(days.len() - 1),
                () => None,
            };
            if let Some(to) = to {
                ui.memory_mut(|memory| memory.request_focus(row_id(to)));
            }
        }
        let current = self.index();
        let mut picked = None;
        ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            for (nth, day) in days.iter().enumerate() {
                let hit = self.hits[nth];
                if let Some(day) = day {
                    let place = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), Sense::hover()).0;
                    let day = set.line(day, Theme::text(Face::Title, TEXT_META, theme.subtle), place.width() - 16.0);
                    ui.painter().galley(
                        pos2(place.left() + 8.0, place.bottom() - day.size().y - 2.0),
                        day,
                        theme.subtle,
                    );
                }
                let place = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::hover()).0;
                if ui.memory(|memory| memory.has_focus(row_id(nth))) && on != Some(nth) {
                    ui.scroll_to_rect(place, None);
                }
                // The one it is at is in sight when the list opens.
                if nth == current && ui.memory(|memory| memory.data.get_temp(ui.scope_id()) != Some(current)) {
                    ui.memory_mut(|memory| memory.data.insert_temp(ui.scope_id(), current));
                    ui.scroll_to_rect(place, None);
                }
                let Some(message) = of.get(&hit.message).filter(|_| ui.is_rect_visible(place) || on.is_some()) else {
                    continue;
                };
                let Some(text) = read(view.store, words, message, hit.part) else { continue };
                let (lead, word, tail) = excerpt(&text, hit.at, self.needle.len());
                let who = match message.head.role {
                    Role::User if is_by_script(message) => Text("Script", "Script"),
                    Role::User => Text("You", "Vous"),
                    Role::Assistant => Text("Agent", "Agent"),
                    Role::System => Text("Boite", "Boite"),
                };
                let head = format!("{}  {}", words.clock(message.head.created_at), words.say(who));
                if nth == current {
                    ui.painter().rect_filled(place, RADIUS_LG, theme.active);
                }
                let name = format!("{head}: {lead}{word}{tail}");
                if press(ui, row_id(nth), place, &name, Look::Bare, theme).clicked() {
                    picked = Some(hit);
                }
                let head = set.line(head, Theme::text(Face::Text, TEXT_META, theme.muted), place.width() - 16.0);
                ui.painter().galley(place.min + vec2(8.0, 5.0), head, theme.muted);
                let mut job = LayoutJob::default();
                job.append(&lead, 0.0, Theme::text(Face::Text, TEXT_META, theme.muted));
                job.append(&word, 0.0, Theme::text(Face::Title, TEXT_META, theme.foreground));
                job.append(&tail, 0.0, Theme::text(Face::Text, TEXT_META, theme.muted));
                job.wrap = egui::text::TextWrapping::truncate_at_width(place.width() - 16.0);
                ui.painter().galley(place.min + vec2(8.0, 24.0), set.job(job), theme.muted);
            }
            if self.hits.len() > MOST {
                let more = words.fill(MORE, self.hits.len() - MOST);
                ui.label(RichText::new(more).size(TEXT_META).color(theme.muted));
            }
        });
        if let Some(hit) = picked {
            // They chose to be there.
            (self.at, self.back, self.listed, self.calls) = (Some(hit), None, false, true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        super::{places, plain},
        *,
    };

    fn letters(text: &str) -> Vec<char> {
        plain(text).collect()
    }

    #[test]
    fn a_place_has_the_words_around_it() {
        let text = format!("{}the parser drops\nthe last row {}", "before ".repeat(20), "after ".repeat(30));
        let at = places(&text, &letters("Drops"))[0];
        let (lead, word, tail) = excerpt(&text, at, 5);
        assert!(lead.starts_with("...") && lead.ends_with("the parser "), "{lead}");
        assert_eq!(word, "drops");
        assert!(tail.starts_with(" the last row after") && tail.ends_with("..."), "{tail}");
        assert_eq!(excerpt("row", 0, 3), (String::new(), "row".into(), String::new()));
        assert_eq!(excerpt("row", 9, 3), ("row".into(), String::new(), String::new()), "the text was longer");
    }
}
