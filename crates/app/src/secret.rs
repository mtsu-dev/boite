//! The card on which a person lends an agent the key it asks for, over the box. What they write is a row of dots, goes
//! to the core once, and is wiped here as it leaves.

mod keys;
mod lasts;
mod line;
mod paste;
mod wire;

pub use line::{ERASE, line};

use crate::{
    app::{Order, Shown, View, late},
    asks::ASKED_BY,
    form::{CONTROL, button, button_wide, named},
    link::Link,
    lit, menu,
    sheet::{Look, meta},
    store::{News, Store},
    texts::{DECLINE, FOLD_QUESTION, NEXT_QUESTION, OPEN, PREVIOUS_QUESTION, SEND, Text, UNFOLD_QUESTION},
    theme::{Face, RADIUS_LG, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon, pad},
    tip,
};
use api::{
    ProjectId, ThreadId, Time,
    core::Overheard,
    secrets::{CardId, Held, HeldChanged, Lifetime, Pending, SecretHeld, SecretRef, SecretRequest},
    threads::AboutParams,
};
use egui::{
    Context, Event, Frame, Id, Key, Margin, Modifiers, Rect, RichText, Role, ScrollArea, Sense, StrokeKind, TextEdit,
    Ui, UiBuilder, WidgetInfo, accesskit::Live, pos2, text_edit::TextEditState, vec2,
};
use std::mem;
use zeroize::Zeroizing;

const CARD: Text = Text("Secret requested by the agent", "Secret demandé par l'agent");
const NEVER: Text = Text("Never shown to the agent", "Jamais montrée à l'agent");
const VALUE_OF: Text = Text("Value of {}", "Valeur de {}");
const PASTE: Text = Text("Paste the value. Never shown to the agent.", "Collez la valeur. Jamais montrée à l'agent.");
const SIZE: Text = Text("{} of {max} KiB", "{} sur {max} Kio");
const TOO_LONG: Text =
    Text("Too long by {} bytes: {max} KiB at most", "Trop long de {} octets\u{a0}: {max} Kio au plus");
const PLACE: Text = Text("Question {} of {all}", "Question {} sur {all}");
const PLAIN: Text = Text(
    "This connection is not encrypted, so a key cannot be sent from here. Open Boite over HTTPS, Tailscale or its local address, or answer on the computer it runs on.",
    "Cette connexion n'est pas chiffrée\u{a0}: la clé ne peut pas partir d'ici. Ouvrez Boite en HTTPS, par Tailscale ou par son adresse locale, ou répondez sur l'ordinateur où il tourne.",
);
const NEAR: Text = Text(
    "This connection is not encrypted: someone on your network could read this key.",
    "Cette connexion n'est pas chiffrée\u{a0}: quelqu'un sur votre réseau pourrait lire cette clé.",
);
/// The largest value the core takes, in bytes.
const LARGEST: usize = 16 << 10;
/// The row of its name, which is all that is left of one that is folded.
const HEAD: f32 = 52.0;

/// What the core says about keys.
pub enum Heard {
    /// All the cards that wait.
    Waits(Vec<SecretRequest>),
    Asked(SecretRequest),
    Closed(CardId),
    /// It did not take the answer, and why.
    Refused(CardId, String),
    /// What to call each key of a paste, by its number, unless the core did not take them.
    Protected(usize, Option<Vec<SecretRef>>),
    /// All that conversations hold, then all that one of them does.
    Held(Vec<SecretHeld>),
    Holds(HeldChanged),
}

/// What a person does on a card.
#[derive(Clone, Debug)]
pub enum Wish {
    /// Brings this one up.
    Show(String),
    /// Sends what is written, or says no.
    Answer { thread: ThreadId, card: CardId, declined: bool },
    /// Gives the core the keys that were pasted, in this project when nothing else says where.
    Protect(Option<ProjectId>),
}

/// The card on screen, and what is written on it.
#[derive(Default)]
pub struct Card {
    of: Option<CardId>,
    value: Zeroizing<String>,
    lifetime: Lifetime,
    /// The value left, and the core did not answer yet.
    sent: bool,
    refused: Option<String>,
    /// Only its head shows. What is written waits there.
    folded: bool,
    /// What was pasted in the box with keys in it.
    pasted: Option<paste::Pasted>,
    /// How many times something was, to know what an answer is about.
    pastes: usize,
}

