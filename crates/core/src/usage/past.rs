//! What was spent in a span of time: each day by model, and which conversations and projects spent the most.

use super::{
    Place, Spending, span, spender,
    sums::{Models, Ran, Sorted, Total, add, over, total},
};
use crate::{error::Result, projects};
use api::{
    ProjectId, ThreadId, Time,
    usage::{HistoryParams, Past, Project, Row, Spender},
};
use std::collections::{BTreeMap, BTreeSet, HashMap};

/// How many conversations each ranking has.
const RANKED: usize = 10;

/// The turns of a span, each counted once in its place, and once in its day if that place was asked for.
struct Counted {
    models: Models,
    days: Vec<Sorted>,
    places: Vec<Place>,
}

impl Spending<'_> {
    pub(super) fn past(&self, asked: HistoryParams) -> Result<Past> {
        let HistoryParams { edges, provider_id, project_id } = asked;
        let names: HashMap<_, _> =
            projects::names(self.db)?.into_iter().map(|(id, name, removed)| (id, (name, removed))).collect();
        let is_removed = |id| names.get(&id).is_none_or(|(_, removed)| *removed);
        let may_ask = !matches!(project_id, Some(Some(id)) if self.is_guest && is_removed(id));
        let is_asked = |place: &Place| may_ask && project_id.is_none_or(|project| project == place.project);
        let Counted { models, days, places } = self.counted(&edges, is_asked)?;

        let (ran, wanted) = (models.ran(&self.prices), provider_id.as_deref());
        let mut by_project = BTreeMap::<Option<ProjectId>, Total>::new();
        let mut incognito = Total::default();
        let mut spenders = vec![];
        for place in &places {
            let all = total(&ran, &place.sums, None);
            by_project.entry(place.project).or_default().join(all);
            if is_asked(place) {
                let total = if wanted.is_some() { total(&ran, &place.sums, wanted) } else { all };
                incognito.join(if place.is_incognito { total } else { Total::default() });
                spenders.extend(place.id.filter(|_| !(self.is_guest && place.is_gone)).map(|id| (id, total)));
            }
        }
        let projects = by_project.into_iter().filter_map(|(project_id, Total { turns, usage, .. })| {
            let removed = project_id.is_some_and(is_removed);
            let name = project_id.and_then(|id| Some(names.get(&id)?.0.clone()));
            (!(removed && self.is_guest)).then_some(Project { project_id, name, removed, turns, usage })
        });
        Ok(Past {
            rows: rows(&ran, &days, wanted),
            threads: self.ranked(spenders, wanted)?,
            projects: projects.collect(),
            pricing: self.prices.pricing(),
            incognito: incognito.usage,
            edges,
        })
    }

    fn counted(&self, edges: &[Time], is_asked: impl Fn(&Place) -> bool) -> Result<Counted> {
        let (from, until) = span(edges)?;
        let mut models = Models::default();
        let mut days = vec![Sorted::new(); edges.len() - 1];
        let mut places = self.places()?;
        // Those that are gone, and those a rewind holds apart, which can still come back.
        let mut nowhere = Place { is_gone: true, ..Place::default() };
        let mut day = 0;
        over(self.db, "finished >= ?1 AND finished < ?2 ORDER BY finished", (from, until), |turn| {
            while turn.at >= edges[day + 1] {
                day += 1;
            }
            let model = models.number(turn);
            let place = places.get_mut(turn.thread).unwrap_or(&mut nowhere);
            if self.hides(place) {
                return;
            }
            add(&mut place.sums, model, turn.used);
            if is_asked(place) {
                add(&mut days[day], model, turn.used);
            }
        })?;
        let places = places.into_values().chain([nowhere]).filter(|place| !place.sums.is_empty()).collect();
        Ok(Counted { models, days, places })
    }

    /// Those that are first by any of the measures a person can choose.
    fn ranked(&self, all: Vec<(ThreadId, Total)>, wanted: Option<&str>) -> Result<Vec<Spender>> {
        let measures: [fn(&Total) -> f64; 3] =
            [|total| total.usage.tokens() as f64, Total::cost, |total| total.turns as f64];
        let mut first = BTreeSet::new();
        for measure in measures {
            // There are many of them and few that count, so the rest is never put in order.
            let mut most = Vec::with_capacity(RANKED + 1);
            for (place, (_, total)) in all.iter().enumerate() {
                let much = measure(total);
                let at = most.partition_point(|(more, _)| *more >= much);
                if much > 0.0 && at < RANKED {
                    most.insert(at, (much, place));
                    most.truncate(RANKED);
                }
            }
            first.extend(most.into_iter().map(|(_, place)| place));
        }
        first.into_iter().map(|place| Ok(spender(self.thread(all[place].0)?, all[place].1, wanted))).collect()
    }
}

/// A row for each model that ran a turn on a day.
fn rows(ran: &[Ran], days: &[Sorted], wanted: Option<&str>) -> Vec<Row> {
    let mut rows = vec![];
    for (bucket, sums) in days.iter().enumerate() {
        for (sums, Ran { provider, model, quote }) in sums.iter().zip(ran) {
            if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == *provider) {
                let Total { usage, turns, reported, priced, estimated } = sums.priced(*quote);
                let (provider_id, model, price) = (provider.to_string(), model.map(Into::into), sums.price(*quote));
                rows.push(Row { bucket, provider_id, model, turns, reported, priced, estimated, usage, price });
            }
        }
    }
    rows
}
