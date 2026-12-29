//! The councils that a conversation asked for, one room at a time: who sits, what each wrote round by round with its
//! score, and where a person writes to them.

mod at;
mod foot;
mod head;
mod room;

use super::{
    Asks, Pane, Wish,
    page::{Page, Rows},
};
use crate::{
    app::{Order, View},
    texts::Text,
};
use api::{
    CouncilId, MessageId,
    council::{
        Changed, CloseRound, Council, CouncilParams, Get, List, OwnParams, Post, Status, Stop, Write, WriteParams,
    },
    threads::AboutParams,
};
use client::Told;
use egui::{Id, Ui, UiBuilder};
use foot::Foot;
use room::Bodies;
use std::collections::HashMap;

const NO_COUNCIL: Text = Text("No council in this conversation", "Aucun conseil dans cette conversation");
const EMPTY: Text = Text(
    "The members are reviewing. Their answers appear here.",
    "Les membres relisent. Leurs réponses apparaîtront ici.",
);
/// What the buttons of a room are pressed by.
const SEND: &str = "send";
const CLOSE: &str = "close";
const STOP: &str = "stop";
const CHOOSE: &str = "council ";

/// What a person wrote to one of them.
#[derive(Clone, Default)]
struct Said {
    text: String,
    /// The post it went as, and what that one says. Sent again after an answer that never came, it is the same post.
    sent: Option<(String, String)>,
}

#[derive(Default)]
pub struct Councils {
    page: Page,
    revision: u64,
    known: Option<Result<Vec<Council>, String>>,
    /// The one a person chose, when it is not the newest.
    chosen: Option<CouncilId>,
    /// What was said in each.
    posts: HashMap<CouncilId, Vec<Post>>,
    bodies: Bodies,
    /// The room on screen, and what is written in it. The window keeps that when the panel closes.
    written: Option<(CouncilId, Said)>,
    /// Something was asked of the core that did not answer yet.
    busy: bool,
    problem: Option<String>,
    foot: Foot,
}

const fn is_sitting(council: &Council) -> bool {
    matches!(council.status, Status::Running | Status::Waiting)
}

fn flip(key: impl Into<String>) -> Order {
    Order::Panel(Wish::Flip(key.into()))
}

fn kept(id: CouncilId) -> Id {
    Id::unique(("said to a council", id))
}

fn place(id: CouncilId) -> String {
    format!("council {id}")
}

/// The one on screen: the newest, unless a person chose.
fn front(known: Option<&Result<Vec<Council>, String>>, chosen: Option<CouncilId>) -> Option<&Council> {
    let known = known?.as_ref().ok()?;
    known.iter().find(|council| Some(council.id) == chosen).or_else(|| known.first())
}

impl Councils {
    fn front(&self) -> Option<&Council> {
        front(self.known.as_ref(), self.chosen)
    }

    /// Reads again what was said in the one on screen.
    fn read(&self, asks: &Asks) {
        let Some(id) = self.front().map(|council| council.id) else { return };
        asks.latest::<Self, Get>(id, CouncilParams { council_id: id.to_string() }, |pane, whole, _| match whole {
            Ok(whole) => pane.take(whole.council, whole.posts),
            Err(problem) => pane.problem = Some(problem),
        });
    }

    /// Someone who reads the end goes on reading it as more comes. For anyone else nothing moves, nor for who waits to
    /// see their own words come: an answer of another that comes before them would take their place.
    fn take(&mut self, council: Council, mut posts: Vec<Post>) {
        posts.sort_by_key(|post| post.seq);
        let before = self.posts.get(&council.id).map_or(0, Vec::len);
        let sends = self.written.as_ref().is_some_and(|(id, said)| *id == council.id && said.sent.is_some());
        let waits = sends && self.problem.is_none();
        if posts.len() > before && !waits && self.page.is_at_end() {
            posts.last().into_iter().for_each(|post| self.page.reach(&post.id));
        }
        self.posts.insert(council.id, posts);
        if let Some(Ok(known)) = &mut self.known
            && let Some(old) = known.iter_mut().find(|known| known.id == council.id)
        {
            *old = council;
        }
        self.revision += 1;
    }

    fn send(&mut self, asks: &Asks) {
        let Some((id, said)) = self.written.as_mut().filter(|_| !self.busy) else { return };
        let text = said.text.trim().to_string();
        if said.sent.as_ref().is_none_or(|(_, sent)| *sent != text) {
            said.sent = Some((MessageId::new().to_string(), text.clone()));
        }
        let post = said.sent.as_ref().map(|(id, _)| id.clone());
        // Who writes sees it come, wherever they were reading.
        post.iter().for_each(|post| self.page.reach(post));
        let params = WriteParams { council_id: id.to_string(), text, id: post };
        self.busy = true;
        asks.ask::<Self, Write>(params, |pane, post, asks| pane.done(post, asks));
    }

    /// What was asked for is done, or the room says why not.
    fn done<T>(&mut self, answer: Result<T, String>, asks: &Asks) {
        (self.busy, self.problem) = (false, answer.err());
        self.read(asks);
    }

    /// Brings what is written in this room. What is in it by now is written no more.
    fn open(&mut self, ui: &Ui, view: &View, id: CouncilId) {
        if self.written.as_ref().is_none_or(|(of, _)| *of != id) {
            let left = || Said { text: view.store.aside.get(&place(id)), sent: None };
            self.written = Some((id, ui.data(|data| data.get_temp(kept(id))).unwrap_or_else(left)));
        }
        let Some((_, said)) = &mut self.written else { return };
        let posts = self.posts.get(&id).map_or(&[][..], |posts| posts);
        if let Some((_, text)) = said.sent.take_if(|(sent, _)| posts.iter().any(|post| post.id == *sent))
            && said.text.trim() == text
        {
            said.text.clear();
        }
    }
}

