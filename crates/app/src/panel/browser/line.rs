//! What a person did in the page, on its way there: one thing after the other, as they did it. Two at once would arrive in
//! any order.

use super::{Asks, Browser, over::Choice};
use api::browser::{Gesture, Input, InputParams, Point, PointerAction, Selection, SelectionParams};
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// The most keys that go at once.
const KEYS: usize = 64;
/// How far the core scrolls at once.
const FAR: f64 = 2000.0;
/// How long the next picture is waited for, once the page was taken elsewhere.
const PATIENCE: Duration = Duration::from_secs(2);

#[derive(Default)]
pub struct Line {
    waits: VecDeque<Step>,
    /// The core has one that it did not answer yet.
    runs: bool,
    /// What is still to scroll, and from where. It goes beside the rest: a page scrolls for a while.
    wheel: Option<(f64, f64, Option<Point>)>,
    rolls: bool,
    /// The picture that was there when the page was taken elsewhere, or given another size, and when: the core refuses
    /// what is done in it from then on.
    past: Option<(String, Instant)>,
    /// Another number each time it begins anew: an older answer lets nothing go.
    turn: u64,
}

enum Step {
    /// With the picture it was done in, when it is about a place in it.
    Did(Gesture, Option<String>),
    /// The selected text goes to the clipboard, and out of the page or not.
    Copy { cut: bool },
}

impl Step {
    /// A button that is down is let go whatever became of the page: it would drag everything.
    const fn lets_go(&self) -> bool {
        matches!(self, Self::Did(Gesture::Pointer { action: PointerAction::Up, .. }, _))
    }
}

impl Line {
    fn add(&mut self, step: Step) {
        let last = self.waits.back_mut();
        match (step, last) {
            // What is typed while the core is busy goes together.
            (Step::Did(Gesture::Press { keys }, _), Some(Step::Did(Gesture::Press { keys: before }, _)))
                if before.len() + keys.len() <= KEYS =>
            {
                before.extend(keys);
            }
            // A mouse goes straight to where it is now, and a page to the size it has now.
            (Step::Did(now, on), Some(Step::Did(before, was))) if follows(before, &now) => (*before, *was) = (now, on),
            (step, _) => self.waits.push_back(step),
        }
    }

    /// Whether the page of this picture is gone. When no other one comes, it was the same page all along.
    fn is_past(&self, picture: &str) -> bool {
        self.past.as_ref().is_some_and(|(past, at)| past == picture && at.elapsed() < PATIENCE)
    }

    pub const fn is_held(&self) -> bool {
        self.runs || self.rolls
    }

    /// Begins anew. What waits is of before.
    pub fn anew(&mut self) {
        self.waits.retain(Step::lets_go);
        (self.runs, self.rolls, self.wheel, self.past) = (false, false, None, None);
        self.turn += 1;
    }
}

/// Whether `now` takes the place of `before`, which did not leave yet.
fn follows(before: &Gesture, now: &Gesture) -> bool {
    use Gesture::{Pointer, Viewport};
    match (before, now) {
        (
            Pointer { action: PointerAction::Move, buttons: held, .. },
            Pointer { action: PointerAction::Move, buttons, .. },
        ) => held == buttons,
        (Viewport { follow: before, .. }, Viewport { follow: now, .. }) => before == now,
        _ => false,
    }
}

/// Whether a person did it, and not their panel nor their mouse on its way over the page.
fn is_own(gesture: &Gesture) -> bool {
    let passes =
        matches!(gesture, Gesture::Pointer { action: PointerAction::Move, buttons, .. } if *buttons != Some(1));
    !passes && !matches!(gesture, Gesture::Viewport { follow: Some(true), .. })
}

/// Whether a page may open another one for it: a click, or Enter.
fn leads(gesture: &Gesture) -> bool {
    match gesture {
        Gesture::Tap { .. } => true,
        Gesture::Press { keys } => keys.iter().any(|key| key.ends_with("Enter")),
        _ => false,
    }
}

/// Whether the page is another one after it.
const fn takes_elsewhere(gesture: &Gesture) -> bool {
    matches!(
        gesture,
        Gesture::Viewport { .. }
            | Gesture::ResetViewport
            | Gesture::Navigate { .. }
            | Gesture::History { .. }
            | Gesture::Reload
    )
}

/// Whether it is about a place in the picture.
const fn is_placed(gesture: &Gesture) -> bool {
    matches!(gesture, Gesture::Tap { .. } | Gesture::Drag { .. } | Gesture::Pointer { .. } | Gesture::Choose { .. })
}

impl Browser {
    pub(super) fn input(&mut self, gesture: Gesture, asks: &Asks) {
        let Some(picture) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
        if leads(&gesture) {
            self.led = Some(Instant::now());
        }
        if is_own(&gesture) {
            // The page is theirs for a while, in the tab they are in.
            (self.tab, self.drove) = (self.watched().map(|tab| tab.tab_id.clone()), Some(Instant::now()));
        }
        if let Gesture::Scroll { x, y, at } = gesture {
            let (left, top, _) = self.line.wheel.take().unwrap_or_default();
            self.line.wheel = Some((left + x, top + y, at));
            return self.rolls(asks);
        }
        let on = is_placed(&gesture).then_some(picture);
        let step = Step::Did(gesture, on);
        // What was done in a page that is gone is not done in the one after it.
        if matches!(&step, Step::Did(_, Some(on)) if self.line.is_past(on)) && !step.lets_go() {
            return;
        }
        self.line.add(step);
        self.goes(asks);
    }

