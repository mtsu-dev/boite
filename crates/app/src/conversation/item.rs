//! What an item of the conversation is made of, one under another: what leads to a message, the message, and the wave of
//! the turn that ends with it. After the last one stands what is on its way, and under the wave what waits for the person.

use super::{BOTTOM, Shown, Timeline, marks::Spots};
use crate::{
    agents,
    app::Order,
    motion::{Arrival, arrive},
    said::{self, Column, Kind, Stack, TOP},
    sheet::Sheet,
    store::Conversation,
    strip::Stage,
    theme::FRAME_GAP,
};
use api::MessageId;
use egui::{Id, Pos2, Ui, vec2};
use std::collections::HashSet;

/// Where what an item is made of begins, from its top, and how high all of it is.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Tops {
    pub lead: f32,
    /// The message, or what is on its way.
    pub said: f32,
    pub wave: f32,
    /// What waits for the person.
    pub waits: f32,
    pub all: Column,
}

#[derive(Default)]
pub(super) struct Laid {
    known: Known,
    /// Up to what stands under it.
    pub height: f32,
    pub tops: Tops,
    pub lead: Stack,
    /// Gone once it is far from the screen: the height stays.
    pub said: Option<Stack>,
    /// Where the words that are looked for are in it.
    pub spots: Spots,
    /// What goes with the wave of its turn, when that stands under it.
    tools: Option<Sheet>,
    pub parts: said::Laid,
}

/// What a message was laid out from: itself, what its turn did, how its team is, whether it is the last one, how it
/// shows, whether nobody read from there on, and whether the wave of its turn is whole.
type Known = (u64, u64, u64, bool, u64, bool, Option<bool>);

/// The middle of the first line of a wave, and that of its second when it has one.
type Lines = (f32, Option<f32>);

impl Laid {
    /// It is laid out again, but for what no change of this kind makes another.
    pub(super) fn renew(&mut self) {
        self.known = Known::default();
    }
}

impl Timeline {
    /// How far it is from an item to the next one.
    pub(super) fn height(&mut self, shown: &Shown, item: usize) -> f32 {
        let (all, messages) = (self.stand(shown, item).all, &shown.scene.open.messages);
        let Some(message) = messages.get(item) else { return all.tall + BOTTOM + self.room.tall };
        let mut height = all.tall;
        if let Some((_, last)) = all.ends {
            let mut next = (item + 1..=messages.len()).filter(|item| shown.has(*item));
            let next = next.find_map(|item| Some(self.stand(shown, item).all.ends?.0));
            height += next.map_or(0.0, |next| last.over(next));
        }
        self.laid.entry(message.head.id).or_default().height = height;
        height
    }

    /// Lays an item out, unless it is, and puts what it is made of one under another.
    fn stand(&mut self, shown: &Shown, item: usize) -> Tops {
        let scene = &shown.scene;
        let (wave, lines) = self.wave_of(shown, item);
        let mut all = Column { tall: if item == 0 { TOP } else { 0.0 }, ends: None };
        let Some(message) = scene.open.messages.get(item) else {
            let [goes, waits] = &shown.tail;
            let said = all.put(goes.column());
            let (wave, waits) = (all.put(wave), all.put(waits.column()));
            self.end = Tops { lead: said, said, wave, waits, all };
            return self.end;
        };
        let id = message.head.id;
        let laid = self.laid.entry(id).or_default();
        let of_turn = scene.open.messages.iter().filter(|other| other.head.turn_id == message.head.turn_id);
        let done = of_turn.map(|message| message.done).max().unwrap_or_default();
        // Both are numbers of one series that only goes up: the higher one is another at each change of either.
        let looks = || scene.open.team.as_ref().map_or(0, |team| team.looks).max(scene.open.flows);
        let known = || looks() * 2 + u64::from(scene.store.connected);
        let team = if scene.cards.iter().any(|card| card.item == item) { known() } else { 0 };
        let last = item + 1 == scene.open.messages.len();
        let shows = scene.shapes.key(scene.open, item);
        let (unread, whole) = (scene.unread == Some(id), lines.map(|(_, below)| below.is_some()));
        let known = (message.revision, done, team, last, shows, unread, whole);
        let is_known = laid.known == known && laid.said.is_some();
        if !is_known {
            laid.lead = said::lead(scene, item);
            laid.said = Some(said::lay(scene, item, scene.shapes.shape(item), &mut laid.parts));
            (laid.known, laid.spots) = (known, Spots::default());
        }
        let lead = all.put(laid.lead.column());
        let said = all.put(laid.said.as_ref().map(Stack::column).unwrap_or_default());
        let wave = all.put(wave);
        if !is_known {
            laid.tools = lines.map(|lines| said::tools(scene, message, wave - said, lines));
            laid.height = all.tall;
        }
        laid.tops = Tops { lead, said, wave, waits: all.tall, all };
        laid.tops
    }

    /// The wave of a turn, and its lines.
    fn wave_of(&mut self, shown: &Shown, item: usize) -> (Column, Option<Lines>) {
        let Some(turn) = shown.turn(item) else { return <_>::default() };
        let scene = &shown.scene;
        let strip = self.strips.entry(turn.id).or_default();
        strip.read(scene.set, &turn);
        let wave = Column::of(Kind::Foot, strip.height(scene.set, &turn, scene.width));
        (wave, scene.wave.then(|| strip.lines(&turn)))
    }