impl Pane for Councils {
    fn ask(&mut self, asks: &Asks) {
        // An answer that came while something else was in front was not heard.
        self.busy = false;
        asks.latest::<Self, List>("", AboutParams { thread_id: Some(asks.thread) }, |pane, known, asks| {
            pane.known = Some(known.map(|known| known.councils));
            pane.revision += 1;
            pane.read(asks);
        });
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let Some(changed) = told.read::<Changed>().ok().filter(|changed| changed.thread_id == asks.thread) else {
            return;
        };
        let is_known = |known: &Vec<Council>| known.iter().any(|council| council.id == changed.council_id);
        if self.front().is_some_and(|council| council.id == changed.council_id) {
            self.read(asks);
        } else if !self.known.as_ref().is_some_and(|known| known.as_ref().is_ok_and(is_known)) {
            self.ask(asks);
        }
    }

    fn flip(&mut self, key: &str, asks: &Asks) {
        let front = self.front().map(|council| council.id.to_string());
        match (key, front) {
            (SEND, _) => self.send(asks),
            (CLOSE, Some(council_id)) if !self.busy => {
                self.busy = true;
                asks.ask::<Self, CloseRound>(CouncilParams { council_id }, |pane, done, asks| pane.done(done, asks));
            }
            (STOP, Some(council_id)) if !self.busy => {
                self.busy = true;
                let params = OwnParams { council_id, thread_id: Some(asks.thread) };
                asks.ask::<Self, Stop>(params, |pane, done, asks| pane.done(done, asks));
            }
            _ => {
                if let Some(id) = key.strip_prefix(CHOOSE).and_then(|id| id.parse().ok()) {
                    (self.chosen, self.problem, self.page) = (Some(id), None, Page::default());
                    self.revision += 1;
                    self.read(asks);
                }
            }
        }
    }

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let Some(id) = self.front().map(|council| council.id) else {
            return self.page.show(ui, view, self.revision, orders, |rows| match &self.known {
                Some(Ok(_)) => rows.none(view.set.words.say(NO_COUNCIL)),
                other => rows.missing(other.as_ref().and_then(|known| known.as_ref().err())),
            });
        };
        self.open(ui, view, id);
        let Some(council) = front(self.known.as_ref(), self.chosen) else { return };
        let all = self.known.as_ref().and_then(|known| known.as_ref().ok()).map_or(&[][..], |known| known);
        let head = head::show(ui, view, (council, all), orders);
        let below = ui.max_rect().with_min_y(head);
        let Some((_, said)) = &mut self.written else { return };
        let foot = self.foot.show(ui, view, below, (council, said, self.busy, self.problem.as_deref()), orders);
        ui.data_mut(|data| data.insert_temp(kept(id), said.clone()));
        view.store.aside.put(place(id), &said.text);
        let (posts, bodies) = (self.posts.get(&council.id), &mut self.bodies);
        ui.scope_builder(UiBuilder::new().max_rect(below.with_max_y(foot)), |ui| {
            self.page.show(ui, view, self.revision, orders, |rows| lay(rows, view, (council, posts), bodies));
        });
        self.foot.offer(ui, view);
    }
}

fn lay(rows: &mut Rows, view: &View, (council, posts): (&Council, Option<&Vec<Post>>), bodies: &mut Bodies) {
    match posts {
        None => rows.wait(),
        Some(posts) if posts.is_empty() => rows.none(view.set.words.say(EMPTY)),
        Some(posts) => room::lay(rows, view, (council, posts), bodies),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{from_value, json};

    #[test]
    fn who_writes_sees_their_words_come_whatever_comes_with_them() {
        let (id, thread) = (CouncilId::new(), api::ThreadId::new());
        let council = || -> Council {
            from_value(json!({
                "id": id, "request": "Is it good?", "parentThreadId": thread, "salonThreadId": thread, "round": 1,
                "roundsDone": 0, "status": "running", "members": [], "timeoutMinutes": 5, "note": null,
                "delivered": false, "roundDeadline": null, "warnings": [], "createdAt": 1, "updatedAt": 1,
                "finishedAt": null, "version": 1,
            }))
            .unwrap()
        };
        let post = |id_of: &str, seq: u32| -> Post {
            from_value(json!({
                "id": id_of, "councilId": id, "seq": seq, "round": 1, "author": "small", "text": "Yes", "to": null,
                "inReplyTo": null, "createdAt": 1,
            }))
            .unwrap()
        };
        let mut room = Councils::default();
        room.take(council(), vec![post("first", 1)]);
        assert_eq!(room.page.goal(), Some("first"));
        room.written = Some((id, Said { text: "Look".into(), sent: Some(("own".into(), "Look".into())) }));
        room.page.reach("own");
        room.take(council(), vec![post("first", 1), post("second", 2)]);
        room.take(council(), vec![post("first", 1), post("second", 2), post("own", 3), post("third", 4)]);
        assert_eq!(room.page.goal(), Some("own"));
        // What was refused does not come, and the answers are followed again.
        room.problem = Some("The council ended".into());
        let all = [("first", 1), ("second", 2), ("own", 3), ("third", 4), ("fourth", 5)];
        room.take(council(), all.map(|(id, seq)| post(id, seq)).into());
        assert_eq!(room.page.goal(), Some("fourth"));
    }
}
