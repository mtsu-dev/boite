//! What was spent in a span of time: each day by model, and which conversations and projects spent the most.

use super::{
    Place, Spending, span, spender,
    sums::{Models, Sorted, Total, add, over},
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

        let wanted = provider_id.as_deref();
        let mut by_project = BTreeMap::<Option<ProjectId>, Total>::new();
        let mut incognito = Total::default();
        let mut spenders = vec![];
        for place in &places {
            by_project.entry(place.project).or_default().join(self.total(&models, &place.sums, None));
            if is_asked(place) {
                let total = self.total(&models, &place.sums, wanted);
                incognito.join(if place.is_incognito { total } else { Total::default() });
                spenders.extend(place.id.filter(|_| !(self.is_guest && place.is_deleted)).map(|id| (id, total)));
            }
        }
        let projects = by_project.into_iter().filter_map(|(project_id, Total { turns, usage, .. })| {
            let removed = project_id.is_some_and(is_removed);
            let name = project_id.and_then(|id| Some(names.get(&id)?.0.clone()));
            (!(removed && self.is_guest)).then_some(Project { project_id, name, removed, turns, usage })
        });
        Ok(Past {
            rows: self.rows(&models, &days, wanted),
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
        let mut nowhere = Place { is_deleted: true, ..Place::default() };
        let mut day = 0;
        over(self.db, "finished >= ?1 AND finished < ?2 ORDER BY finished", (from, until), |turn| {
            while turn.at >= edges[day + 1] {
                day += 1;
            }
            let model = models.number(turn);
            let place = places.get_mut(turn.thread).unwrap_or(&mut nowhere);
            add(&mut place.sums, model, turn.used);
            if is_asked(place) {
                add(&mut days[day], model, turn.used);
            }
        })?;
        let places = places.into_values().chain([nowhere]).filter(|place| !place.sums.is_empty()).collect();
        Ok(Counted { models, days, places })
    }

    /// A row for each model that ran a turn on a day.
    fn rows(&self, models: &Models, days: &[Sorted], wanted: Option<&str>) -> Vec<Row> {
        let mut rows = vec![];
        for (bucket, sums) in days.iter().enumerate() {
            for (sums, (provider, model)) in sums.iter().zip(&models.0) {
                if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == provider) {
                    let (Total { usage, turns, reported, priced, estimated }, price) =
                        sums.priced(&self.prices, model.as_deref());
                    let (provider_id, model) = (provider.clone(), model.clone());
                    rows.push(Row { bucket, provider_id, model, turns, reported, priced, estimated, usage, price });
                }
            }
        }
        rows
    }

    /// All together, or what one provider ran of it.
    pub(super) fn total(&self, models: &Models, sums: &Sorted, wanted: Option<&str>) -> Total {
        let mut total = Total::default();
        for (sums, (provider, model)) in sums.iter().zip(&models.0) {
            if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == provider) {
                total.join(sums.priced(&self.prices, model.as_deref()).0);
            }
        }
        total
    }

    /// Those that are first by any of the measures a person can choose.
    fn ranked(&self, all: Vec<(ThreadId, Total)>, wanted: Option<&str>) -> Result<Vec<Spender>> {
        let measures: [fn(&Total) -> f64; 3] =
            [|total| total.usage.tokens() as f64, Total::cost, |total| total.turns as f64];
        let mut first = BTreeSet::new();
        for measure in measures {
            let mut order: Vec<_> = (0..all.len()).filter(|place| measure(&all[*place].1) > 0.0).collect();
            order.sort_by(|one, other| measure(&all[*other].1).total_cmp(&measure(&all[*one].1)));
            first.extend(order.into_iter().take(RANKED));
        }
        first.into_iter().map(|place| Ok(spender(self.thread(all[place].0)?, all[place].1, wanted))).collect()
    }
}
