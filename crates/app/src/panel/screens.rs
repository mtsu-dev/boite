//! The screen that the agent of this conversation has a program on, a game most often, live. A person watches it, and
//! takes its mouse and its keyboard. A play is short and the next one is another screen: the surface goes from one to
//! the next by itself, and keeps the last picture between two.

mod hand;
mod keys;
mod view;

pub use hand::is_on_screen;
pub use keys::Keys;

use super::{Asks, Brought, Pane, Surface, Wish};
use crate::{
    app::{Order, View},
    link::Again,
    pictures,
};
use api::{
    ThreadId,
    mobiles::After,
    screens::{
        Act, Changed, Film, HandParams, Input, InputParams, List, MOST, Playing, Release, Screen, ScreenId,
        ScreenParams, Stream, StreamParams, Take, Taken,
    },
    threads::ThreadParams,
};
use client::Told;
use egui::{ColorImage, TextureHandle, Ui, Vec2, vec2};
use hand::Hand;
use std::{collections::HashMap, time::Duration};

/// The largest picture that is read.
const LARGEST: u32 = 4096;
/// The core itself waits for a picture. This long after one that did not come it is asked again.
const AGAIN: Duration = Duration::from_secs(2);
const BREATH: Duration = Duration::from_millis(50);
/// How many calls may be on their way: a slow link holds no key back, and is not filled with moves.
const FLYING: usize = 4;
/// What the surface is told once there is something to ask the core.
const DO: &str = "//do";

/// The conversations whose agent had a program on a screen since the window opened, and the programs they have now.
#[derive(Default)]
pub struct Played(HashMap<ThreadId, (Vec<ScreenId>, bool)>);

impl Played {
    /// Whether their panel has a place for it.
    pub fn has(&self, thread: ThreadId) -> bool {
        self.0.contains_key(&thread)
    }

    /// What is there as a person opens a conversation: none of it takes the front.
    pub fn finds(&mut self, thread: ThreadId, screens: &[Screen]) {
        if !screens.is_empty() {
            self.0.entry(thread).or_insert_with(|| (ids(screens), false));
        }
    }

    /// What this event brings to the front, if it brings a screen there.
    pub fn brings(&mut self, told: &Told) -> Option<Brought> {
        let changed = told.read::<Changed>().ok()?;
        self.hears(&changed).then_some(Brought { thread: changed.thread_id, surface: Surface::Screen, at: None })
    }

    /// Whether the panel goes to a program that just began. Only the first one of a conversation has it do so: a play
    /// lasts a minute and the next one follows, so what the person left or closed since stays as they left it.
    fn hears(&mut self, changed: &Changed) -> bool {
        if changed.screens.is_empty() && !self.has(changed.thread_id) {
            return false;
        }
        let (known, came) = self.0.entry(changed.thread_id).or_default();
        let before = std::mem::replace(known, ids(&changed.screens));
        !*came && known.iter().any(|id| !before.contains(id)) && !std::mem::replace(came, true)
    }
}

fn ids(screens: &[Screen]) -> Vec<ScreenId> {
    screens.iter().map(|one| one.id.clone()).collect()
}

#[derive(Default)]
pub struct Screens {
    /// Those of the conversation, the oldest first.
    there: Option<Result<Vec<Screen>, String>>,
    /// The one in view, unless it is the newest.
    picked: Option<ScreenId>,
    /// Another number each time the pictures begin anew.
    run: u64,
    /// The next one, which was asked for, and how long it waits before.
    asked: Option<Again>,
    wait: Duration,
    /// The last picture, which stays once its program is over.
    last: Option<Last>,
    came: Option<ColorImage>,
    shown: Option<TextureHandle>,
    /// It is from before the core was away, and the core has not answered since.
    stale: bool,
    /// Why there is no picture of now.
    failed: Option<String>,
    /// Why the last thing was not done.
    problem: Option<String>,
    turn: Option<Turn>,
    /// The last hand that this window had: the core may name it a moment longer than the window has it.
    had: Option<String>,
    takes: bool,
    /// The keyboard goes to the screen in the next frame.
    lands: bool,
    hand: Hand,
    text: String,
    deeds: Vec<Deed>,
}

struct Last {
    of: ScreenId,
    title: String,
    /// In pixels of the screen.
    size: Vec2,
    after: After,
}