pub fn ask(link: &Link) {
    link.show::<Pending>(AboutParams::default(), |all| News::Secret(Heard::Waits(all)));
    link.show::<Held>(AboutParams::default(), |all| News::Secret(Heard::Held(all.held)));
}

/// Says whether conversations hold other keys than they did.
pub fn hear(store: &mut Store, card: &mut Card, heard: Heard) -> bool {
    match heard {
        Heard::Waits(all) => store.secrets = all,
        Heard::Asked(asked) => {
            store.secrets.retain(|known| known.id != asked.id);
            store.secrets.push(asked);
        }
        Heard::Closed(id) => store.secrets.retain(|known| known.id != id),
        Heard::Refused(id, why) if card.of.as_ref() == Some(&id) => {
            (card.sent, card.refused) = (false, Some(why));
        }
        Heard::Refused(..) => {}
        Heard::Protected(paste, refs) => card.protected(paste, refs),
        Heard::Held(all) => {
            let same = all.iter().map(|held| &held.r#ref).eq(store.held.iter().map(|held| &held.r#ref));
            store.held = all;
            return !same;
        }
        Heard::Holds(now) => {
            store.held.retain(|held| held.thread_id != now.thread_id);
            store.held.extend(now.held);
            return true;
        }
    }
    store.secrets.sort_by_key(|asked| asked.created_at);
    false
}

/// The cards of a conversation, then those of its subagents, that a person can still answer.
fn cards(store: &Store, thread: ThreadId) -> Vec<&SecretRequest> {
    let now = Time::now().0;
    let own = |asked: &&SecretRequest| asked.expires_at.0 > now && store.is_under(asked.thread_id, thread);
    let mut cards: Vec<_> = store.secrets.iter().filter(own).collect();
    cards.sort_by_key(|asked| asked.thread_id != thread);
    cards
}

impl Card {
    /// Each card has a field of its own: what is typed for one never lands in another.
    fn field(&self) -> Id {
        Id::unique("secret").with(&self.of)
    }

    /// Goes to the card of the conversation in view, and forgets what was written on another one. What still comes from
    /// the keyboard once a value left, in its field, may be the rest of it: it lands nowhere.
    pub fn tend(&mut self, ui: &Ui, store: &Store, shown: Shown) {
        self.keep_pasted(ui, shown);
        let cards = shown.thread().map(|thread| cards(store, thread)).unwrap_or_default();
        if !cards.iter().any(|asked| Some(&asked.id) == self.of.as_ref()) {
            let is_over = !store.secrets.iter().any(|asked| Some(&asked.id) == self.of.as_ref());
            let held = ui.memory(|memory| memory.has_focus(self.field()));
            self.turn(ui.ctx(), cards.first().map(|asked| asked.id.clone()));
            // Who answers several by the keyboard goes on with the next one.
            if held && is_over && self.of.is_some() {
                ui.memory_mut(|memory| memory.request_focus(self.field()));
            }
        }
        if self.sent && ui.memory(|memory| memory.has_focus(self.field())) {
            let writes = |event: &Event| matches!(event, Event::Text(_) | Event::Paste(_) | Event::Ime(_));
            ui.input_mut(|input| input.events.retain(|event| !writes(event)));
        }
    }

    fn turn(&mut self, ctx: &Context, to: Option<CardId>) {
        if self.of != to {
            self.wipe(ctx);
            let pasted = self.pasted.take();
            *self = Self { of: to, pasted, pastes: self.pastes, lifetime: lasts::USUAL, ..Self::default() };
        }
    }

    /// Takes what is written, and leaves none of it: the field itself remembers what was in it, to undo.
    fn wipe(&mut self, ctx: &Context) -> Zeroizing<String> {
        ctx.data_mut(|data| data.remove::<TextEditState>(self.field()));
        mem::take(&mut self.value)
    }

    pub fn grant(&mut self, ctx: &Context, link: &Link, wish: Wish) {
        match wish {
            Wish::Show(id) => {
                self.turn(ctx, id.parse().ok());
                self.folded = false;
                ctx.memory_mut(|memory| memory.request_focus(self.field()));
            }
            Wish::Answer { thread, card, declined } if !self.sent && self.of.as_ref() == Some(&card) => {
                let value = self.wipe(ctx);
                (self.sent, self.refused) = (true, None);
                let (request_id, lifetime) = (card.clone(), self.lifetime);
                let value = (!declined).then_some(value);
                let params = wire::AnswerParams { thread_id: thread, request_id, value, lifetime, declined };
                link.try_ask::<wire::Answer>(params, |answer| match answer {
                    Ok(_) => News::Done,
                    Err(problem) => News::Secret(Heard::Refused(card, problem.message)),
                });
            }
            Wish::Answer { .. } => {}
            Wish::Protect(project) => self.protect(link, project),
        }
    }

    /// Draws the card on what is below. Says how much room it takes.
    pub fn show(&mut self, ui: &mut Ui, view: &View, thread: ThreadId, below: Rect, orders: &mut Vec<Order>) -> f32 {
        let cards = cards(view.store, thread);
        let Some(at) = cards.iter().position(|asked| Some(&asked.id) == self.of.as_ref()) else {
            return 0.0;
        };
        let (asked, set, theme, words) = (cards[at], view.set, view.set.theme, view.set.words);
        // By a way that anybody could read, nothing is asked for: it could not be sent.
        let is_open = view.store.link == Some(Overheard::Anywhere);
        if is_open && !self.value.is_empty() {
            self.wipe(ui.ctx());
        }
        let left = (asked.expires_at.0 - Time::now().0) as f32 / 1000.0;
        ui.ctx().request_repaint_after_secs(left.max(0.0) + 0.05);

        let width = below.width() - 2.0 * pad::IN;
        let small = |text: &str, ink, width| set.text(text, Theme::text(Face::Text, TEXT_META, ink), width);
        let reason = set.text(&asked.reason, Theme::text(Face::Text, TEXT_BODY, theme.foreground), width);
        let reason_tall = reason.size().y.min(set.ctx.content_rect().height() * 0.25);
        let by = view.store.thread(asked.thread_id).filter(|by| by.id != thread);
        let by_tall = if by.is_some() { 30.0 } else { 0.0 };
        let way = match view.store.link {
            Some(Overheard::Nearby) => Some(NEAR),
            Some(Overheard::Anywhere) => Some(PLAIN),
            _ => None,
        };
        let way = way.map(|text| (small(words.say(text), theme.live, width), false));
        let note = self.note(view).map(|(text, ink)| (small(&text, ink, width), true));
        let notes: Vec<_> = note.into_iter().chain(way).collect();
        let notes_tall: f32 = notes.iter().map(|(note, _)| note.size().y + 8.0).sum();
        let decline = button_wide(set, words.say(DECLINE));
        let about = if is_open { "" } else { words.say(lasts::about(self.lifetime)) };
        let about = small(about, theme.muted, width - decline - 12.0);
        let foot = about.size().y.max(CONTROL);
        // The field, and how long the key is lent.
        let (write_tall, lasts_tall) = if is_open { (0.0, 0.0) } else { (CONTROL, lasts::tall(set, width) + 10.0) };
        let rest = by_tall + reason_tall + 14.0 + write_tall + notes_tall + 14.0 + lasts_tall + foot + pad::IN;
        let tall = if self.folded { HEAD } else { HEAD + rest };
        let bottom = below.top() - pad::APART;
        let place = Rect::from_min_max(pos2(below.left(), bottom - tall), pos2(below.right(), bottom));
        let card = ui.interact(place, self.field().with("card"), Sense::hover());
        card.widget_info(|| WidgetInfo::labeled(Role::Group, true, words.say(CARD)));
        ui.painter().rect(place, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        self.head(ui, view, (&cards, at), place, orders);
        if self.folded {
            return tall + pad::APART;
        }

        let mut top = place.top() + HEAD;
        if let Some(by) = by {
            let said = small(&words.fill(ASKED_BY, &by.title), theme.muted, f32::INFINITY);
            let open = Rect::from_min_size(
                pos2(place.right() - pad::IN + 10.0 - button_wide(set, words.say(OPEN)), top - 4.0),
                vec2(button_wide(set, words.say(OPEN)), 30.0),
            );
            let mark = set.icon(icon::BOT, 14.0, theme.muted);
            ui.painter().galley(pos2(place.left() + pad::IN, top + 3.0), mark, theme.muted);
            let room =
                Rect::from_min_max(pos2(place.left() + pad::IN + 22.0, top), pos2(open.left() - 8.0, top + 24.0));
            crate::cut::line(ui, said, room);
            if button(ui, set, open, ("secret", words.say(OPEN)), Look::Bare) {
                orders.push(Order::Show(Shown::Thread(by.id)));
            }
            top += by_tall;
        }
        let room = Rect::from_min_size(pos2(place.left() + pad::IN, top), vec2(width + 8.0, reason_tall));
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt(("reason", &asked.id)), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| lit::label(ui, reason));
        });
        top += reason_tall + 14.0;
        if !is_open {
            self.write(ui, view, asked, Rect::from_min_size(pos2(room.left(), top), vec2(width, CONTROL)), orders);
            top += write_tall;
        }
        for (note, is_news) in notes {
            let place = Rect::from_min_size(pos2(room.left(), top + 8.0), note.size());
            let told = ui.interact(place, self.field().with(("note", is_news)), Sense::hover());
            told.widget_info(|| WidgetInfo::labeled(Role::Label, true, note.text()));
            if is_news {
                ui.ctx().accesskit_node_builder(told.id, |node| node.set_live(Live::Assertive));
            }
            top = place.bottom();
            ui.painter().galley(place.min, note, theme.muted);
        }
        top += 14.0;
        let rest = UiBuilder::new().max_rect(place).id_salt("lasts");
        ui.scope_builder(if self.sent { rest.disabled() } else { rest }, |ui| {
            if !is_open {
                lasts::choose(ui, set, pos2(room.left(), top), width, &mut self.lifetime);
                top += lasts_tall;
            }
            ui.painter().galley(pos2(room.left(), top + (foot - about.size().y) / 2.0), about, theme.muted);
            let no = Rect::from_min_size(pos2(place.right() - pad::IN - decline, top), vec2(decline, foot));
            if button(ui, set, no, ("secret", words.say(DECLINE)), Look::Outline) {
                orders.push(answer(asked, true));
            }
        });
        tall + pad::APART
    }

    /// What the agent calls the key, and the way to the other cards.
    fn head(
        &mut self,
        ui: &Ui,
        view: &View,
        (all, at): (&[&SecretRequest], usize),
        place: Rect,
        orders: &mut Vec<Order>,
    ) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let middle = place.top() + HEAD / 2.0;
        let mark = set.icon(icon::KEY, 16.0, theme.live);
        ui.painter().galley(pos2(place.left() + pad::IN, middle - mark.size().y / 2.0), mark, theme.live);
        let said = words.fill(PLACE, at + 1).replace("{all}", &all.len().to_string());
        let said = meta(set, said, theme.muted);
        let ways = pad::SIGN + if all.len() < 2 { 22.0 } else { said.size().x + 92.0 };
        let name = Theme::text(Face::Mono, TEXT_BODY, theme.foreground);
        // The sign beside it has its room too.
        let name = set.line(&all[at].name, name, (place.width() - pad::IN - 53.0 - ways).max(40.0));
        let from = pos2(place.left() + pad::IN + 25.0, middle);
        let right = from.x + name.size().x;
        ui.painter().galley(from - vec2(0.0, name.size().y / 2.0), name, theme.foreground);
        tip::show(ui, set, pos2(right, middle), words.say(CARD), &[("", words.say(NEVER))]);
        let mut end = pos2(place.right() - pad::SIGN, middle);
        let (mark, name) =
            if self.folded { (icon::CHEVRON_DOWN, UNFOLD_QUESTION) } else { (icon::CHEVRON_UP, FOLD_QUESTION) };
        let fold = menu::small(ui, set, self.field().with("fold"), end, mark, words.say(name));
        ui.ctx().accesskit_node_builder(fold.id, |node| node.set_expanded(!self.folded));
        if fold.clicked() {
            self.folded = !self.folded;
            // Its height was counted before.
            ui.ctx().request_discard("the card folds");
        }
        if all.len() < 2 {
            return;
        }
        end.x -= 36.0;
        let ways =
            [(icon::CHEVRON_RIGHT, NEXT_QUESTION, at + 1), (icon::CHEVRON_LEFT, PREVIOUS_QUESTION, at + all.len() - 1)];
        for (nth, (sign, name, to)) in ways.into_iter().enumerate() {
            if menu::small(ui, set, self.field().with(nth), end, sign, words.say(name)).clicked() {
                orders.push(Order::Secret(Wish::Show(all[to % all.len()].id.to_string())));
            }
            end.x -= if nth == 0 { said.size().x + 40.0 } else { 0.0 };
        }
        let at = pos2(end.x + 20.0, middle - said.size().y / 2.0);
        ui.painter().galley(at, said, theme.muted);
    }

    /// What is wrong with the value, or near to be.
    fn note(&self, view: &View) -> Option<(String, egui::Color32)> {
        let (theme, words, size) = (view.set.theme, view.set.words, self.value.len());
        if let Some(why) = &self.refused {
            return Some((why.clone(), theme.danger));
        }
        let (text, said, ink) = match size {
            _ if size > LARGEST => (TOO_LONG, (size - LARGEST).to_string(), theme.danger),
            _ if size > LARGEST / 10 * 9 => (SIZE, format!("{:.1}", size as f32 / 1024.0), theme.muted),
            _ => return None,
        };
        Some((words.fill(text, said).replace("{max}", &(LARGEST >> 10).to_string()), ink))
    }

    /// The field, and the button that sends what is in it.
    fn write(&mut self, ui: &mut Ui, view: &View, asked: &SecretRequest, room: Rect, orders: &mut Vec<Order>) {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let id = self.field();
        let held = ui.memory(|memory| memory.has_focus(id));
        if held {
            late::hides(ui.ctx(), id, true);
        }
        let entered = held && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Enter));
        // How long the key is lent is chosen right under.
        let whole = words.say(lasts::send(self.lifetime));
        let send = if room.width() < 400.0 { words.say(SEND) } else { whole };
        let (place, button_place) = room.split_left_right_at_x(room.right() - button_wide(set, send) - 8.0);
        let edge = if held { theme.composer_focus } else { theme.edge };
        ui.painter().rect(place, RADIUS_MD, theme.card, Theme::hairline(edge), StrokeKind::Inside);
        let lock = set.icon(icon::LOCK, 15.0, theme.subtle);
        ui.painter().galley(place.left_center() + vec2(11.0, -lock.size().y / 2.0), lock, theme.subtle);
        let hint = asked.placeholder.as_deref().unwrap_or(words.say(PASTE));
        let inside = place.with_min_x(place.left() + 26.0);
        let edit = TextEdit::singleline(&mut *self.value)
            .id(id)
            .password(true)
            .font(Theme::text(Face::Mono, TEXT_BODY, theme.foreground).font_id)
            .text_color(theme.foreground)
            .hint_text(RichText::new(hint).color(theme.suggestion).font(egui::FontId::proportional(TEXT_BODY)))
            .frame(Frame::NONE.inner_margin(Margin::symmetric(8, 8)))
            .desired_width(inside.width())
            .min_size(inside.size())
            .align(egui::Align2::LEFT_CENTER);
        let written = ui.place(inside, edit);
        let name = words.fill(VALUE_OF, &asked.name);
        written.widget_info(|| WidgetInfo { role: Role::PasswordInput, ..named(&name, "") });
        if written.changed() {
            self.refused = None;
        }
        // Cut off, it would wait for a link that may not be this one.
        let ready = !self.sent && view.store.connected && (1..=LARGEST).contains(&self.value.len());
        let rest = UiBuilder::new().max_rect(button_place).id_salt("send");
        let pressed = ui.scope_builder(if ready { rest } else { rest.disabled() }, |ui| {
            let place = button_place.with_min_x(button_place.left() + 8.0);
            let pressed = button(ui, set, place, ("secret", send), Look::Primary);
            let id = ui.scope_id().with(("button", "secret", send));
            ui.ctx().accesskit_node_builder(id, |node| node.set_label(whole));
            pressed
        });
        if ready && (pressed.inner || entered) {
            orders.push(answer(asked, false));
        }
    }
}

fn answer(asked: &SecretRequest, declined: bool) -> Order {
    Order::Secret(Wish::Answer { thread: asked.thread_id, card: asked.id.clone(), declined })
}
