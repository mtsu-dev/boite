//! What contacts ask on every machine, in Activity beside what the conversations ask: read whole and answered there.
//! The same ask that came several times is one, and one answer settles all of them.

use super::{Hand, asks, hand, mail, request, with};
use crate::{
    app::{Machines, Order, Seat, Shown, View},
    form::Form,
    texts::Text,
};
use api::{
    Time,
    contacts::{HeldLetter, Request},
};
use egui::Context;
use std::mem;

const COPIES: Text = Text("Sent {count} times: {list}", "Envoyée {count} fois\u{a0}: {list}");
const FROM: Text = Text("{thread} in {project}", "{thread} dans {project}");

#[derive(Clone, Copy)]
enum What<'a> {
    Asks(&'a Request),
    Writes(&'a HeldLetter),
}

/// The machine that it came to, and what it is.
type One<'a> = (Seat, What<'a>);

impl<'a> What<'a> {
    const fn asked(self) -> Option<&'a Request> {
        if let Self::Asks(asked) = self { Some(asked) } else { None }
    }

    const fn written(self) -> Option<&'a HeldLetter> {
        if let Self::Writes(letter) = self { Some(letter) } else { None }
    }

    const fn at(&self) -> Time {
        match self {
            Self::Asks(asked) => asked.created_at,
            Self::Writes(letter) => letter.created_at,
        }
    }

    /// Who says it, to which conversation, and what. A letter is for one conversation, where that is.
    fn same(&self, seat: Seat) -> (&str, Option<(Seat, api::ThreadId)>, &str) {
        match self {
            Self::Asks(asked) => (&asked.core_id, None, asked.text.trim()),
            Self::Writes(letter) => (&letter.core_id, Some((seat, letter.thread_id)), letter.text.trim()),
        }
    }
}

/// Each ask with those that say the same, the oldest first. The newest of them is the one that is answered.
fn all(machines: Machines<'_>) -> Vec<Vec<One<'_>>> {
    let of = |(seat, store)| {
        let all = asks(store, None).map(What::Asks).chain(mail(store, None).map(What::Writes));
        all.map(move |what| (seat, what))
    };
    // What a machine that is away asked last may be settled by now.
    let there = machines.all().into_iter().filter(|(seat, store)| store.connected || *seat == machines.front);
    let mut waits: Vec<One> = there.flat_map(of).collect();
    waits.sort_by_key(|(_, what)| what.at());
    let mut all: Vec<Vec<One>> = Vec::new();
    for (seat, what) in waits {
        let is_same = |(other, first): &One| {
            mem::discriminant(first) == mem::discriminant(&what) && first.same(*other) == what.same(seat)
        };
        match all.iter_mut().find(|same| is_same(&same[0])) {
            Some(same) => same.push((seat, what)),
            None => all.push(vec![(seat, what)]),
        }
    }
    all
}

/// How many wait for the person, on all of the machines.
pub fn count(machines: Machines) -> usize {
    all(machines).len()
}

/// Something that waits for the person, to be told of over the page.
pub struct Waits {
    seat: Seat,
    id: String,
    core: String,
    pub title: String,
    pub text: String,
}

impl Waits {
    /// Goes to who asks, on the machine that was asked.
    pub fn opens(self) -> Order {
        Order::People(super::Wish::Review(self.id, self.core)).on(self.seat)
    }

    pub fn told(self) -> Order {
        Order::People(super::Wish::Told(self.id))
    }
}

/// The first of those that nobody was told of.
pub fn news(view: &View) -> Option<Waits> {
    let (words, machines) = (view.set.words, view.machines);
    let all = all(machines);
    if view.shown == Shown::Activity || all.is_empty() {
        return None;
    }
    let seen = view.set.ctx.data(|data| data.get_temp::<Hand>(hand())).unwrap_or_default();
    all.iter().filter_map(|same| same.last()).find_map(|&(seat, one)| {
        let (id, core, title, text) = match one {
            What::Asks(asked) => (&asked.id, &asked.core_id, request::who(words, asked), &asked.text),
            What::Writes(letter) => (&letter.id, &letter.core_id, mail::who(words, letter), &letter.text),
        };
        let is_there = view.shown == Shown::People && seat == machines.front && seen.who.as_ref() == Some(core);
        let title = if machines.tells(seat) { format!("{title} · {}", machines.name(seat)) } else { title };
        let waits = || Waits { seat, id: id.clone(), core: core.clone(), title, text: text.clone() };
        (!is_there && !seen.told.contains(id)).then(waits)
    })
}

/// The person saw that something waits: it is told once.
pub fn told(ctx: &Context, id: String) {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Hand>(hand()).told.insert(id));
}

/// Gives up the refusals that a person began to write. Says whether there was one.
pub fn folds(ctx: &Context) -> bool {
    ctx.data_mut(|data| data.get_temp_mut_or_default::<Hand>(hand()).asks.folds())
}

pub fn show(form: &mut Form) {
    let ctx = form.ui.ctx().clone();
    with(&ctx, |hand| {
        mem::swap(form.written, &mut hand.asked);
        for same in all(form.view.machines) {
            let Some(&(seat, last)) = same.last() else { continue };
            form.card("", |form| {
                form.on(seat, |form| match last {
                    What::Asks(asked) => {
                        let same: Vec<_> = same.iter().filter_map(|(seat, one)| Some((*seat, one.asked()?))).collect();
                        let before = same.split_last().map_or(&[][..], |(_, before)| before);
                        request::show(form, asked, before, &mut hand.asks);
                        if !before.is_empty() {
                            copies(form, &same);
                        }
                    }
                    What::Writes(letter) => {
                        let same: Vec<_> = same.iter().filter_map(|(_, one)| Some(&*one.written()?.id)).collect();
                        mail::show(form, letter, &same, &mut hand.asks);
                    }
                });
            });
        }
        mem::swap(form.written, &mut hand.asked);
    });
}

/// When each of them came and to which machine, and from which conversation once it is unfolded.
fn copies(form: &mut Form, same: request::Same) {
    let (words, machines) = (form.view.set.words, form.view.machines);
    let came = |(seat, one): &(Seat, &Request)| {
        let ago = words.ago(one.created_at);
        if machines.is_several() { format!("{} · {ago}", machines.name(*seat)) } else { ago }
    };
    let list = same.iter().map(came).collect::<Vec<_>>().join(", ");
    let count = same.len().to_string();
    let key = format!("copies of {}", same[0].1.id);
    if form.unfold_as(&key, &words.blanks(COPIES, &[("count", &count), ("list", &list)])) {
        for copy in same {
            let from = &copy.1.from;
            let said = from.project.as_deref().map_or_else(
                || from.title.clone(),
                |project| words.blanks(FROM, &[("thread", &from.title), ("project", project)]),
            );
            form.remark(&format!("{said} · {}", came(copy)), form.view.set.theme.muted);
        }
    }
}
