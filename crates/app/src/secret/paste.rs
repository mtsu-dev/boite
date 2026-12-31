//! What a person is asked when they paste keys in the box: to have the agent know them by a reference, or not.

use super::{Card, Heard, Wish, keys::Keys, lasts, wire};
use crate::{
    app::{Order, Shown, View, late},
    composer::field,
    form::{CONTROL, TEXT_HEAD, button, button_wide},
    link::Link,
    menu,
    sheet::{Look, Setter},
    store::News,
    texts::{CLOSE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Empty, ProjectId,
    core::Overheard,
    projects,
    secrets::{Lifetime, SecretRef},
};
use egui::{
    Color32, Event, Frame, Galley, Id, Margin, Modal, Rect, Role, ScrollArea, Sense, Ui, UiBuilder, WidgetInfo,
    accesskit::Live, pos2, text::LayoutJob, text_edit::TextEditState, vec2,
};
use std::{mem, ops::Range, sync::Arc};
use zeroize::Zeroizing;

const ONE: Text = Text("API key detected", "Clé API détectée");
const MANY: Text = Text("{} API keys detected", "{} clés API détectées");
const SHOW: Text = Text("Show key {}", "Afficher la clé {}");
const HIDE: Text = Text("Hide key {}", "Masquer la clé {}");
const TOO_MANY: Text = Text(
    "Only the first {} keys are shown. Paste up to {} keys at a time to protect them.",
    "Seules les {} premières clés sont affichées. Collez au maximum {} clés à la fois pour les protéger.",
);
/// What is between stars is said louder.
const WARNING: Text = Text(
    "Agent conversations are saved in *PLAIN TEXT* on disk, and this key will be sent to the agent in *PLAIN TEXT*. You'd better protect it.",
    "Les conversations des agents sont écrites en *CLAIR* sur le disque, et cette clé sera envoyée en *CLAIR* à l'agent. Vous feriez mieux de la protéger.",
);
const WARNINGS: Text = Text(
    "Agent conversations are saved in *PLAIN TEXT* on disk, and these keys will be sent to the agent in *PLAIN TEXT*. You'd better protect them.",
    "Les conversations des agents sont écrites en *CLAIR* sur le disque, et ces clés seront envoyées en *CLAIR* à l'agent. Vous feriez mieux de les protéger.",
);
const PROTECT: Text = Text("Protect the key", "Protéger la clé");
const PROTECT_ALL: Text = Text("Protect the keys", "Protéger les clés");
const ANYWAY: Text = Text("Paste anyway (not good)", "Coller quand même (pas bien)");
const FAILED: Text = Text(
    "Couldn't protect the key. Nothing was pasted. Check your connection and update Boite on the host.",
    "Impossible de protéger la clé. Rien n'a été collé. Vérifiez la connexion et mettez Boite à jour sur la machine hôte.",
);
const ELSEWHERE: Text = Text(
    "This connection is not encrypted. To protect the key, open Boite on its computer, by its local address, over HTTPS or Tailscale.",
    "Cette connexion n'est pas chiffrée. Pour protéger la clé, ouvrez Boite sur son ordinateur, par son adresse locale, en HTTPS ou par Tailscale.",
);
/// How many keys the core takes at once.
const MOST: usize = 64;
const WIDE: f32 = 420.0;

/// What was pasted, while the person is asked.
pub struct Pasted {
    /// Which one of all that were.
    number: usize,
    of: Shown,
    keys: Keys,
    /// The letters of the box that it takes the place of.
    over: Range<usize>,
    lifetime: Lifetime,
    /// The only key that is shown whole.
    seen: Option<usize>,
    sent: bool,
    failed: bool,
    /// What each key is to be called in the text.
    refs: Option<Vec<SecretRef>>,
    /// The keyboard was brought to it.
    held: bool,
}

/// What is shown of a key: enough to know which one it is.
fn masked(value: &str) -> String {
    let all: Vec<char> = value.chars().collect();
    let (first, dots) = if all.len() < 32 { (0, 4) } else { (6, 8) };
    let last = if all.len() < 32 { 2 } else { 4 };
    let ends = |part: &[char]| part.iter().collect::<String>();
    ends(&all[..first]) + &"\u{2022}".repeat(dots) + &ends(&all[all.len().saturating_sub(last)..])
}

impl Card {
    /// Takes a paste that has keys in it before the box does.
    pub fn catch(&mut self, ui: &Ui, shown: Shown) {
        if !ui.memory(|memory| memory.has_focus(field())) {
            return;
        }
        let mut found = None;
        ui.input_mut(|input| {
            input.events.retain_mut(|event| {
                let Event::Paste(text) = event else { return true };
                let Some(keys) = Keys::of(text) else { return true };
                drop(Zeroizing::new(mem::take(text)));
                found = Some(keys);
                false
            });
        });
        let Some(keys) = found else { return };
        let state = TextEditState::load(ui.ctx(), field());
        let over = state.and_then(|state| state.cursor.char_range()).map_or(usize::MAX..usize::MAX, |range| {
            let (one, other) = (range.primary.index.0, range.secondary.index.0);
            one.min(other)..one.max(other)
        });
        let (lifetime, seen, refs) = (lasts::USUAL, None, None);
        self.pastes += 1;
        let (number, sent, failed, held) = (self.pastes, false, false, false);
        self.pasted = Some(Pasted { number, of: shown, keys, over, lifetime, seen, refs, sent, failed, held });
    }

    /// Asks what to do of a paste, over the window. Once it is known, puts it in what is written, and says where the
    /// caret goes.
    pub fn paste(&mut self, ui: &Ui, view: &View, text: &mut String, orders: &mut Vec<Order>) -> Option<usize> {
        let pasted = self.pasted.as_mut()?;
        let chosen = pasted.show(ui, view, orders);
        let refs = pasted.refs.as_ref().map(|refs| refs.iter().map(ToString::to_string).collect::<Vec<_>>());
        let said = match (refs, chosen) {
            (Some(refs), _) => pasted.keys.replaced(&refs),
            (None, Some(true)) => Some(pasted.keys.text().to_string()),
            (None, Some(false)) => None,
            (None, None) => return None,
        };
        let over = self.pasted.take()?.over;
        late::expected(ui.ctx());
        ui.memory_mut(|memory| memory.request_focus(field()));
        let said = said?.replace("\r\n", "\n").replace('\r', "\n");
        let at = |letter: usize| text.char_indices().nth(letter).map_or(text.len(), |(at, _)| at);
        let place = at(over.start)..at(over.end);
        let caret = text[..place.start].chars().count() + said.chars().count();
        text.replace_range(place, &said);
        Some(caret)
    }

    /// Sends what was pasted to the core, which gives back what to call each key.
    /// Those of a conversation of no project are for the drafts, which the core makes if there are none.
    pub(super) fn protect(&mut self, link: &Link, drafts: Option<ProjectId>) {
        let Some(pasted) = self.pasted.as_mut().filter(|pasted| pasted.sent == drafts.is_some()) else { return };
        (pasted.sent, pasted.failed, pasted.seen) = (true, false, None);
        let (keys, lifetime, number) = (&pasted.keys, pasted.lifetime, pasted.number);
        let thread_id = pasted.of.thread();
        let project_id = pasted.of.draft().flatten().or(drafts);
        if thread_id.is_none() && project_id.is_none() {
            return link.try_ask::<projects::Drafts>(Empty {}, move |answer| match answer {
                Ok(project) => News::Then(Box::new(Order::Secret(Wish::Protect(Some(project.id))))),
                Err(_) => News::Secret(Heard::Protected(number, None)),
            });
        }
        let values = (0..keys.len()).map(|which| Zeroizing::new(keys.value(which).to_string())).collect();
        link.try_ask::<wire::Protect>(wire::ProtectParams { thread_id, project_id, values, lifetime }, move |answer| {
            News::Secret(Heard::Protected(number, answer.ok().map(|given| given.refs)))
        });
    }

    /// The core took the keys, or did not. The answer to a paste that was put away is for no other one.
    pub(super) fn protected(&mut self, number: usize, refs: Option<Vec<SecretRef>>) {
        if let Some(pasted) = self.pasted.as_mut().filter(|pasted| pasted.sent && pasted.number == number) {
            (pasted.sent, pasted.failed) = (false, refs.is_none());
            pasted.refs = refs;
        }
    }

    /// Forgets what was pasted somewhere else, and hides what is shown of it once the person looks elsewhere.
    pub(super) fn keep_pasted(&mut self, ui: &Ui, shown: Shown) {
        self.pasted.take_if(|pasted| pasted.of != shown);
        if let Some(pasted) = self.pasted.as_mut().filter(|_| !ui.input(|input| input.focused)) {
            pasted.seen = None;
        }
    }
}

impl Pasted {
    /// Says whether to paste it as it is, or nothing of it, once the person chose.
    fn show(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> Option<bool> {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.overlay());
        let count = self.keys.len();
        let title = if count > 1 { words.fill(MANY, count) } else { words.say(ONE).into() };
        let shown = Modal::new(Id::unique("pasted")).frame(frame).show(ui.ctx(), |ui| {
            let width = WIDE.min(ui.ctx().content_rect().width() - 72.0);
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 16.0;
            let head = ui.allocate_response(vec2(width, 24.0), Sense::hover());
            head.widget_info(|| WidgetInfo::labeled(Role::Label, true, &title));
            let middle = head.rect.center().y;
            let mark = set.icon(icon::SHIELD_ALERT, 20.0, theme.live);
            ui.painter().galley(pos2(head.rect.left(), middle - mark.size().y / 2.0), mark, theme.live);
            let mut name = Theme::text(Face::Medium, TEXT_BODY, theme.foreground);
            name.font_id.size = TEXT_HEAD;
            let name = set.line(&title, name, width - 70.0);
            ui.painter().galley(pos2(head.rect.left() + 28.0, middle - name.size().y / 2.0), name, theme.foreground);
            let end = pos2(head.rect.right() - 13.0, middle);
            let closed =
                menu::small(ui, set, ui.scope_id().with("close"), end, icon::CLOSE, words.say(CLOSE)).clicked();

            let warning = words.say(if count > 1 { WARNINGS } else { WARNING });
            say(ui, loud(set, warning, width), &warning.replace('*', ""), false);
            self.list(ui, set, width);
            let room = ui.allocate_response(vec2(width, CONTROL), Sense::hover()).rect;
            let rest = |ui: &Ui, on: bool, id| {
                let rest = UiBuilder::new().max_rect(ui.max_rect()).id_salt(id);
                if on { rest } else { rest.disabled() }
            };
            let lasts = rest(ui, !self.sent, "lasts");
            // A part that takes room of its own would put what follows at the top again.
            lasts::choose(&ui.new_child(lasts), set, room.min, width, &mut self.lifetime);
            let way = view.store.link;
            let note = if count > MOST {
                Some((words.fill(TOO_MANY, MOST), theme.danger))
            } else if way == Some(Overheard::Anywhere) {
                Some((words.say(ELSEWHERE).into(), theme.danger))
            } else if self.failed {
                Some((words.say(FAILED).into(), theme.danger))
            } else {
                (way == Some(Overheard::Nearby)).then(|| (words.say(super::NEAR).into(), theme.muted))
            };
            if let Some((note, ink)) = note {
                let text = set.text(&note, Theme::text(Face::Text, TEXT_BODY, ink), width);
                say(ui, text, &note, ink == theme.danger);
            }
            let may = !self.sent && view.store.connected && count <= MOST && way != Some(Overheard::Anywhere);
            self.answer(ui, set, (width, rest), may, orders).or(closed.then_some(false))
        });
        shown.inner.or(shown.should_close().then_some(false))
    }

    /// The two buttons, one under the other where both do not fit.
    fn answer(
        &mut self,
        ui: &mut Ui,
        set: &Setter,
        (width, rest): (f32, impl Fn(&Ui, bool, &'static str) -> UiBuilder),
        may: bool,
        orders: &mut Vec<Order>,
    ) -> Option<bool> {
        let words = set.words;
        let protect = words.say(if self.keys.len() > 1 { PROTECT_ALL } else { PROTECT });
        let (first, other) = (button_wide(set, protect), button_wide(set, words.say(ANYWAY)));
        let beside = first + other + 8.0 <= width;
        let foot =
            ui.allocate_response(vec2(width, if beside { CONTROL } else { CONTROL * 2.0 + 8.0 }), Sense::hover());
        let at = |wide: f32, end: f32, line: f32| {
            Rect::from_min_size(pos2(foot.rect.right() - end - wide, foot.rect.top() + line), vec2(wide, CONTROL))
        };
        let part = ui.new_child(rest(ui, may, "protect"));
        if ui.is_sizing_pass() {
            // What is only measured cannot hold the keyboard.
            ui.ctx().request_repaint();
        } else if may && !mem::replace(&mut self.held, true) {
            ui.memory_mut(|memory| memory.request_focus(part.scope_id().with(("button", "pasted", protect))));
        }
        if button(&part, set, at(first, 0.0, 0.0), ("pasted", protect), Look::Primary) {
            orders.push(Order::Secret(Wish::Protect(None)));
        }
        let place = if beside { at(other, first + 8.0, 0.0) } else { at(other, 0.0, CONTROL + 8.0) };
        let part = ui.new_child(rest(ui, !self.sent, "anyway"));
        button(&part, set, place, ("pasted", words.say(ANYWAY)), Look::Bare).then_some(true)
    }

    /// The keys, masked. One at a time is shown whole.
    fn list(&mut self, ui: &mut Ui, set: &Setter, width: f32) {
        let (theme, words) = (set.theme, set.words);
        let tall = (ui.ctx().content_rect().height() * 0.28).min(192.0);
        let frame = Frame::new().fill(theme.card).stroke(Theme::hairline(theme.border)).corner_radius(8);
        frame.show(ui, |ui| {
            ui.set_width(width);
            ui.spacing_mut().item_spacing.y = 0.0;
            ScrollArea::vertical().max_height(tall).show(ui, |ui| {
                for which in 0..self.keys.len().min(MOST) {
                    let open = self.seen == Some(which);
                    let value = self.keys.value(which);
                    let hidden = masked(value);
                    let mut job = LayoutJob::simple(
                        if open { value.into() } else { hidden.clone() },
                        Theme::text(Face::Mono, TEXT_META, theme.foreground).font_id,
                        theme.foreground,
                        width - 64.0,
                    );
                    job.wrap.break_anywhere = true;
                    let said = set.job(job);
                    let line = ui.allocate_response(vec2(width, (said.size().y + 14.0).max(38.0)), Sense::hover());
                    line.widget_info(|| WidgetInfo::labeled(Role::Label, true, &hidden));
                    let place = line.rect;
                    if which > 0 {
                        ui.painter().hline(place.x_range(), place.top(), Theme::hairline(theme.border));
                    }
                    let at = pos2(place.left() + 12.0, place.center().y - said.size().y / 2.0);
                    ui.painter().galley(at, said, theme.foreground);
                    let (sign, name) = if open { (icon::EYE_OFF, HIDE) } else { (icon::EYE, SHOW) };
                    let (id, end) = (ui.scope_id().with(which), pos2(place.right() - 21.0, place.top() + 19.0));
                    let pressed = menu::small(ui, set, id, end, sign, &words.fill(name, which + 1));
                    if pressed.gained_focus() {
                        ui.scroll_to_rect(place, None);
                    }
                    if pressed.clicked() && !self.sent {
                        self.seen = (!open).then_some(which);
                    }
                }
            });
        });
    }
}

/// A text whose parts between stars are said louder.
fn loud(set: &Setter, text: &str, width: f32) -> Arc<Galley> {
    let mut job = LayoutJob::default();
    for (nth, part) in text.split('*').enumerate() {
        let (face, ink) =
            if nth % 2 == 1 { (Face::Title, set.theme.foreground) } else { (Face::Text, set.theme.muted) };
        job.append(part, 0.0, Theme::text(face, TEXT_BODY, ink));
    }
    job.wrap.max_width = width;
    set.job(job)
}

fn say(ui: &mut Ui, galley: Arc<Galley>, text: &str, now: bool) {
    let place = ui.allocate_response(galley.size(), Sense::hover());
    place.widget_info(|| WidgetInfo::labeled(Role::Label, true, text));
    if now {
        ui.ctx().accesskit_node_builder(place.id, |node| node.set_live(Live::Assertive));
    }
    ui.painter().galley(place.rect.min, galley, Color32::PLACEHOLDER);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_answer_is_for_the_paste_it_was_asked_for() {
        let pasted = |number| Pasted {
            number,
            of: Shown::Nothing,
            keys: Keys::of(&format!("sk-{}", "sample".repeat(6))).unwrap(),
            over: 0..0,
            lifetime: lasts::USUAL,
            seen: None,
            sent: true,
            failed: false,
            refs: None,
            held: false,
        };
        let mut card = Card { pasted: Some(pasted(2)), ..Card::default() };
        // The first one was put away before the core said what to call its key.
        card.protected(1, Some(vec![SecretRef::new("")]));
        assert!(card.pasted.as_ref().is_some_and(|pasted| pasted.sent && pasted.refs.is_none()));
        card.protected(2, Some(vec![SecretRef::new("")]));
        assert!(card.pasted.is_some_and(|pasted| pasted.refs.is_some()));
    }
}