/// The mouse and the keyboard while the person has them. They go back once it is let go of, whatever the reason: the tab
/// was closed or is behind another, or nobody sees the window.
struct Turn {
    with: HandParams,
    gives: Box<dyn Fn(HandParams) + Send>,
    waiting: Vec<Act>,
    flying: usize,
}

impl Drop for Turn {
    fn drop(&mut self) {
        (self.gives)(self.with.clone());
    }
}

/// What a person asks of the surface.
enum Deed {
    Look(ScreenId),
    Take,
    Give,
    Next,
    Did(Vec<Act>),
}

impl Screens {
    fn does(&mut self, deed: Deed, orders: &mut Vec<Order>) {
        self.deeds.push(deed);
        orders.push(Order::Panel(Wish::Flip(DO.into())));
    }

    fn all(&self) -> &[Screen] {
        if let Some(Ok(there)) = &self.there { there } else { &[] }
    }

    fn watched(&self) -> Option<&Screen> {
        let all = self.all();
        all.iter().find(|one| Some(&one.id) == self.picked.as_ref()).or_else(|| all.last())
    }

    /// Whether its picture is that of now.
    fn is_live(&self) -> bool {
        let of = self.last.as_ref().map(|last| &last.of);
        !self.stale && self.failed.is_none() && self.watched().is_some_and(|one| Some(&one.id) == of)
    }

    /// Whether somebody else has its mouse and its keyboard.
    fn is_elsewhere(&self, one: &Screen) -> bool {
        one.hand.as_ref().is_some_and(|hand| Some(hand) != self.had.as_ref()) && self.turn.is_none() && !self.takes
    }

    fn put(&mut self, there: Result<Vec<Screen>, String>) {
        let (before, known) = (self.watched().map(|one| one.id.clone()), ids(self.all()));
        let all = there.as_deref().unwrap_or_default();
        let has = |turn: &Turn| {
            let hand = |one: &Screen| one.id == turn.with.screen_id && one.hand.as_ref() == Some(&turn.with.hand);
            all.iter().any(hand)
        };
        if self.turn.as_ref().is_some_and(|turn| !has(turn)) {
            self.give();
        }
        // The next program comes to the front, but never from under the hand of a person.
        if let Some(begun) = all.iter().rfind(|one| !known.contains(&one.id)).filter(|_| self.turn.is_none()) {
            self.picked = Some(begun.id.clone());
        }
        // Nobody saw the end of one that did not show any more.
        if there.is_ok()
            && self.failed.is_some()
            && self.last.take_if(|last| all.iter().all(|one| one.id != last.of)).is_some()
        {
            (self.came, self.shown) = (None, None);
        }
        self.there = Some(there);
        if before != self.watched().map(|one| one.id.clone()) {
            self.anew();
        }
    }

    fn anew(&mut self) {
        (self.asked, self.wait, self.run, self.takes) = (None, Duration::ZERO, self.run + 1, false);
        (self.failed, self.problem) = (None, None);
    }

    /// The person only watches from now on.
    fn give(&mut self) {
        (self.turn, self.takes, self.problem) = (None, false, None);
        (self.hand, self.text) = (Hand::default(), String::new());
    }

    /// A connection that is gone took the mouse and the keyboard with it, and nobody knows what goes on.
    fn cut(&mut self) {
        self.give();
        self.stale = true;
    }

    fn next(&mut self, asks: &Asks) {
        let Some(screen) = self.watched().filter(|_| self.asked.is_none()) else { return };
        let (screen_id, title) = (screen.id.clone(), screen.title.clone());
        // A picture that is not known to be of now comes again, even if it is the same.
        let last = self.last.as_ref().filter(|last| !self.stale && last.of == screen_id);
        let after = last.map(|last| last.after.clone());
        let params = StreamParams { thread_id: asks.thread, screen_id: screen_id.clone(), pictures: Some(true), after };
        let still = |film: &Film| {
            let goes_on = matches!(film.state, Playing::Starting | Playing::Live);
            (goes_on && film.chunks.is_empty()).then_some(BREATH)
        };
        let run = self.run;
        let then = asks.heard(move |pane: &mut Self, answer: Result<(Seen, ColorImage), Option<String>>, _| {
            if pane.run == run {
                pane.gets(answer, screen_id, title);
            }
        });
        self.asked = Some(asks.link.again::<Stream>((self.wait, params), still, move |answer| {
            then(answer.map_err(|problem| Some(problem.message)).and_then(seen))
        }));
    }

