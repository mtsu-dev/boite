//! What a person does on a device, one after the other. What only its live stream carries waits for that to play.

use super::{Devices, Why};
use crate::{panel::Asks, texts::Text};
use api::mobiles::{
    Act, Clipboard, ClipboardParams, Copy, Film, Input, InputParams, MobileId, Playing, Stream, StreamParams,
};
use std::{thread, time::Duration};

const NOTHING: Text = Text("Nothing is selected on the device", "Rien n'est sélectionné sur l'appareil");
const UNPLAYED: Text = Text(
    "Copying, and signs beyond plain letters, need the live stream, which is off in Settings > Experiments.",
    "Copier, et les signes autres que les lettres simples, passent par le flux en direct, désactivé dans Réglages > Expérimentations.",
);
/// How long after it was asked for a stream is looked at again, and how many times.
const STARTS: Duration = Duration::from_millis(300);
const TRIES: u32 = 40;
/// The most characters in one text.
const LONGEST: usize = 500;
/// More of them than this wait for nobody.
const MOST: usize = 64;

pub enum Todo {
    Act(Act),
    /// The text that is selected on it is wanted here.
    Copy(Copy),
}

impl Todo {
    /// A keyboard has the signs of a text only when they are those of the oldest computers.
    pub fn write(text: &str) -> Vec<Self> {
        let is_plain = |sign: char| sign == ' ' || sign.is_ascii_graphic();
        if text.chars().all(is_plain) {
            let signs: Vec<_> = text.chars().collect();
            let texts = signs.chunks(LONGEST).map(|part| Act::Text { text: part.iter().collect() });
            return texts.map(Self::Act).collect();
        }
        vec![Self::Act(Act::Clipboard { text: text.into(), paste: Some(true) })]
    }

    const fn needs_film(&self) -> bool {
        matches!(self, Self::Copy(_) | Self::Act(Act::Clipboard { .. }))
    }
}

impl Devices {
    pub(super) fn queue(&mut self, todo: Todo, asks: &Asks) {
        // What is written goes together: a letter at a time, a phone is late.
        let is_full = self.todo.len() >= MOST;
        match (self.todo.back_mut(), &todo) {
            (Some(Todo::Act(Act::Text { text })), Todo::Act(Act::Text { text: more }))
                if text.len() + more.len() <= LONGEST =>
            {
                text.push_str(more);
            }
            _ if !is_full => self.todo.push_back(todo),
            _ => {}
        }
        self.begins(asks);
    }

    fn begins(&mut self, asks: &Asks) {
        let Some(device_id) = self.watched().filter(|_| !self.busy).map(|one| one.device_id.clone()) else { return };
        let Some(todo) = self.todo.pop_front() else { return };
        (self.busy, self.problem) = (true, None);
        if todo.needs_film() { self.plays(todo, device_id, TRIES, asks) } else { self.send(todo, device_id, asks) }
    }

    fn send(&self, todo: Todo, device_id: MobileId, asks: &Asks) {
        let (run, thread_id) = (self.device_run(), asks.thread);
        match todo {
            Todo::Act(input) => {
                let params = InputParams { thread_id, device_id, input };
                asks.ask::<Self, Input>(params, move |pane, sent, asks| {
                    pane.ends(&run, sent.err().map(Why::Said), asks)
                });
            }
            Todo::Copy(copy) => {
                let params = ClipboardParams { thread_id, device_id, copy: Some(copy) };
                asks.ask::<Self, Clipboard>(params, move |pane, copied, asks| {
                    let problem = match copied {
                        Ok(copied) if copied.text.is_empty() => Some(Why::Known(NOTHING)),
                        Ok(copied) => {
                            pane.copied = Some(copied.text);
                            None
                        }
                        Err(problem) => Some(Why::Said(problem)),
                    };
                    pane.ends(&run, problem, asks);
                });
            }
        }
    }

    /// Has the stream play, which it does as long as it is asked for, then sends what waits for it.
    fn plays(&self, todo: Todo, device_id: MobileId, tries: u32, asks: &Asks) {
        let run = self.device_run();
        let params = StreamParams { thread_id: asks.thread, device_id: device_id.clone(), max_size: None, after: None };
        // Its pictures are not looked at.
        let read = |film: Result<Film, String>| film.map(|film| (film.state, film.reason));
        asks.read::<Self, Stream, _>(params, read, move |pane, film, asks| {
            if pane.device_run() != run {
                return;
            }
            match film {
                Ok((Playing::Live, _)) => pane.send(todo, device_id, asks),
                Ok((Playing::Starting, _)) if tries > 0 => asks.aside::<Self, _>(
                    || thread::sleep(STARTS),
                    move |pane, (), asks| {
                        if pane.device_run() == run {
                            pane.plays(todo, device_id, tries - 1, asks);
                        }
                    },
                ),
                Ok((Playing::Off, _)) => pane.ends(&run, Some(Why::Known(UNPLAYED)), asks),
                Ok((_, reason)) => pane.ends(&run, reason.map(Why::Said), asks),
                Err(problem) => pane.ends(&run, Some(Why::Said(problem)), asks),
            }
        });
    }

    /// The next one, once the last was done on the same device.
    fn ends(&mut self, run: &Option<(MobileId, i64)>, problem: Option<Why>, asks: &Asks) {
        if self.device_run() != *run {
            return;
        }
        self.busy = false;
        if problem.is_some() {
            // What comes after a touch that did not land is not for where it would land.
            self.todo.clear();
            self.problem = problem;
        }
        self.hurries();
        self.begins(asks);
    }

    fn device_run(&self) -> Option<(MobileId, i64)> {
        self.watched().map(|one| (one.device_id.clone(), one.opened_at.0))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_text_goes_by_the_way_that_carries_its_signs() {
        let sent = |text: &str| -> Vec<String> {
            let words = |todo: &Todo| match todo {
                Todo::Act(Act::Text { text }) => format!("text {}", text.len()),
                Todo::Act(Act::Clipboard { text, paste: Some(true) }) => format!("paste {text}"),
                _ => "other".into(),
            };
            Todo::write(text).iter().map(words).collect()
        };
        assert_eq!(sent("two bikes"), ["text 9"]);
        assert_eq!(sent(&"a".repeat(1100)), ["text 500", "text 500", "text 100"]);
        assert_eq!(sent("vélo"), ["paste vélo"]);
        assert_eq!(sent("one\ntwo"), ["paste one\ntwo"]);
    }
}
