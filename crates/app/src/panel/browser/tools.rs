//! What tests a page: a video of its tab, how that is made, and what the page said.

use super::{Browser, Deed, report::REPORT, takes::Step};
use crate::{
    app::{Order, View},
    dialogs, menu, outside,
    panel::cover::note,
    sheet::{spinner, taken},
    texts::{MORE, OPEN_OUTSIDE, SAVED_IN, Text},
    theme::icon,
};
use api::browser::{Codec, Ending, RECORDING_MAX};
use egui::{Id, Pos2, Rect, Ui, Vec2};

const FILM: Text = Text("Record this browser tab", "Enregistrer cet onglet");
const END: Text = Text("Stop recording", "Arrêter la vidéo");
const SAVES: Text = Text("Saving the video", "Enregistrement de la vidéo");
const VIDEO: Text = Text("How videos are made", "Réglages de la vidéo");
const RATE: Text = Text("Record at {} frames per second", "Enregistrer à {} images par seconde");
const CODEC: Text = Text("Encode as {}", "Encoder en {}");
const BY_ERROR: Text = Text("Recording stopped after an error.", "Enregistrement arrêté après une erreur.");
const BY_SIZE: Text = Text(
    "Recording stopped by itself at the {} MB size limit. The video plays up to that point.",
    "Enregistrement arrêté de lui-même à la limite de {} Mo. La vidéo se lit jusqu'à ce point.",
);
const LOST: Text = Text(
    "The video was lost: its tab closed while it recorded.",
    "La vidéo est perdue\u{a0}: son onglet s'est fermé pendant l'enregistrement.",
);

impl Browser {
    /// Begins a video or ends it, by the same button.
    pub(super) fn films(&mut self, ui: &mut Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let step = self.watched().and_then(|tab| self.takes.step(&tab.tab_id));
        if matches!(step, Some(Step::Starts | Step::Saves)) {
            spinner(ui, at, 6.0, set.theme.accent_text);
            let place = Rect::from_center_size(at, Vec2::splat(30.0));
            let held = ui.interact(place, Id::unique("saves"), egui::Sense::hover());
            held.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, words.say(SAVES)));
            held.on_hover_text(words.say(SAVES));
            return;
        }
        let runs = matches!(step, Some(Step::Runs));
        let (mark, name, deed) =
            if runs { (icon::SQUARE, END, Deed::Stop) } else { (icon::CIRCLE_DOT, FILM, Deed::Film) };
        let pressed = menu::small(ui, set, Id::unique("video"), at, mark, words.say(name));
        if runs {
            // Red says that it goes on.
            ui.painter().rect_filled(Rect::from_center_size(at, Vec2::splat(12.0)), 2, set.theme.danger);
        }
        if taken(ui, &pressed, mark) {
            self.does(deed, orders);
        }
    }

    pub(super) fn more(&mut self, ui: &mut Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let opens = menu::small(ui, set, Id::unique("page tools"), at, icon::MORE, words.say(MORE));
        let url = self.frame.as_ref().map(|frame| frame.url.clone()).filter(|url| url.starts_with("http"));
        menu::under(&opens, |ui| {
            if menu::item(ui, set, icon::BUG, words.say(REPORT)) {
                self.does(Deed::Report { clear: false }, orders);
            }
            let line = menu::more(ui, set, icon::FILM, words.say(VIDEO));
            menu::further(ui, set, &line, |ui| {
                for rate in [30, 60] {
                    if menu::choice(ui, set, rate == self.film.rate, &words.fill(RATE, rate.to_string()), None) {
                        orders.push(Order::Set("window.panel.film.rate", rate.into()));
                    }
                }
                menu::rule(ui, set);
                for codec in Codec::ALL {
                    if menu::choice(ui, set, codec == self.film.codec, &words.fill(CODEC, codec.label()), None) {
                        let codec = serde_json::to_value(codec).unwrap_or_default();
                        orders.push(Order::Set("window.panel.film.codec", codec));
                    }
                }
            });
            if let Some(url) = url
                && menu::item(ui, set, icon::OUT, words.say(OPEN_OUTSIDE))
            {
                orders.push(Order::Visit(url));
            }
        });
    }

    /// Where the last video is, or why there is none, over the foot of the page. Says what is left of the room.
    pub(super) fn filmed(&mut self, ui: &Ui, view: &View, room: Rect, orders: &mut Vec<Order>) -> Rect {
        let Some((tab, step)) = self.thread.and_then(|thread| self.takes.over(thread)) else { return room };
        let words = view.set.words;
        let (said, path) = match step {
            Step::There(path, ending) => {
                let why = match ending {
                    Ending::Stopped => String::new(),
                    Ending::Size => format!("\n{}", words.fill(BY_SIZE, (RECORDING_MAX >> 20).to_string())),
                    Ending::Error => format!("\n{}", words.say(BY_ERROR)),
                };
                // A browser keeps where it puts them to itself.
                (words.fill(SAVED_IN, outside::told(&path)) + &why, dialogs::FOLDERS.then_some(path))
            }
            Step::Failed(why) => (why, None),
            _ => (words.say(LOST).into(), None),
        };
        let (closed, left) = note(ui, view, room, &said, path, orders);
        if closed {
            self.takes.forget(&tab);
        }
        left
    }
}