    fn gets(&mut self, answer: Result<(Seen, ColorImage), Option<String>>, of: ScreenId, title: String) {
        self.asked = None;
        match answer {
            Ok(((after, size), image)) => {
                (self.came, self.last) = (Some(image), Some(Last { of, title, size, after }));
                (self.failed, self.wait, self.stale) = (None, Duration::ZERO, false);
            }
            Err(why) => (self.failed, self.wait) = (why, AGAIN),
        }
    }

    fn act(&mut self, deed: Deed, asks: &Asks) {
        match deed {
            Deed::Look(id) => {
                self.give();
                self.picked = Some(id);
                self.anew();
            }
            Deed::Take => self.take(asks),
            Deed::Give => self.give(),
            Deed::Next => self.next(asks),
            Deed::Did(acts) => {
                let Some(turn) = &mut self.turn else { return };
                for act in acts {
                    // Of the moves that wait only the last one matters.
                    turn.waiting.pop_if(|last| matches!((last, &act), (Act::Move(_), Act::Move(_))));
                    turn.waiting.push(act);
                }
                self.send(asks);
            }
        }
    }

    fn take(&mut self, asks: &Asks) {
        let Some(screen_id) = self.watched().filter(|_| !self.takes && self.is_live()).map(|one| one.id.clone()) else {
            return;
        };
        (self.takes, self.problem) = (true, None);
        let (thread_id, run, gives) = (asks.thread, self.run, asks.link.teller::<Release>());
        let params = ScreenParams { thread_id, screen_id: screen_id.clone() };
        // It is a turn from the moment it comes: nobody may be there to have it, and then it goes back.
        let begins = move |answer: Result<Taken, String>| {
            let with = HandParams { thread_id, screen_id, hand: answer?.hand };
            Ok(Turn { with, gives: Box::new(gives), waiting: Vec::new(), flying: 0 })
        };
        asks.read::<Self, Take, _>(params, begins, move |pane, answer: Result<_, String>, _| {
            if pane.run != run {
                return;
            }
            pane.takes = false;
            match answer {
                Ok(turn) => pane.has(turn),
                Err(problem) => pane.problem = Some(problem),
            }
        });
    }

    fn has(&mut self, turn: Turn) {
        self.had = Some(turn.with.hand.clone());
        (self.turn, self.hand, self.lands) = (Some(turn), Hand::default(), true);
    }

    /// Tells the core what was done, in the order it was.
    fn send(&mut self, asks: &Asks) {
        let Some(turn) = &mut self.turn else { return };
        while turn.flying < FLYING && !turn.waiting.is_empty() {
            let inputs = turn.waiting.drain(..turn.waiting.len().min(MOST)).collect();
            turn.flying += 1;
            let with = turn.with.clone();
            let hand = with.hand.clone();
            asks.ask::<Self, Input>(InputParams { with, inputs }, move |pane, answer, asks| {
                let Some(turn) = pane.turn.as_mut().filter(|turn| turn.with.hand == hand) else { return };
                turn.flying -= 1;
                // Somebody else has it, or the program is over.
                if answer.is_err() {
                    return pane.give();
                }
                pane.send(asks);
            });
        }
    }
}

/// Which picture it is, and how large the screen.
type Seen = (After, Vec2);

/// The last picture of an answer, read away from the window, or why there is none.
fn seen(film: Film) -> Result<(Seen, ColorImage), Option<String>> {
    let (Some(picture), Some(chunk)) = (film.picture, film.chunks.last()) else { return Err(film.reason) };
    let image = pictures::decode(&chunk.base64, LARGEST).ok_or(None)?;
    let size = vec2(picture.screen.width as f32, picture.screen.height as f32);
    Ok(((After { id: picture.id, seq: chunk.seq }, size), image))
}

