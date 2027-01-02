//! The mouse and the keyboard of a screen, while a person has them. The last one who takes them has them, and whatever
//! they hold down goes up when they are gone.

use super::{View, give_back};
use crate::{
    App,
    error::log,
    hub::ClientId,
    reel::{Asked, OPENING},
    token,
};
use api::screens::{Act, Point};
use serde_json::{Value, json};
use std::{sync::Arc, time::Instant};

/// Goes up without having been down, which does nothing but say that somebody is there.
const NOTHING: &str = "Shift_L";

pub struct Hand {
    pub id: String,
    pub since: Instant,
    client: ClientId,
    /// Whether that client watches what it does.
    looks: Arc<Asked>,
    keys: Vec<String>,
    buttons: Vec<u8>,
    at: Point,
}

impl Hand {
    /// Everybody is told which one has it, and only the client that took it has a use for that.
    fn is(&self, client: ClientId, id: &str) -> bool {
        self.client == client && self.id == id
    }

    /// What is down goes up.
    fn lift(&mut self) -> Vec<Value> {
        let keys = self.keys.drain(..).map(|key| Act::Key { key, down: false });
        let buttons = self.buttons.drain(..).map(|button| Act::Button { button, down: false, at: self.at });
        keys.chain(buttons).map(|act| json!({ "input": act })).collect()
    }

    fn does(&mut self, act: &Act) -> Value {
        match act {
            Act::Move(at) | Act::Scroll { at, .. } => self.at = *at,
            Act::Button { button, down, at } => {
                self.at = *at;
                self.buttons.retain(|held| held != button);
                self.buttons.extend(down.then_some(*button));
            }
            Act::Key { key, down } => {
                self.keys.retain(|held| held != key);
                self.keys.extend(down.then(|| key.clone()));
            }
            Act::Text { .. } => {}
        }
        json!({ "input": act })
    }
}

impl View {
    /// The system keeps the program from now on, even when the agent is done with it.
    pub fn take(&self, client: ClientId) -> String {
        let mut hand = self.hand.lock();
        if let Some(last) = &mut *hand {
            self.tell(last.lift());
        }
        self.tell(vec![json!({ "input": Act::Key { key: NOTHING.into(), down: false } })]);
        let id = token::id::<8>("");
        let looks = Arc::<Asked>::default();
        looks.now(OPENING);
        let (keys, buttons, at) = (vec![], vec![], Point { x: 0, y: 0 });
        *hand = Some(Hand { id: id.clone(), since: Instant::now(), client, looks, keys, buttons, at });
        id
    }

    /// Whether this hand still has them.
    pub fn act(&self, client: ClientId, hand: &str, acts: &[Act]) -> bool {
        let mut has = self.hand.lock();
        let Some(has) = has.as_mut().filter(|has| has.is(client, hand)) else { return false };
        has.looks.now(OPENING);
        self.tell(acts.iter().map(|act| has.does(act)).collect());
        true
    }

    pub fn give_back(&self, client: ClientId, hand: &str) -> bool {
        let Some(mut last) = self.hand.lock().take_if(|has| has.is(client, hand)) else { return false };
        let mut lines = last.lift();
        lines.push(json!({ "release": true }));
        self.tell(lines);
        true
    }

    /// A client asks for more pictures.
    pub fn looks(&self, client: ClientId) {
        if let Some(hand) = self.hand.lock().as_ref().filter(|hand| hand.client == client) {
            hand.looks.now(OPENING);
        }
    }
}

/// Takes them back from a client that leaves, or that watches no more.
pub fn keep(app: &'static App, client: ClientId, view: Arc<View>, hand: String) {
    let Some(looks) = view.hand.lock().as_ref().filter(|has| has.is(client, &hand)).map(|has| has.looks.clone()) else {
        return;
    };
    let left = app.hub.lock().departure(client);
    host::task::spawn(async move {
        tokio::select! {
            () = left => {}
            () = looks.forgotten() => {}
        }
        if let Err(error) = give_back(app, &view, client, &hand) {
            log!("the mouse and the keyboard of a screen: {error:?}");
        }
    });
}
