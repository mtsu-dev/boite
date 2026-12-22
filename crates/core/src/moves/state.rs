//! Where a move stands, and what is done next. All of it is here, and nothing else decides.
//!
//! At any moment one machine at most may run the conversation, whatever is cut. This one gives it up as it starts to
//! [send](State::Sending) it, takes it back if that fails, and once it has asked the other one to publish it, only the
//! word of that one frees it.

use api::moves::Link;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "is", rename_all = "camelCase")]
pub enum State {
    /// Its agent would have it elsewhere, and nobody said where yet.
    Proposed {
        reason: String,
    },
    /// Its turn ends first.
    Waiting,
    /// It is packed and sent. The other machine publishes nothing before it is asked to.
    Sending,
    /// The other machine has all of it, and was asked to publish it, or is about to be.
    Confirming {
        reason: String,
    },
    Moved {
        thread: Link,
    },
    /// It stays here.
    Failed {
        reason: String,
    },
}

/// What happened to it.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Nothing runs in it.
    Rested,
    /// The other machine has all of it.
    Held,
    /// Some of it could not be sent.
    Failed(String),
    /// Nobody knows whether the other machine published it.
    Silent(String),
    /// That one never will.
    Refused(String),
    /// It did.
    Published(Link),
    /// This core was gone.
    Restarted,
    /// A person goes on with it here.
    Dropped,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Step {
    Nothing,
    Send,
    /// Asks the other machine to publish it.
    Ask,
    /// Tells the other machine that nothing will come of what it has.
    Discard,
    /// Nothing is done here any more.
    Leave,
    /// As if nobody had thought of it.
    Forget,
}

/// An event that says nothing to a state, for it comes too late, changes nothing.
pub fn next(state: State, event: Event) -> (State, Step) {
    match (state, event) {
        (State::Waiting, Event::Rested) => (State::Sending, Step::Send),
        (State::Sending, Event::Held) => (State::Confirming { reason: String::new() }, Step::Ask),
        (State::Sending, Event::Failed(reason)) => (State::Failed { reason }, Step::Discard),
        // The files may have changed since: what that one was sent is good for nothing.
        (State::Sending, Event::Restarted) => (State::Waiting, Step::Discard),
        (state @ State::Confirming { .. }, Event::Restarted) => (state, Step::Ask),
        (State::Confirming { .. }, Event::Silent(reason)) => (State::Confirming { reason }, Step::Nothing),
        (State::Confirming { .. }, Event::Refused(reason)) => (State::Failed { reason }, Step::Nothing),
        (State::Confirming { .. }, Event::Published(thread)) => (State::Moved { thread }, Step::Leave),
        (state @ (State::Proposed { .. } | State::Waiting | State::Failed { .. }), Event::Dropped) => {
            (state, Step::Forget)
        }
        (state, _) => (state, Step::Nothing),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn link() -> Link {
        let [thread_id, title, project_id, project] = ["thr", "Shed", "prj", "Shed"].map(String::from);
        Link { thread_id, title, project_id, project, machine: None }
    }

    fn why() -> String {
        "why".into()
    }

    /// Whether this machine may run the conversation.
    fn is_here(state: &State) -> bool {
        matches!(state, State::Proposed { .. } | State::Waiting | State::Failed { .. })
    }

    #[test]
    fn a_move_goes_from_step_to_step() {
        let asked = || State::Confirming { reason: String::new() };
        let cases = [
            (State::Waiting, Event::Rested, State::Sending, Step::Send),
            (State::Waiting, Event::Dropped, State::Waiting, Step::Forget),
            (State::Waiting, Event::Restarted, State::Waiting, Step::Nothing),
            (State::Sending, Event::Held, asked(), Step::Ask),
            (State::Sending, Event::Failed(why()), State::Failed { reason: why() }, Step::Discard),
            (State::Sending, Event::Restarted, State::Waiting, Step::Discard),
            (State::Sending, Event::Dropped, State::Sending, Step::Nothing),
            (asked(), Event::Published(link()), State::Moved { thread: link() }, Step::Leave),
            (asked(), Event::Refused(why()), State::Failed { reason: why() }, Step::Nothing),
            (asked(), Event::Silent(why()), State::Confirming { reason: why() }, Step::Nothing),
            (asked(), Event::Restarted, asked(), Step::Ask),
            (asked(), Event::Failed(why()), asked(), Step::Nothing),
            (asked(), Event::Dropped, asked(), Step::Nothing),
            (State::Moved { thread: link() }, Event::Refused(why()), State::Moved { thread: link() }, Step::Nothing),
            (State::Failed { reason: why() }, Event::Published(link()), State::Failed { reason: why() }, Step::Nothing),
        ];
        for (state, event, then, step) in cases {
            let what = format!("{state:?} {event:?}");
            assert_eq!(next(state, event), (then, step), "{what}");
        }
    }

    /// Every way through that is up to nine events long: once the other machine was asked, only its refusal gives the
    /// conversation back.
    #[test]
    fn it_is_never_on_two_machines() {
        let events =
            [Event::Rested, Event::Held, Event::Failed(why()), Event::Silent(why()), Event::Restarted, Event::Dropped];
        let mut ways = vec![(State::Waiting, false)];
        for _ in 0..9 {
            let mut further = vec![];
            for (state, was_asked) in ways {
                for event in &events {
                    let (then, step) = next(state.clone(), event.clone());
                    let was_asked = was_asked || step == Step::Ask;
                    assert!(!(was_asked && is_here(&then)), "{state:?} {event:?} {then:?}");
                    assert!(step != Step::Ask || !is_here(&then), "it is given up before the other is asked");
                    if !further.contains(&(then.clone(), was_asked)) {
                        further.push((then, was_asked));
                    }
                }
            }
            ways = further;
        }
    }
}
