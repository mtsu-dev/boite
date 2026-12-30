//! The people whose Boite is linked to this one: what the two write to each other, what their agents ask, and what each
//! lets the other reach. Another person's agent is not the person here: what it asks waits for their yes, and what it
//! writes is only text.

mod accept;
mod bubble;
mod chat;
mod heard;
mod hub;
mod inbox;
mod invite;
mod join;
mod links;
mod listed;
mod mail;
mod operator;
mod over;
mod person;
mod request;
mod rows;
mod shares;
mod side;
mod tailscale;
mod write;

pub use heard::{Heard, Key, People, Which, Wish};
pub use inbox::{count as waits, folds, news, show as inbox, told};
pub use listed::{Listed, TALL, above, line, tend as shares, under};
pub use over::show as over;
pub use shares::tend;

use crate::{
    activity::news::is_release,
    app::{Order, Reached, Shown, View},
    facts::Mark,
    foot,
    form::{Form, WIDE, Written, page},
    store::{News, Store},
    texts::Text,
    theme::{Theme, icon},
    words::Words,
};
use api::{
    Empty, ProjectId,
    contacts::{Contact, Get, HeldLetter, Request},
    mochis::{Builtin, Ensure, EnsureParams},
};
use egui::{Context, Id, Pos2, Rect, Ui};
use std::{
    collections::{BTreeSet, HashMap, HashSet},
    mem,
};

pub const CONTACTS: Text = Text("Contacts", "Contacts");
pub const UNREAD: Text = Text("{} unread", "{} non lus");
const WAITING: Text = Text("{} waiting", "{} en attente");

/// The page is as wide as this to have the people beside the one that is open.
const TWO: f32 = 720.0;
const PEOPLE: f32 = 248.0;
/// How wide they are beside the conversations.
pub const BESIDE: f32 = 240.0;

/// What a person has open on the page, and what they began to write there. It stays while they are elsewhere.
#[derive(Clone, Default)]
struct Hand {
    who: Option<String>,
    topic: Option<String>,
    /// It was seen since it was picked: what waits there opened by itself, once.
    met: bool,
    side: Option<side::Side>,
    drafts: HashMap<Key, chat::Draft>,
    guide: invite::Guide,
    asks: request::Asks,
    /// The field of the name is wanted, after a press on the name.
    renames: bool,
    /// The last message that was said to be read, and how many times the conversation was read then.
    read: Option<(Key, i64, u64)>,
    written: Written,
    /// The same of what is written in Activity.
    asked: Written,
    /// What the person was told of, by its id.
    told: HashSet<String>,
    /// The mochi that answers for the person was asked to be there.
    has_bot: bool,
    /// What is open over the window, and what is written there.
    over: over::Held,
    shared: Written,
    /// The projects under which this frame shows what they are linked with.
    linked: BTreeSet<ProjectId>,
    /// How many times the core had come: what was on its way before then has no answer.
    came: u64,
}

fn hand() -> Id {
    Id::unique("people")
}

/// Whether the person turned them on, in a build that has them.
pub fn is_on(store: &Store) -> bool {
    let is_release = store.info.as_ref().is_none_or(|core| is_release(&core.version));
    !is_release && store.settings.get("contacts").is_some_and(|on| on == true)
}

/// Asks for all of them.
pub fn ask(link: &crate::link::Link) {
    let asked = Mark::next();
    link.try_ask::<Get>(Empty {}, move |state| {
        News::People(Heard::State(asked, state.map(Box::new).map_err(|problem| problem.message)))
    });
}

impl Words {
    /// A text with several blanks, each by its name.
    pub fn blanks(&self, text: Text, with: &[(&str, &str)]) -> String {
        let (mut said, mut rest) = (String::new(), self.say(text));
        while let Some((before, after)) = rest.split_once('{') {
            said += before;
            let Some((name, after)) = after.split_once('}') else { break };
            said += with.iter().find(|(known, _)| *known == name).map_or("", |(_, value)| value);
            rest = after;
        }
        said + rest
    }
}

