//! What stands over the changes: which files there are, how their lines are shown, and what is asked of the agent.

use super::{Changes, GO, REFRESH, Wish};
use crate::{
    app::{Order, View},
    diff::{self, Ways},
    edits::CHANGED_FILES,
    menu,
    panel::files::sign,
    sheet::{Look, Setter, press},
    texts::{self, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use egui::{Id, Rect, Response, ScrollArea, Ui, pos2, vec2};

const FILES: Text = Text("{} files", "{} fichiers");
const FILE: Text = Text("1 file", "1 fichier");
const VIEW: Text = Text("View", "Affichage");
const NO_WRAP: Text = Text("No wrap", "Lignes entières");
const WRAP: Text = Text("Wrap lines", "Retour à la ligne");
const SPLIT: Text = Text("Side by side", "Côte à côte");
const IGNORE: Text = Text("Ignore whitespace changes", "Ignorer les changements d'espaces");
const REVIEW: Text = Text(
    "Ask the agent to review these changes. The request goes in the message box for you to send.",
    "Demander à l'agent de relire ces modifications. La demande va dans la zone de message, à vous de l'envoyer.",
);
const REVIEW_PROMPT: Text = Text(
    "Review the uncommitted changes in this working tree: read git status and git diff, new files included. List each \
     problem on its own line, most important first, with its file and line: bugs, regressions, missing tests, unclear \
     code. Do not edit, create or delete files, and do not commit.",
    "Relis les modifications non validées de cette copie de travail : lis git status et git diff, nouveaux fichiers \
     compris. Liste chaque problème sur sa propre ligne, du plus important au moins important, avec son fichier et sa \
     ligne : bogues, régressions, tests manquants, code peu clair. Ne modifie, ne crée ni ne supprime aucun fichier, \
     et ne fais pas de commit.",
);

impl Changes {
    pub(super) fn head(&self, ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
        let (set, words) = (view.set, view.set.words);
        let at = |nth: usize| pos2(place.right() - 24.0 - nth as f32 * 32.0, place.center().y);
        let id = Id::unique("changes head");
        if menu::small(ui, set, id.with("refresh"), at(0), icon::REFRESH, words.say(texts::REFRESH)).clicked() {
            orders.push(Order::Panel(Wish::Flip(REFRESH.into())));
        }
        let ways = menu::small(ui, set, id.with("ways"), at(1), icon::WRAP, words.say(VIEW));
        menu::under(&ways, |ui| options(ui, view, self.ways, place.width(), orders));
        let sides = self.sides();
        let (side, _, all) = if sides[0].2.is_empty() { sides[1] } else { sides[0] };
        if all.is_empty() {
            return;
        }
        if menu::small(ui, set, id.with("review"), at(2), icon::SCAN_EYE, words.say(REVIEW)).clicked() {
            orders.push(Order::Write(words.say(REVIEW_PROMPT).into()));
        }
        // What git does not count, a new file, is counted once it was read.
        let count = |change: &api::git::GitChange| match change.additions {
            Some(more) => (more as usize, change.deletions.unwrap_or_default() as usize),
            None => {
                let seen = self.diffs.get(&format!("{side}{}", change.path));
                seen.and_then(|seen| seen.as_ref().ok()).map_or((0, 0), |seen| seen.change.count)
            }
        };
        let changed = all.iter().map(count).fold((0, 0), |sum, one| (sum.0 + one.0, sum.1 + one.1));
        let chip = self.chip(ui, set, id.with("files"), place, all.len(), changed);
        menu::under(&chip, |ui| {
            ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (side, title, files) in sides.into_iter().filter(|(.., files)| !files.is_empty()) {
                    menu::head(ui, set, words.say(title));
                    for file in files {
                        let (mark, _) = sign(set.theme, file.status);
                        if ui.push_id(side, |ui| menu::item(ui, set, mark, &file.path)).inner {
                            let key = format!("{GO}{}\n{side}{}", words.say(title), file.path);
                            orders.push(Order::Panel(Wish::Flip(key)));
                        }
                    }
                }
            });
        });
    }

    /// How many files there are, and what opens their list.
    fn chip(&self, ui: &Ui, set: &Setter, id: Id, place: Rect, count: usize, changed: (usize, usize)) -> Response {
        let theme = set.theme;
        let said = if count == 1 { set.words.say(FILE).into() } else { set.words.fill(FILES, count) };
        let said = set.line(said, Theme::text(Face::Medium, TEXT_META, theme.foreground), f32::INFINITY);
        let tally = diff::tally(set, changed);
        let size = vec2(said.size().x + tally.size().x + 46.0, 28.0);
        let ground = Rect::from_min_size(pos2(place.left() + 8.0, place.center().y - 14.0), size);
        let name = set.words.say(CHANGED_FILES);
        let pressed = press(ui, id, ground, name, Look::Bare, theme).on_hover_text(name);
        let mut left = ground.left() + 8.0;
        let chevron = set.icon(icon::CHEVRON_DOWN, 13.0, theme.muted);
        for galley in [said, tally, chevron] {
            let wide = galley.size().x;
            ui.painter().galley(pos2(left, ground.center().y - galley.size().y / 2.0), galley, theme.foreground);
            left += wide + 8.0;
        }
        pressed
    }
}

/// The ways to read the lines, the same for all of the files.
fn options(ui: &mut Ui, view: &View, ways: Ways, width: f32, orders: &mut Vec<Order>) {
    let (set, words, now) = (view.set, view.set.words, ways.within(width));
    let mut wants = |ways: Ways| {
        orders.extend(serde_json::to_value(ways).ok().map(|ways| Order::Set("window.panel.ways", ways)));
    };
    for (name, on, to) in [
        (NO_WRAP, !now.split && !now.wrap, Ways { split: false, wrap: false, ..ways }),
        (WRAP, !now.split && now.wrap, Ways { split: false, wrap: true, ..ways }),
        (SPLIT, now.split, Ways { split: true, ..ways }),
    ] {
        if (name != SPLIT || Ways::fits(width)) && menu::choice(ui, set, on, words.say(name), None) {
            wants(to);
        }
    }
    menu::rule(ui, set);
    if menu::choice(ui, set, ways.ignore, words.say(IGNORE), None) {
        wants(Ways { ignore: !ways.ignore, ..ways });
    }
}
