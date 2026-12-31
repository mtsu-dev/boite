//! What stands one under another in a conversation. The room between two things is given here and nowhere else: nothing
//! that is laid out keeps any around itself.

use crate::sheet::Sheet;
use egui::{Vec2, vec2};

/// What something is, for the room around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// What was asked: by the person, or by another conversation.
    Prompt,
    /// What the agent said or made.
    Answer,
    /// What it did, on a line.
    Step,
    /// What there is to know of a turn and to do with it, at its end.
    Foot,
    /// What happened to the conversation, on a line across it.
    Event,
    /// What has a ground of its own among them: a team, a question, an error.
    Card,
    /// What a turn says first. Who answers shows in the room over it, under the pointer.
    Named,
}

impl Kind {
    /// The room between this and what stands under it: the less they belong together, the more there is.
    pub const fn over(self, under: Self) -> f32 {
        match (self, under) {
            (Self::Step, Self::Step) => 4.0,
            (Self::Event, Self::Event) => 8.0,
            // The tools of a prompt show under it.
            (Self::Prompt, Self::Prompt | Self::Event) => 28.0,
            (Self::Event, Self::Prompt) => 20.0,
            (Self::Prompt | Self::Event, _) | (_, Self::Named) => 32.0,
            (Self::Step, Self::Answer) | (Self::Answer, Self::Step) => 8.0,
            (_, Self::Event) => 20.0,
            (_, Self::Foot) => 14.0,
            // Another turn begins.
            (_, Self::Prompt) => 36.0,
            (Self::Foot, _) => 28.0,
            (Self::Card, Self::Card) => 12.0,
            _ => 16.0,
        }
    }
}

/// How high things are that stand one under another, and what the first and the last of them are.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    pub tall: f32,
    pub ends: Option<(Kind, Kind)>,
}

impl Column {
    /// One thing alone. There is none without a height.
    pub fn of(kind: Kind, tall: f32) -> Self {
        Self { tall, ends: (tall > 0.0).then_some((kind, kind)) }
    }

    /// Where something of this kind begins under what is there.
    pub fn next(&self, kind: Kind) -> f32 {
        self.tall + self.ends.map_or(0.0, |(_, last)| last.over(kind))
    }

    /// Puts others under what is there. Says where they begin.
    pub fn put(&mut self, other: Self) -> f32 {
        let Some((first, last)) = other.ends else { return self.tall };
        let top = self.next(first);
        *self = Self { tall: top + other.tall, ends: Some((self.ends.map_or(first, |(first, _)| first), last)) };
        top
    }
}

/// The same, with what they look like.
#[derive(Default)]
pub struct Stack {
    pub sheet: Sheet,
    ends: Option<(Kind, Kind)>,
}

impl Stack {
    pub fn of(kind: Kind, sheet: Sheet) -> Self {
        Self { ends: Column::of(kind, sheet.size.y).ends, sheet }
    }

    pub const fn column(&self) -> Column {
        Column { tall: self.sheet.size.y, ends: self.ends }
    }

    pub const fn is_empty(&self) -> bool {
        self.ends.is_none()
    }

    /// Puts something under what is there, as high as this. Nothing is put for what has no height.
    pub fn add(&mut self, kind: Kind, tall: f32, put: impl FnOnce(&mut Sheet, f32)) {
        if tall > 0.0 {
            let mut column = self.column();
            let top = column.put(Column::of(kind, tall));
            put(&mut self.sheet, top);
            (self.sheet.size.y, self.ends) = (column.tall, column.ends);
        }
    }

    pub fn put(&mut self, kind: Kind, sheet: &Sheet) {
        self.add(kind, sheet.size.y, |all, top| all.place(sheet, vec2(0.0, top)));
    }

    /// Puts more in it, or in the room around it, which makes it no higher.
    pub fn within(&mut self, put: impl FnOnce(&mut Sheet)) {
        let size = self.sheet.size;
        put(&mut self.sheet);
        self.sheet.size = size;
    }

    /// Who says it is told in the room over it.
    pub fn named(&mut self) {
        self.ends = self.ends.map(|(_, last)| (Kind::Named, last));
    }

    /// Puts this at its top, which takes so much.
    pub fn headed(self, head: &Sheet, tall: f32) -> Self {
        let mut sheet = Sheet::default();
        sheet.place(&self.sheet, vec2(0.0, tall));
        sheet.place(head, Vec2::ZERO);
        sheet.size.y = tall + self.sheet.size.y;
        Self { sheet, ends: self.ends }
    }

    /// Puts all of another under what is there. Says where it begins.
    pub fn under(&mut self, other: &Self) -> f32 {
        let mut column = self.column();
        let top = column.put(other.column());
        if !other.is_empty() {
            self.sheet.place(&other.sheet, vec2(0.0, top));
        }
        (self.sheet.size.y, self.ends) = (column.tall, column.ends);
        top
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Kind::{Answer, Card, Event, Foot, Named, Prompt, Step};

    #[test]
    fn what_belongs_together_stands_closer() {
        let all = [Prompt, Answer, Step, Foot, Event, Card, Named];
        let turns = Answer.over(Prompt).min(Foot.over(Prompt));
        for over in all {
            for under in all {
                let room = over.over(under);
                assert!((4.0..=36.0).contains(&room), "{room} from {over:?} to {under:?}");
                assert!(under == Prompt || room < turns, "{over:?} to {under:?} parts more than two turns do");
            }
            assert!(over.over(Named) > crate::said::NAME, "the name over an answer is on what is {over:?}");
        }
        assert!(Step.over(Step) < Step.over(Answer) && Step.over(Answer) < Answer.over(Foot));
        assert!(Answer.over(Foot) < Answer.over(Card) && Answer.over(Card) < Foot.over(Card));
    }

    #[test]
    fn a_stack_is_as_high_as_what_is_in_it_and_the_room_between() {
        let of = |tall| {
            let mut sheet = Sheet::default();
            sheet.size.y = tall;
            sheet
        };
        let mut stack = Stack::default();
        stack.put(Prompt, &of(0.0));
        assert!(stack.is_empty() && stack.sheet.size.y == 0.0, "nothing has no room around it");
        stack.put(Prompt, &of(50.0));
        stack.put(Answer, &of(100.0));
        let mut other = Stack::of(Foot, of(20.0));
        assert_eq!(stack.under(&other), 50.0 + Prompt.over(Answer) + 100.0 + Answer.over(Foot));
        let column = stack.column();
        assert_eq!((column.tall, column.ends), (170.0 + Prompt.over(Answer) + Answer.over(Foot), Some((Prompt, Foot))));
        assert_eq!(stack.under(&Stack::default()), column.tall);
        assert_eq!(stack.column(), column, "nothing comes under it");
        other.within(|sheet| sheet.size.y = 900.0);
        assert_eq!(other.column().tall, 20.0);
    }
}