/// What waits for the person on a machine: the asks of one, or of all of them, the oldest first.
fn asks<'a>(store: &'a Store, core: Option<&'a str>) -> impl Iterator<Item = &'a Request> {
    let all = store.people.state.iter().filter(|_| is_on(store)).flat_map(|state| &state.requests);
    all.filter(move |asked| request::waits(asked) && core.is_none_or(|core| asked.core_id == core))
}

fn mail<'a>(store: &'a Store, core: Option<&'a str>) -> impl Iterator<Item = &'a HeldLetter> {
    let all = store.people.state.iter().filter(|_| is_on(store)).flat_map(|state| &state.mail);
    all.filter(move |letter| core.is_none_or(|core| letter.core_id == core))
}

/// How many messages of theirs nobody read, on the machine in front and on those that answer.
pub fn unread(view: &View) -> u32 {
    let all = view.machines;
    let there =
        rows::lines(all).into_iter().filter(|line| line.seat == all.front || all.reached(line.seat) == Reached::Ready);
    there.filter_map(|line| Some(line.contact.latest.as_ref()?.unread)).sum()
}

/// The way in at the foot of the list, with how many messages nobody read. Gives where what follows begins.
pub fn entry(ui: &Ui, view: &View, at: Pos2, orders: &mut Vec<Order>) -> f32 {
    if !is_on(view.store) {
        return at.x;
    }
    let (set, here, unread) = (view.set, view.shown == Shown::People, unread(view));
    let told = (unread > 0).then(|| set.words.fill(UNREAD, unread));
    let (id, own) = (Id::unique("people entry"), (set.words.say(CONTACTS), told.as_deref(), None));
    let pressed = foot::counted(ui, set, (id, here), at, (icon::CREW, unread as usize, set.theme.muted), own);
    if pressed.clicked() {
        orders.push(if here { Order::Back } else { Order::Show(Shown::People) });
    }
    pressed.rect.right() + 2.0
}

/// Goes to one of them, and there to what it asks when something waits.
pub fn go(ctx: &Context, core: Option<String>) {
    ctx.data_mut(|data| {
        let hand = data.get_temp_mut_or_default::<Hand>(hand());
        hand.meet(core);
    });
}

/// Steps back inside the page. Says whether there was somewhere to go back to.
pub fn back(ctx: &Context) -> bool {
    ctx.data_mut(|data| {
        let hand = data.get_temp_mut_or_default::<Hand>(hand());
        hand.asks.folds() || hand.side.take().is_some() || hand.who.take().is_some()
    })
}

impl Hand {
    fn meet(&mut self, core: Option<String>) {
        if self.who != core {
            (self.who, self.topic, self.side, self.met) = (core, None, None, false);
        }
    }

    /// Leaves one that was removed, here or from another device. One that was joined a moment ago is not in the list
    /// yet, and opens as it comes.
    fn leaves(&mut self, is_known: impl Fn(&str) -> bool) {
        if self.met && self.who.as_deref().is_some_and(|who| !is_known(who)) {
            self.meet(None);
        }
    }

    /// What was asked of a core that went away has no answer.
    fn fresh(&mut self, store: &Store) {
        if mem::replace(&mut self.came, store.people.came) != store.people.came {
            (self.guide, self.has_bot) = (invite::Guide::default(), false);
            self.over.asks_again();
        }
    }

    /// What the two write to each other, or the conversations of agents that is picked.
    fn key(&self, contact: &Contact) -> Key {
        Key { core: contact.core_id.clone(), topic: self.topic.clone() }
    }
}

/// Takes what the person has in hand for as long as it is drawn.
fn with(ctx: &Context, draw: impl FnOnce(&mut Hand)) {
    let mut held = ctx.data_mut(|data| data.remove_temp::<Hand>(hand())).unwrap_or_default();
    draw(&mut held);
    ctx.data_mut(|data| data.insert_temp(hand(), held));
}

