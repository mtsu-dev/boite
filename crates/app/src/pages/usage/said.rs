//! The sentences of the page, which count and agree.

use super::{
    Measure,
    sums::{ModelSum, Sum, tokens},
};
use crate::{texts::Text, words::Words};

const NO_TURN: Text = Text("No turn yet", "Aucun tour pour l'instant");
const NO_TOKENS: Text = Text(
    "The agent reported no tokens for these turns, so they have no cost.",
    "L'agent n'a rapporté aucun jeton pour ces tours\u{a0}: ils n'ont pas de coût.",
);
const ITS_COST: Text = Text(
    "No public rate matches this model, so the cost is the one its agent reported.",
    "Aucun tarif public ne correspond à ce modèle\u{a0}: le coût est celui que son agent a rapporté.",
);
const NO_RATE: Text = Text(
    "No public rate matches this model and its agent reported no cost.",
    "Aucun tarif public ne correspond à ce modèle et son agent n'a rapporté aucun coût.",
);

impl Words {
    pub fn turns(&self, turns: u64) -> String {
        let (count, many) = (self.measured(Measure::Turns, turns as f64), if turns == 1 { "" } else { "s" });
        self.either(format!("{count} turn{many}"), format!("{count} tour{many}"))
    }

    /// How many of the turns the total counts.
    pub fn measure_of(&self, measure: Measure, counted: u64, turns: u64) -> String {
        let count = |count: u64| self.measured(Measure::Turns, count as f64);
        let (counted, all, many) = (count(counted), count(turns), if turns == 1 { "" } else { "s" });
        let (english, french) = match measure {
            Measure::Cost => ("priced", "chiffré"),
            _ => ("measured", "mesuré"),
        };
        self.either(
            format!("{counted} / {all} turn{many} {english}"),
            format!("{counted} / {all} tour{many} {french}{many}"),
        )
    }

    /// The line under the total: each fact once, without the price where the total is the price.
    pub fn spent(&self, sum: &Sum, measure: Measure) -> String {
        if sum.turns == 0 {
            return self.say(NO_TURN).into();
        }
        let turns = self.turns(sum.turns);
        if sum.reported == 0 {
            return self
                .either(format!("{turns} · Usage not reported"), format!("{turns} · Consommation non rapportée"));
        }
        let used = self.short(tokens(&sum.usage));
        let said = self.either(format!("{turns} · {used} tokens"), format!("{turns} · {used} jetons"));
        let cost = sum.said(self, Measure::Cost);
        match measure {
            Measure::Cost => said,
            _ if sum.priced == 0 => format!("{said} · {cost}"),
            _ => self.either(format!("{said} · {cost} at API rates"), format!("{said} · {cost} au tarif API")),
        }
    }

    /// The turns of an agent over the period, then those that the measure misses.
    pub fn counted_turns(&self, sum: &Sum, measure: Measure, days: u16) -> String {
        let turns = self.turns(sum.turns);
        let said = self.either(format!("{turns} in {days} days"), format!("{turns} en {days} jours"));
        let counted = sum.counted(measure);
        if counted == 0 || counted == sum.turns {
            return said;
        }
        let gap = self.measured(Measure::Turns, (sum.turns - counted) as f64);
        match measure {
            Measure::Cost => self.either(format!("{said} · {gap} with no price"), format!("{said} · {gap} sans prix")),
            _ => self
                .either(format!("{said} · {gap} with no token count"), format!("{said} · {gap} sans nombre de jetons")),
        }
    }

    /// Where the cost of a model comes from, then what its cache was read and written for.
    pub fn price_note(&self, one: &ModelSum) -> String {
        let (sum, usage) = (&one.sum, &one.sum.usage);
        if sum.reported == 0 && sum.priced == 0 {
            return self.say(NO_TOKENS).into();
        }
        let has_cache = usage.cache_read_tokens + usage.cache_write_tokens > 0;
        let [read, wrote] = [usage.cache_read_tokens, usage.cache_write_tokens].map(|count| self.short(count));
        let Some(price) = &one.price else {
            let why = self.say(if sum.priced > 0 { ITS_COST } else { NO_RATE });
            let cache = self.either(
                format!(" Cache: {read} read, {wrote} written."),
                format!(" Cache\u{a0}: {read} lus, {wrote} écrits."),
            );
            return if has_cache { format!("{why}{cache}") } else { why.into() };
        };
        let (rates, model) = (&price.rates, &price.model);
        let [input, output, reads, writes] =
            [rates.input, rates.output, rates.cache_read, rates.cache_write].map(|rate| self.rate(rate));
        let said = self.either(
            format!("Public API rates of {model}, per million tokens: input {input}, output {output}, cache read {reads}, cache write {writes}."),
            format!("Tarif API public de {model}, par million de jetons\u{a0}: entrée {input}, sortie {output}, lecture du cache {reads}, écriture du cache {writes}."),
        );
        if !has_cache {
            return said;
        }
        let cost = |count: u64, rate: f64| self.measured(Measure::Cost, count as f64 * rate / 1e6);
        let read_cost = cost(usage.cache_read_tokens, rates.cache_read);
        let write_cost = cost(usage.cache_write_tokens, rates.cache_write);
        let cache = self.either(
            format!(" Cache: {read} read ({read_cost}), {wrote} written ({write_cost})."),
            format!(" Cache\u{a0}: {read} lus ({read_cost}), {wrote} écrits ({write_cost})."),
        );
        said + &cache
    }
}
