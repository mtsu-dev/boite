//! What turns used, added up: by what ran them, since each model has its own price.

use crate::{
    error::Result,
    prices::{Quote, Table},
    store::Db,
};
use api::{Time, turns::Usage, usage::Price};
use rusqlite::{Params, Row};

/// What some turns of one model used.
#[derive(Clone, Copy, Default)]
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
    pub(super) fn priced(&self, quote: Option<Quote>) -> Total {
        let Self { mut usage, turns, reported, mut priced, estimated, tokenless } = *self;
        if let Some(quote) = quote.filter(|_| reported > 0) {
            usage.cost_usd_equivalent = Some(quote.cost(&usage) + tokenless);
            priced = reported;
        }
        Total { usage, turns, reported, priced, estimated }
    }

    /// That public price.
    pub(super) fn price(&self, quote: Option<Quote>) -> Option<Price> {
        quote.filter(|_| self.reported > 0).map(|quote| quote.price(&self.usage))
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
pub(super) struct Models(Vec<(String, Option<String>)>);

pub(super) type Sorted = Vec<Sums>;

/// One of them, and its public price if it has one: looked up once, and not for each sum.
pub(super) struct Ran<'a> {
    pub(super) provider: &'a str,
    pub(super) model: Option<&'a str>,
    pub(super) quote: Option<Quote<'a>>,
}

impl Models {
    pub(super) fn number(&mut self, turn: &Over) -> usize {
        let is_it =
            |(provider, model): &(String, Option<String>)| provider == turn.provider && model.as_deref() == turn.model;
        self.0.iter().position(is_it).unwrap_or_else(|| {
            self.0.push((turn.provider.into(), turn.model.map(Into::into)));
            self.0.len() - 1
        })
    }

    pub(super) fn ran<'a>(&'a self, prices: &'a Table) -> Vec<Ran<'a>> {
        let ran = |(provider, model): &'a (String, Option<String>)| {
            let model = model.as_deref();
            Ran { provider, model, quote: model.and_then(|model| prices.quote(model)) }
        };
        self.0.iter().map(ran).collect()
    }
}

/// All together, or what one provider ran of it.
pub(super) fn total(ran: &[Ran], sums: &Sorted, wanted: Option<&str>) -> Total {
    let mut total = Total::default();
    for (sums, ran) in sums.iter().zip(ran) {
        if sums.turns > 0 && wanted.is_none_or(|wanted| wanted == ran.provider) {
            total.join(sums.priced(ran.quote));
        }
    }
    total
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
    each(db, "thread, finished, provider, model", which, params, |row, used| {
        tell(&Over {
            at: row.get(8)?,
            thread: counts_in(row)?,
            provider: row.get_ref(9)?.as_str()?,
            model: row.get_ref(10)?.as_str_or_null()?,
            used,
        });
        Ok(())
    })
}

/// What each of them used, and in which conversation. The totals read every turn there is, so they ask for no more.
pub(super) fn used(db: &Db, which: &str, params: impl Params, mut tell: impl FnMut(&str, Usage)) -> Result<()> {
    each(db, "thread", which, params, |row, used| {
        tell(counts_in(row)?, used.unwrap_or_default());
        Ok(())
    })
}

/// The conversation of a turn, also after a rewind took it out of there.
fn counts_in<'a>(row: &'a Row) -> rusqlite::Result<&'a str> {
    Ok(row.get_ref(7)?.as_str_or_null()?.unwrap_or_default().trim_start_matches("out:"))
}

fn each(
    db: &Db,
    also: &str,
    which: &str,
    params: impl Params,
    mut tell: impl FnMut(&Row, Option<Usage>) -> rusqlite::Result<()>,
) -> Result<()> {
    let sql = format!(
        "SELECT input, output, cached, wrote, kept, cost, sure, {also} FROM turns
          WHERE finished IS NOT NULL AND {which}"
    );
    let read = |row: &Row| {
        let count = |place| row.get(place).map(i64::cast_unsigned);
        let used = row.get::<_, Option<i64>>(0)?.map(|input| -> rusqlite::Result<_> {
            Ok(Usage {
                input_tokens: input.cast_unsigned(),
                output_tokens: count(1)?,
                cache_read_tokens: count(2)?,
                cache_write_tokens: count(3)?,
                cache_write_hour_tokens: row.get::<_, Option<i64>>(4)?.map(i64::cast_unsigned),
                cost_usd_equivalent: row.get(5)?,
                buckets: row.get(6)?,
            })
        });
        tell(row, used.transpose()?)
    };
    db.all(&sql, params, read).map(drop)
}
