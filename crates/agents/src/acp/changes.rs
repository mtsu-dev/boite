//! What changes while a prompt runs, or waits for its conversation to open.

use super::{Acp, Agent, Asked, State, Step, controls::Control};
use crate::{Event, Out, Session};
use api::threads::PermissionMode;
use std::{mem::take, time::Duration};

/// How long the agent has to take another mode in the middle of a prompt.
pub(super) const PATIENCE: Duration = Duration::from_secs(3);

impl Acp {
    /// The effort goes the way it goes before a prompt.
    pub(super) fn moves(&mut self, from: &Session, to: &Session, out: &mut Out) {
        let effort = to.effort.clone().filter(|effort| !effort.is_empty() && to.effort != from.effort);
        if effort.is_none() || self.agent == Agent::Grok || self.session.strict {
            return;
        }
        match self.state {
            State::Answering => {
                if self.changing.replace(effort.unwrap_or_default()).is_none() {
                    self.think(out);
                }
            }
            State::Opening | State::Preparing => {
                self.session.effort.clone_from(&effort);
                // The model of some says it.
                self.revisit(&[Control::Effort, Control::Model]);
                out.event(Event::Effort(effort));
            }
            State::Closed | State::Ready | State::Yielding | State::Stopping => {}
        }
    }

    /// So does the mode, which is so as soon as it is asked for: what it allows must not wait.
    pub(super) fn allows(&mut self, mode: PermissionMode, out: &mut Out) -> bool {
        if self.agent == Agent::Grok || self.session.strict {
            return false;
        }
        let wanted = Session { permission_mode: mode, ..self.session.clone() };
        let takes = match self.state {
            // It is looked at again once the agent answered for the one before.
            State::Answering if self.moving => true,
            State::Answering => {
                let is_so = self.sets(Control::Mode, &wanted, out);
                self.moving = is_so == Some(false);
                is_so.is_some()
            }
            State::Opening | State::Preparing => {
                self.revisit(&[Control::Mode]);
                true
            }
            State::Closed | State::Ready | State::Yielding | State::Stopping => false,
        };
        if takes {
            self.session.permission_mode = mode;
        }
        takes
    }

    /// The agent answered for a mode that it was asked for in the middle of a prompt, or did not in time. The prompt does
    /// not go on under another one than the person chose.
    pub(super) fn moved(&mut self, took: bool, out: &mut Out) {
        if !take(&mut self.moving) || self.state != State::Answering {
            return;
        }
        let is_so = if took { self.sets(Control::Mode, &self.session.clone(), out) } else { None };
        self.moving = is_so == Some(false);
        if is_so.is_none() {
            out.event(Event::StartsOver);
            self.interrupt(out);
        }
    }

    /// Changes a control while the agent answers. Says whether it can, and whether it is so already.
    fn sets(&mut self, control: Control, wanted: &Session, out: &mut Out) -> Option<bool> {
        let set = self.controls.meanwhile(control, wanted, self.agent);
        self.controls.tell(out);
        let set = set?;
        let is_so = set.is_none();
        if let Some(set) = set {
            let (method, params) = set.request();
            self.ask(method, params, Asked::Meanwhile(set), out);
        }
        Some(is_so)
    }

    /// Moves the prompt that runs to the effort it was asked for last. One request at a time: its answer says what is so.
    pub(super) fn think(&mut self, out: &mut Out) {
        let Some(effort) = &self.changing else { return };
        let wanted = Session { effort: Some(effort.clone()), ..self.session.clone() };
        match self.sets(Control::Effort, &wanted, out) {
            Some(false) => {}
            Some(true) => {
                self.changing = None;
                self.session.effort.clone_from(&wanted.effort);
                out.event(Event::Effort(wanted.effort));
            }
            None => self.changing = None,
        }
    }

    /// The prompt has not gone yet. Before it does, these are looked at again.
    fn revisit(&mut self, controls: &[Control]) {
        for control in controls {
            if !self.todo.contains(&Step::Set(*control)) {
                self.todo.push(Step::Set(*control));
            }
        }
    }
}
