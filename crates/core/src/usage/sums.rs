//! What turns used, added up: by what ran them, since each model has its own price.

use crate::{error::Result, prices::Table, store::Db};
use api::{Time, turns::Usage, usage::Price};
use rusqlite::Params;

/// What some turns of one model used.
#[derive(Clone, Default)]
pub(super) struct Sums {
    pub(super) usage: Usage,
    pub(super) turns: u64,
    /// How many of them said what they used, and how many of these what it cost.
    reported: u64,
    priced: u64,
    estimated: u64,
    /// What those cost that counted no token.
    tokenless: f64,
}

impl Sums {
    pub(super) fn add(&mut self, used: Option<Usage>) {
        self.turns += 1;
        let Some(used) = used else { return };
        self.reported += 1;
        let is_sure = used.buckets.is_some();
        self.estimated += u64::from(!is_sure);
        self.usage = self.usage + used;
        if let Some(cost) = used.cost_usd_equivalent {
            self.priced += 1;
            self.tokenless += if is_sure && used.tokens() == 0 { cost } else { 0.0 };
        }
    }

    /// The public price when there is one, so that all agents are counted alike. Else what the agent said.
    pub(super) fn priced(&self, prices: &Table, model: Option<&str>) -> (Total, Option<Price>) {
        let Self { mut usage, turns, reported, mut priced, estimated, tokenless } = self.clone();
        let quote = model.filter(|_| reported > 0).and_then(|model| prices.cost(model, &usage));
        if let Some((cost, _)) = &quote {
            usage.cost_usd_equivalent = Some(cost + tokenless);
            priced = reported;
        }
        (Total { usage, turns, reported, priced, estimated }, quote.map(|(_, price)| price))
    }
}

/// What turns of any model used and cost.
#[derive(Clone, Copy, Default)]
pub(super) struct Total {
    pub(super) usage: Usage,
    pub(super) turns: u64,
    pub(super) reported: u64,
    pub(super) priced: u64,
    pub(super) estimated: u64,
}

impl Total {
    pub(super) fn join(&mut self, other: Self) {
        self.usage = self.usage + other.usage;
        self.turns += other.turns;
        self.reported += other.reported;
        self.priced += other.priced;
        self.estimated += other.estimated;
    }

    pub(super) fn cost(&self) -> f64 {
        self.usage.cost_usd_equivalent.unwrap_or(0.0)
    }
}

/// What ran the turns. There are few of them, so each has a number, and sums are a list with one place for each.
#[derive(Default)]
pub(super) struct Models(pub(super) Vec<(String, Option<String>)>);

pub(super) type Sorted = Vec<Sums>;

impl Models {
    pub(super) fn number(&mut self, turn: &Over) -> usize {
        let is_it =
            |(provider, model): &(String, Option<String>)| provider == turn.provider && model.as_deref() == turn.model;
        self.0.iter().position(is_it).unwrap_or_else(|| {
            self.0.push((turn.provider.into(), turn.model.map(Into::into)));
            self.0.len() - 1
        })
    }
}

pub(super) fn add(sums: &mut Sorted, model: usize, used: Option<Usage>) {
    if sums.len() <= model {
        sums.resize(model + 1, Sums::default());
    }
    sums[model].add(used);
}

/// A turn that is over, as the index has it.
pub(super) struct Over<'a> {
    pub(super) at: Time,
    /// The one it counts in, also after a rewind took it out. Empty once that is gone.
    pub(super) thread: &'a str,
    pub(super) provider: &'a str,
    pub(super) model: Option<&'a str>,
    pub(super) used: Option<Usage>,
}

/// Each turn that is over, of those a condition selects.
pub(super) fn over(db: &Db, which: &str, params: impl Params, mut tell: impl FnMut(&Over)) -> Result<()> {
    let sql = format!(
        "SELECT finished, thread, provider, model, input, output, cached, wrote, kept, cost, sure FROM turns
          WHERE finished IS NOT NULL AND {which}"
    );
    let read = |row: &rusqlite::Row| {
        let count = |place| row.get(place).map(i64::cast_unsigned);
        let used = row.get::<_, Option<i64>>(4)?.map(|input| -> rusqlite::Result<_> {
            Ok(Usage {
                input_tokens: input.cast_unsigned(),
                output_tokens: count(5)?,
                cache_read_tokens: count(6)?,
                cache_write_tokens: count(7)?,
                cache_write_hour_tokens: row.get::<_, Option<i64>>(8)?.map(i64::cast_unsigned),
                cost_usd_equivalent: row.get(9)?,
                buckets: row.get(10)?,
            })
        });
        tell(&Over {
            at: row.get(0)?,
            thread: row.get_ref(1)?.as_str_or_null()?.unwrap_or_default().trim_start_matches("out:"),
            provider: row.get_ref(2)?.as_str()?,
            model: row.get_ref(3)?.as_str_or_null()?,
            used: used.transpose()?,
        });
        Ok(())
    };
    db.all(&sql, params, read).map(drop)
}