    pub(super) fn draw(&mut self, ui: &Ui, shown: &Shown, item: usize, at: Pos2, orders: &mut Vec<Order>) {
        let (scene, [goes, waits]) = (&shown.scene, &shown.tail);
        let id = scene.open.messages.get(item).map(|message| message.head.id);
        let laid = id.and_then(|id| Some((id, self.laid.get(&id)?)));
        let tops = laid.map_or(self.end, |(_, laid)| laid.tops);
        let from = |top| at + vec2(0.0, top);
        // What stands over something may have been there before it came: that stays.
        let comes = |since: Option<f64>, draw: &mut dyn FnMut()| match since {
            Some(since) => arrive((ui.ctx(), ui.layer_id()), Arrival::SAID, since, draw),
            None => draw(),
        };
        if let Some((id, laid)) = laid {
            laid.lead.sheet.draw(ui, Id::unique(id).with("lead"), from(tops.lead), orders);
            if let Some(Stack { sheet, .. }) = &laid.said {
                let since = self.came.iter().find(|(came, _)| *came == id).map(|(_, since)| *since);
                comes(since, &mut || {
                    sheet.draw(ui, Id::unique(id), from(tops.said), orders);
                    self.mark(ui, scene.set.theme, id, (sheet, &laid.spots), from(tops.said));
                });
            }
        } else {
            comes(self.goes, &mut || goes.sheet.draw(ui, ui.scope_id().with("goes"), from(tops.said), orders));
        }
        if let Some(turn) = shown.turn(item) {
            let strip = self.strips.entry(turn.id).or_default();
            let at = from(tops.wave);
            let stage = Stage { ui, set: scene.set, turn: &turn, at, width: scene.width };
            strip.show(&stage, orders);
            if let Some((id, tools)) = laid.and_then(|(id, laid)| Some((id, laid.tools.as_ref()?))) {
                tools.draw(ui, Id::unique(id).with("tools"), at, orders);
            }
        }
        if laid.is_none() {
            waits.sheet.draw(ui, ui.scope_id().with("tail"), from(tops.waits), orders);
        }
    }

    /// Hands over what a message that is out of sight says, for a copy that goes over it.
    pub(super) fn tell(&self, ui: &Ui, open: &Conversation, item: usize) {
        let laid =
            open.messages.get(item).and_then(|message| Some((message.head.id, self.laid.get(&message.head.id)?)));
        let Some((id, laid)) = laid else { return };
        let from = |top| Pos2::new(0.0, top);
        laid.lead.sheet.read(ui, Id::unique(id).with("lead"), from(laid.tops.lead));
        laid.said.iter().for_each(|said| said.sheet.read(ui, Id::unique(id), from(laid.tops.said)));
    }

    /// Where what an item is made of begins, once it is laid out.
    fn tops(&self, open: &Conversation, item: usize) -> Option<Tops> {
        let Some(message) = open.messages.get(item) else { return Some(self.end) };
        self.laid.get(&message.head.id).map(|laid| laid.tops)
    }

    /// How far what a person just opened of a turn goes on out of sight, as long as its wave stays in view.
    pub(super) fn hides(&mut self, shown: &Shown, seen: &[(usize, f32)], tall: f32) -> Option<f32> {
        let turn = self.opened.take()?;
        let is_its = |(item, _): &&(usize, f32)| shown.turn(*item).is_some_and(|known| known.id == turn);
        let (item, top) = *seen.iter().find(is_its)?;
        let from = top + self.tops(shown.scene.open, item)?.wave;
        let strip = self.strips.get(&turn)?.tall;
        Some((from + strip - tall).min(from - FRAME_GAP)).filter(|by| *by > 0.0)
    }

    /// Whether the head of each card of those at work is in view: what is over the box does not say it again.
    pub(super) fn sees(&self, shown: &Shown, seen: &[(usize, f32)], tall: f32) -> bool {
        let open = shown.scene.open;
        let mut cards = shown.scene.cards.iter().filter(|card| card.goes_on()).peekable();
        cards.peek().is_some()
            && cards.all(|card| {
                let top = seen.iter().find(|(item, _)| *item == card.item).map(|(_, top)| *top);
                let lead = open.messages.get(card.item).and_then(|message| self.laid.get(&message.head.id));
                // Over a message, the card ends what stands over it. After the last one, it begins it.
                let place = lead
                    .map_or(self.end.said, |laid| laid.tops.lead + (laid.lead.sheet.size.y - agents::HEAD).max(0.0));
                top.is_some_and(|top| top + place > 0.0 && top + place + agents::HEAD < tall)
            })
    }

    /// Keeps the sheets around the screen, for a small move to cost nothing.
    pub(super) fn forget(&mut self, open: &Conversation, seen: &[(usize, f32)]) {
        if self.laid.values().filter(|laid| laid.said.is_some()).count() < seen.len() + 24 {
            return;
        }
        // The room under the last one depends on the next one that has a height.
        let next = seen.last().map_or(0, |(last, _)| last + 1);
        let is_flat = |item: &usize| self.tops(open, *item).is_none_or(|tops| tops.all.ends.is_none());
        let flat = (next..open.messages.len()).take_while(is_flat).count();
        let near = seen.iter().map(|(item, _)| *item).chain(next..=next + flat);
        let near: HashSet<MessageId> = near.filter_map(|item| Some(open.messages.get(item)?.head.id)).collect();
        for (_, laid) in self.laid.iter_mut().filter(|(id, _)| !near.contains(id)) {
            (laid.said, laid.spots, laid.tools) = <_>::default();
            laid.parts.forget();
        }
        let turns: HashSet<_> =
            seen.iter().filter_map(|(item, _)| Some(open.messages.get(*item)?.head.turn_id)).collect();
        self.strips.iter_mut().filter(|(id, _)| !turns.contains(id)).for_each(|(_, strip)| strip.forget());
    }
}