    /// Copies what is selected, once all that was done before reached the page: a cut would take out more than was copied.
    pub(super) fn copy(&mut self, cut: bool, asks: &Asks) {
        self.line.add(Step::Copy { cut });
        self.goes(asks);
    }

    /// The next thing leaves, once the core did the one before.
    pub(super) fn goes(&mut self, asks: &Asks) {
        while !self.line.runs {
            let Some(picture) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
            match self.line.waits.front() {
                None => return,
                Some(Step::Did(_, Some(_))) => {}
                // It is not about a place, and the next picture says what the core knows the page by now.
                Some(_) if self.line.is_past(&picture) => return,
                Some(_) => {}
            }
            match self.line.waits.pop_front() {
                Some(Step::Did(gesture, on)) => self.leaves(gesture, on.unwrap_or(picture), asks),
                Some(Step::Copy { cut }) => self.reads(cut, picture, asks),
                None => {}
            }
        }
    }

    fn leaves(&mut self, gesture: Gesture, frame_id: String, asks: &Asks) {
        let (turn, is_own, turns) = (self.line.turn, is_own(&gesture), takes_elsewhere(&gesture));
        if turns {
            self.line.past = Some((frame_id.clone(), Instant::now()));
        }
        // A page may take its time to come: the next picture lets the rest go, not the answer.
        self.line.runs = !turns;
        let tapped = if let Gesture::Tap { at, .. } = &gesture { Some(*at) } else { None };
        let params = InputParams { thread_id: asks.thread, frame_id: frame_id.clone(), input: gesture };
        asks.ask::<Self, Input>(params, move |pane, answer, asks| {
            if pane.line.turn != turn {
                return;
            }
            pane.line.runs &= turns;
            if turns && answer.is_err() {
                // The page is still the one of that picture.
                pane.line.past.take_if(|(past, _)| *past == frame_id);
            }
            match answer {
                Ok(answer) => {
                    if let Some((picker, at)) = answer.picker.zip(tapped) {
                        pane.choice = Choice::of(picker, at);
                    }
                }
                // The rest was meant for the page as it was.
                Err(problem) if is_own => {
                    pane.line.waits.retain(Step::lets_go);
                    pane.failed = Some((problem, true));
                }
                Err(_) => {}
            }
            pane.goes(asks);
        });
    }

    fn reads(&mut self, cut: bool, frame_id: String, asks: &Asks) {
        let turn = self.line.turn;
        self.line.runs = true;
        let params = SelectionParams { thread_id: asks.thread, frame_id };
        asks.ask::<Self, Selection>(params, move |pane, answer, asks| {
            if pane.line.turn != turn {
                return;
            }
            pane.line.runs = false;
            match answer {
                Ok(answer) if answer.text.is_empty() => {}
                Ok(answer) => {
                    // What was not copied is nowhere else.
                    if cut && !answer.truncated {
                        let erase = Gesture::Press { keys: vec!["Backspace".into()] };
                        pane.line.waits.push_front(Step::Did(erase, None));
                    }
                    pane.copied = Some((answer.text, answer.truncated));
                }
                Err(problem) => pane.failed = Some((problem, true)),
            }
            pane.goes(asks);
        });
    }

    /// Scrolls by all that the wheel turned since the core scrolled last.
    fn rolls(&mut self, asks: &Asks) {
        if self.line.rolls {
            return;
        }
        let Some(frame_id) = self.frame.as_ref().map(|page| page.id.clone()) else { return };
        if self.line.is_past(&frame_id) {
            self.line.wheel = None;
        }
        let Some((x, y, at)) = self.line.wheel.take() else { return };
        self.line.rolls = true;
        let turn = self.line.turn;
        let input = Gesture::Scroll { x: x.clamp(-FAR, FAR), y: y.clamp(-FAR, FAR), at };
        let params = InputParams { thread_id: asks.thread, frame_id, input };
        asks.ask::<Self, Input>(params, move |pane, _, asks| {
            if pane.line.turn == turn {
                pane.line.rolls = false;
                pane.rolls(asks);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(x: f64, buttons: u32) -> Step {
        let at = Point { x, y: 0.0 };
        let gesture =
            Gesture::Pointer { action: PointerAction::Move, at, width: 300, height: 300, buttons: Some(buttons) };
        Step::Did(gesture, Some("page".into()))
    }

    #[test]
    fn what_is_typed_while_the_core_is_busy_goes_together_and_in_order() {
        let mut line = Line::default();
        for key in "bonjour".chars() {
            line.add(Step::Did(Gesture::Press { keys: vec![key.into()] }, None));
        }
        let Some(Step::Did(Gesture::Press { keys }, None)) = line.waits.pop_front() else { panic!("no keys") };
        assert_eq!((keys.concat().as_str(), line.waits.len()), ("bonjour", 0));
    }

    #[test]
    fn a_page_that_stayed_the_same_is_used_again_once_no_other_came() {
        let since = |ago| Some(("page".to_string(), Instant::now().checked_sub(ago).unwrap()));
        let mut line = Line { past: since(Duration::ZERO), ..Line::default() };
        assert!(line.is_past("page") && !line.is_past("the next one"));
        line.past = since(PATIENCE);
        assert!(!line.is_past("page"));
    }

    #[test]
    fn a_mouse_that_moved_again_goes_straight_to_where_it_is() {
        let mut line = Line::default();
        [moved(0.1, 0), moved(0.2, 0), moved(0.3, 1), moved(0.4, 1)].into_iter().for_each(|step| line.add(step));
        let went = line.waits.iter().filter_map(|step| match step {
            Step::Did(Gesture::Pointer { at, .. }, _) => Some(at.x),
            _ => None,
        });
        assert!(went.eq([0.2, 0.4]));
    }
}