pub fn show(ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
    // A window that opens here has not heard yet whether they are on.
    if !view.store.has_settings() {
        return;
    }
    if !is_on(view.store) {
        // They were turned off since the person was here.
        return orders.extend(view.next().map(Order::Show));
    }
    let ctx = ui.ctx().clone();
    with(&ctx, |held| {
        let mut written = mem::take(&mut held.written);
        let people = &view.store.people;
        held.fresh(view.store);
        // It is made the first time that somebody opens the page. Made or refused, it is asked for once.
        if people.state.as_ref().is_some_and(|state| state.bot.is_none()) && !mem::replace(&mut held.has_bot, true) {
            let bot = EnsureParams { kind: Builtin::Contacts, name: None, selection: None };
            orders.push(Order::learn::<Ensure>(bot));
        }
        if people.state.is_some() {
            held.leaves(|who| people.contact(who).is_some());
        }
        let has = !rows::lines(view.machines).is_empty();
        let two = has && place.width() > TWO;
        let (left, right) = if two { place.split_left_right_at_x(place.left() + PEOPLE) } else { (place, place) };
        if two {
            page(ui, *view, (left, f32::INFINITY, "people"), (&mut written, orders), |form| rows::show(form, held));
            ui.painter().vline(right.left(), place.shrink(1.0).y_range(), Theme::hairline(view.set.theme.border));
        }
        match held.who.clone().and_then(|who| people.contact(&who)) {
            Some(contact) => person::show(ui, view, (right, two), (&mut written, orders), (held, contact)),
            None => {
                left_talk(view, orders);
                page(ui, *view, (right, WIDE, "contacts"), (&mut written, orders), |form| hub::show(form, held, !two));
            }
        }
        held.written = written;
        let linked = mem::take(&mut held.linked);
        if linked != people.shares.page {
            orders.push(Order::People(Wish::Page(linked)));
        }
    });
}

/// Whether they stand beside a page as wide as this: on their own page they are there already, and that of the incidents
/// is as wide as it can be.
pub fn is_beside(view: &View, wide: f32) -> bool {
    let is_elsewhere = !matches!(view.shown, Shown::People | Shown::Incidents | Shown::Settings(_));
    is_elsewhere && view.store.people.beside && is_on(view.store) && wide > TWO + BESIDE
}

/// The people at the right edge of the window. A press on one goes to them.
pub fn beside(ui: &mut Ui, view: &View, place: Rect, orders: &mut Vec<Order>) {
    let ctx = ui.ctx().clone();
    with(&ctx, |held| {
        let mut written = mem::take(&mut held.written);
        page(ui, *view, (place, f32::INFINITY, "people beside"), (&mut written, orders), |form| rows::show(form, held));
        held.written = written;
    });
}

/// Nobody reads the conversation that was open.
fn left_talk(view: &View, orders: &mut Vec<Order>) {
    if view.store.people.talk.is_some() {
        orders.push(Order::People(Wish::Opens(None)));
    }
}

/// Whether a press is the yes to what somebody else asks. The second half of a double click is none, nor is a press on
/// what came under the pointer a moment ago: it was meant for what stood there.
fn says_yes(form: &Form, of: &str, pressed: &egui::Response) -> bool {
    const STILL: f64 = 0.35;
    let id = Id::unique(("stands", of));
    let (now, pass) = (form.ui.input(|input| input.time), form.ui.ctx().cumulative_pass_nr());
    let at = pressed.rect.min;
    let since = form.ui.data_mut(|data| {
        let held = data.get_temp_mut_or(id, (at, now, pass));
        if held.0 != at || held.2 + 1 < pass {
            (held.0, held.1) = (at, now);
        }
        held.2 = pass;
        held.1
    });
    pressed.clicked() && !pressed.double_clicked() && !pressed.triple_clicked() && now - since > STILL
}

#[test]
fn one_who_was_just_joined_is_waited_for_and_one_who_was_removed_is_left() {
    let mut hand = Hand::default();
    hand.meet(Some("bob".into()));
    hand.leaves(|_| false);
    assert_eq!(hand.who.as_deref(), Some("bob"), "the list does not have him yet");
    hand.met = true;
    hand.leaves(|_| true);
    assert_eq!(hand.who.as_deref(), Some("bob"));
    hand.leaves(|_| false);
    assert_eq!(hand.who, None, "he was there, and was removed");
}