impl Pane for Screens {
    fn ask(&mut self, asks: &Asks) {
        self.cut();
        self.anew();
        asks.ask::<Self, List>(ThreadParams { thread_id: asks.thread }, |pane, shows, _| {
            pane.put(shows.map(|shows| shows.screens));
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        if let Ok(changed) = told.read::<Changed>()
            && changed.thread_id == asks.thread
        {
            self.put(Ok(changed.screens));
        }
    }

    fn leave(&mut self) {
        self.give();
        self.anew();
    }

    fn flip(&mut self, _: &str, asks: &Asks) {
        for deed in std::mem::take(&mut self.deeds) {
            self.act(deed, asks);
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        self.draw(ui, view, orders);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        desk::Desk,
        link::Link,
        store::{News, Store},
    };
    use api::{Time, screens::Point};
    use std::sync::mpsc::channel;

    fn screen(id: &str) -> Screen {
        Screen { id: id.parse().unwrap(), title: "./game".into(), width: 640, height: 360, since: Time(0), hand: None }
    }

    #[test]
    fn a_hand_that_is_refused_once_is_given_up() {
        // Nothing says there where a core listens, so each question is refused.
        let folder = std::env::temp_dir().join(format!("boite-refused-{}", std::process::id()));
        let (link, store) = (Link::new(&Desk::plain(folder), || {}).unwrap(), Store::default());
        let asks = Asks { link: &link, store: &store, thread: ThreadId::new(), of: &Surface::Screen };
        let with = HandParams { thread_id: asks.thread, screen_id: "a:1".parse().unwrap(), hand: "mine".into() };
        let (gives, given) = channel();
        let gives = Box::new(move |with: HandParams| gives.send(with.hand).unwrap());
        let turn = Some(Turn { with, gives, waiting: Vec::new(), flying: 0 });
        let mut pane = Screens { turn, ..Screens::default() };
        for at in 0..2 {
            pane.act(Deed::Did(vec![Act::Move(Point { x: at, y: 0 })]), &asks);
        }
        for _ in 0..2 {
            let answer = loop {
                if let News::Panel(heard) = link.news.recv_timeout(Duration::from_secs(60)).expect("an answer") {
                    break heard.then;
                }
            };
            answer(&mut pane, &asks);
        }
        assert!(pane.turn.is_none(), "it has every key still");
        assert_eq!(given.try_iter().collect::<Vec<_>>(), ["mine"]);
    }

    #[test]
    fn what_was_there_before_the_line_was_cut_is_neither_live_nor_of_somebody_else() {
        let folder = std::env::temp_dir().join(format!("boite-cut-{}", std::process::id()));
        let (link, store) = (Link::new(&Desk::plain(folder), || {}).unwrap(), Store::default());
        let asks = Asks { link: &link, store: &store, thread: ThreadId::new(), of: &Surface::Screen };
        let mut one = screen("a:1");
        let with = HandParams { thread_id: asks.thread, screen_id: one.id.clone(), hand: "mine".into() };
        let picture = || {
            let seen = (After { id: "film".into(), seq: 1 }, vec2(640.0, 360.0));
            Ok((seen, ColorImage::filled([1, 1], egui::Color32::WHITE)))
        };
        let mut pane = Screens::default();
        pane.put(Ok(vec![one.clone()]));
        pane.gets(picture(), one.id.clone(), one.title.clone());
        pane.has(Turn { with, gives: Box::new(|_| {}), waiting: Vec::new(), flying: 0 });
        assert!(pane.is_live());

        pane.ask(&asks);
        assert!(!pane.is_live(), "nobody knows yet whether it still runs");
        // The core has not let go of the hand of the line that was cut.
        one.hand = Some("mine".into());
        pane.put(Ok(vec![one.clone()]));
        assert!(!pane.is_elsewhere(&one), "it was this window");
        pane.gets(picture(), one.id.clone(), one.title.clone());
        assert!(pane.is_live());
        one.hand = Some("other".into());
        assert!(pane.is_elsewhere(&one));
    }

    #[test]
    fn only_the_first_play_of_a_conversation_comes_to_the_front() {
        let (mut played, thread, other) = (Played::default(), ThreadId::new(), ThreadId::new());
        let mut hears = |thread_id, ids: &[&str]| {
            played.hears(&Changed { thread_id, screens: ids.iter().map(|id| screen(id)).collect() })
        };
        assert!(!hears(thread, &[]), "nothing plays");
        assert!(hears(thread, &["a:1"]));
        assert!(!hears(thread, &["a:1"]) && !hears(thread, &[]) && !hears(thread, &["a:2"]));
        assert!(played.has(thread) && !played.has(other));
        // One that was there as the conversation opened stays where it is, whatever happens to it.
        played.finds(other, &[screen("b:1")]);
        assert!(!played.hears(&Changed { thread_id: other, screens: vec![screen("b:1")] }));
        assert!(played.hears(&Changed { thread_id: other, screens: vec![screen("b:2")] }));
    }
}
