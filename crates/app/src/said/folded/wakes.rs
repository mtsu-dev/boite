//! The times an agent woke and had nothing for the person: a line for each, and one for those that follow one another.

use super::{Shape, Shapes};
use crate::{
    runs::Fold,
    said::checked::{Row, Times, summary},
    store::Conversation,
    times::local,
};
use api::{TurnId, messages::Role};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

/// A time that the agent woke and had nothing for the person.
pub(super) struct Wake {
    pub turn: TurnId,
    /// Its messages, without those that are news of their own.
    pub items: Vec<usize>,
    pub reason: String,
}

impl Shapes {
    pub(super) fn checks(&mut self, open: &Conversation, folds: &HashSet<Fold>, wakes: &HashMap<TurnId, Wake>) {
        for run in self.runs(open, wakes) {
            let members: Rc<[TurnId]> = run.iter().map(|wake| wake.turn).collect();
            let is_series = run.len() > 1;
            let is_unfolded = !is_series || members.iter().any(|turn| folds.contains(&Fold::Series(*turn)));
            let is_open = |wake: &Wake| is_unfolded && folds.contains(&Fold::Quiet(wake.turn));
            for wake in run.iter().filter(|wake| !is_open(wake)) {
                self.hide(open, wake);
                let series = members.iter().filter(|_| !is_unfolded).map(|turn| Fold::Series(*turn));
                self.closed.insert(wake.turn, series.chain([Fold::Quiet(wake.turn)]).collect());
            }
            if is_series {
                self.series.extend(members.iter().map(|turn| (*turn, members.clone())));
                let row = self.series_row(open, &run, is_unfolded);
                self.stand(&run, row, is_open(run[0]));
            }
            for wake in run.iter().filter(|_| is_unfolded) {
                let row = self.row(open, wake, is_open(wake));
                self.stand(&[wake], row, is_open(wake));
            }
        }
    }

    /// Puts a line over the first message of a run.
    fn stand(&mut self, run: &[&Wake], row: Row, is_open: bool) {
        let first = run[0].items[0];
        self.shapes[first] = Shape::Quiet { open: is_open };
        self.rows.entry(first).or_default().push(row);
    }

    /// The wakes that follow one another with nothing between them.
    fn runs<'a>(&self, open: &Conversation, wakes: &'a HashMap<TurnId, Wake>) -> Vec<Vec<&'a Wake>> {
        let (mut runs, mut met): (Vec<Vec<&Wake>>, _) = (Vec::new(), HashSet::new());
        let mut goes_on = false;
        for (item, message) in open.messages.iter().enumerate().filter(|(item, _)| self.shows(*item)) {
            let turn = message.head.turn_id;
            let Some(wake) = wakes.get(&turn).filter(|wake| wake.items.contains(&item)) else {
                goes_on = false;
                continue;
            };
            if !met.insert(turn) {
                // One whose messages go on after those of another ends the run.
                goes_on &= runs.last().and_then(|run| run.last()).is_some_and(|last| last.turn == turn);
            } else if let Some(run) = runs.last_mut().filter(|_| goes_on) {
                run.push(wake);
            } else {
                runs.push(vec![wake]);
                goes_on = true;
            }
        }
        runs
    }

    /// Its line says what it summarized on the way.
    fn hide(&mut self, open: &Conversation, wake: &Wake) {
        let own = wake.items.iter().map(|item| &open.messages[*item]);
        let own = own.filter(|message| message.head.role == Role::Assistant).flat_map(|message| &message.parts);
        let own: Vec<_> = own.filter_map(summary).collect();
        self.under.entry(wake.turn).or_default().summaries.splice(0..0, own);
        wake.items.iter().for_each(|item| self.shapes[*item] = Shape::Gone);
    }

    fn row(&self, open: &Conversation, wake: &Wake, is_open: bool) -> Row {
        let summaries = self.under(wake.turn).filter(|_| !is_open).map(|under| under.summaries.clone());
        Row {
            fold: Fold::Quiet(wake.turn),
            is_open,
            reason: wake.reason.clone(),
            times: Times::Once,
            at: open.messages[wake.items[0]].head.created_at.0,
            is_dated: true,
            summaries: summaries.unwrap_or_default(),
        }
    }

    fn series_row(&self, open: &Conversation, run: &[&Wake], is_open: bool) -> Row {
        let last = run[run.len() - 1];
        let is_same = run.iter().all(|wake| wake.reason == last.reason);
        let its = run.iter().filter(|_| !is_open).filter_map(|wake| self.under(wake.turn));
        let [first, at] = [run[0], last].map(|wake| open.messages[wake.items[0]].head.created_at);
        Row {
            fold: Fold::Series(run[0].turn),
            is_open,
            reason: last.reason.clone(),
            times: if is_same { Times::Same(run.len()) } else { Times::Last(run.len()) },
            at: at.0,
            // Past midnight, the time of the last one is under its own day.
            is_dated: !is_open || local(first).date_naive() == local(at).date_naive(),
            summaries: its.flat_map(|under| under.summaries.iter().copied()).collect(),
        }
    }
}
