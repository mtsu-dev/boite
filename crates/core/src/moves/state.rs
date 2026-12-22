//! Where a move stands, and what is done next. All of it is here, and nothing else decides.
//!
//! At any moment one machine at most may run the conversation, whatever is cut. This one gives it up as it starts to
//! [send](State::Moving) it, takes it back if that fails, and once it has asked the other one to publish it, only the
//! word of that one frees it.

use api::moves::{Link, Target};

/// As its person sees it.
pub use api::moves::MachineMove as State;

/// Where it goes. Nobody chose yet where one goes that is only proposed.
pub fn target(state: &State) -> Option<&Target> {
    match state {
        State::Proposed { .. } => None,
        State::Waiting { target } | State::Moving { target } | State::Moved { target, .. } => Some(target),
        State::Confirming { target, .. } | State::Failed { target, .. } => Some(target),
    }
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
        (State::Waiting { target }, Event::Rested) => (State::Moving { target }, Step::Send),
        (State::Moving { target }, Event::Held) => (State::Confirming { target, reason: String::new() }, Step::Ask),
        (State::Moving { target }, Event::Failed(reason)) => (State::Failed { target, reason }, Step::Discard),
        // The files may have changed since: what that one was sent is good for nothing.
        (State::Moving { target }, Event::Restarted) => (State::Waiting { target }, Step::Discard),
        (state @ State::Confirming { .. }, Event::Restarted) => (state, Step::Ask),
        (State::Confirming { target, .. }, Event::Silent(reason)) => {
            (State::Confirming { target, reason }, Step::Nothing)
        }
        (State::Confirming { target, .. }, Event::Refused(reason)) => (State::Failed { target, reason }, Step::Nothing),
        (State::Confirming { target, .. }, Event::Published(thread)) => (State::Moved { target, thread }, Step::Leave),
        (state @ (State::Proposed { .. } | State::Waiting { .. } | State::Failed { .. }), Event::Dropped) => {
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

    fn to() -> Target {
        let [core_id, machine, project_id, project] = ["core", "Shed", "prj", "Shed"].map(String::from);
        Target { core_id, machine, project_id, project }
    }

    fn waiting() -> State {
        State::Waiting { target: to() }
    }

    fn confirming(reason: &str) -> State {
        State::Confirming { target: to(), reason: reason.into() }
    }

    /// Whether this machine may run the conversation.
    fn is_here(state: &State) -> bool {
        matches!(state, State::Proposed { .. } | State::Waiting { .. } | State::Failed { .. })
    }

    #[test]
    fn a_move_goes_from_step_to_step() {
        let moving = || State::Moving { target: to() };
        let asked = || confirming("");
        let moved = || State::Moved { target: to(), thread: link() };
        let failed = || State::Failed { target: to(), reason: why() };
        let cases = [
            (waiting(), Event::Rested, moving(), Step::Send),
            (waiting(), Event::Dropped, waiting(), Step::Forget),
            (waiting(), Event::Restarted, waiting(), Step::Nothing),
            (moving(), Event::Held, asked(), Step::Ask),
            (moving(), Event::Failed(why()), failed(), Step::Discard),
            (moving(), Event::Restarted, waiting(), Step::Discard),
            (moving(), Event::Dropped, moving(), Step::Nothing),
            (asked(), Event::Published(link()), moved(), Step::Leave),
            (asked(), Event::Refused(why()), failed(), Step::Nothing),
            (asked(), Event::Silent(why()), confirming("why"), Step::Nothing),
            (asked(), Event::Restarted, asked(), Step::Ask),
            (asked(), Event::Failed(why()), asked(), Step::Nothing),
            (asked(), Event::Dropped, asked(), Step::Nothing),
            (moved(), Event::Refused(why()), moved(), Step::Nothing),
            (failed(), Event::Published(link()), failed(), Step::Nothing),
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
        let mut ways = vec![(waiting(), false)];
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
