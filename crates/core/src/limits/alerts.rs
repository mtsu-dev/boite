//! The shares left at which a person wants to hear of an account.

use super::{Haste, all, read};
use crate::{
    App,
    error::{Error, Result, log},
    gateway::quotas,
    push,
    store::{Db, Tx},
    timers::{self, Timer},
};
use api::{
    AccountId, Time,
    accounts::{Account, Period, Quota, QuotaAlert, QuotaStatus, QuotasUpdated, SetAlertParams, Window},
};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{collections::BTreeMap, str::FromStr, time::Duration};

const DOCUMENT: &str = "limits.alerts";
/// Nobody looks, so somebody has to: this often, while there is an alert.
const EVERY: Duration = Duration::from_secs(300);
/// How far above a share a window has to come back before that share is worth another word.
const BACK: f64 = 10.0;

type Alerts = BTreeMap<String, Alert>;
pub type Shares = BTreeMap<Period, Vec<u8>>;

#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
struct Alert {
    /// The highest share first.
    set: Shares,
    /// The lowest share told of each window, by its id, and when that window starts again.
    told: BTreeMap<String, (u8, Option<Time>)>,
}

impl Alert {
    /// The windows that fell to a share nobody was told of.
    fn fallen(&mut self, windows: &[Window], now: Time) -> Vec<(Period, u8, Window)> {
        let mut news = vec![];
        for window in windows.iter().filter(|window| window.resets_at.is_none_or(|at| at > now)) {
            let Some((period, set)) = period(window).and_then(|period| Some((period, self.set.get(&period)?))) else {
                continue;
            };
            let left = 100.0 - window.used_percent;
            let known = self
                .told
                .get(&window.id)
                .copied()
                .filter(|(share, reset)| reset.is_none_or(|at| at > now) && left < f64::from(*share) + BACK);
            let reached = set.iter().copied().filter(|share| left <= f64::from(*share)).min();
            match (reached, known) {
                (Some(share), known) if known.is_none_or(|(told, _)| share < told) => {
                    self.told.insert(window.id.clone(), (share, window.resets_at));
                    news.push((period, share, window.clone()));
                }
                (_, None) => drop(self.told.remove(&window.id)),
                (_, Some(_)) => {}
            }
        }
        news
    }
}

/// The names of the windows are those of each provider.
fn period(window: &Window) -> Option<Period> {
    let text = format!("{} {}", window.id, window.label).to_lowercase();
    // `7d`, `7 d`, `7-day`, but not `17d`.
    let lasts = |count: char, unit: char| {
        text.match_indices(count).any(|(at, _)| {
            let after = text[at + 1..].trim_start();
            !text[..at].ends_with(|c: char| c.is_alphanumeric() || c == '_')
                && after.strip_prefix('-').unwrap_or(after).starts_with(unit)
        })
    };
    let has = |words: &[&str]| words.iter().any(|word| text.contains(word));
    if has(&["week", "seven", "604800s"]) || lasts('7', 'd') {
        Some(Period::Weekly)
    } else if has(&["five", "rolling", "18000s"]) || lasts('5', 'h') {
        Some(Period::FiveHour)
    } else {
        None
    }
}

/// What a notification of an alert is called: the account without the address of its owner, and what the window is of.
pub fn title(alert: &QuotaAlert) -> String {
    let is_address = |word: &str| word.split_once('@').is_some_and(|(who, host)| !who.is_empty() && host.contains('.'));
    let parts = alert
        .label
        .split(" · ")
        .map(|part| part.split_whitespace().filter(|word| !is_address(word)).collect::<Vec<_>>().join(" "));
    let label = parts.filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" · ");
    let provider = &alert.provider_name;
    let name = match label {
        label if label.is_empty() => provider.clone(),
        label if label.contains(provider) => label,
        label => format!("{provider} · {label}"),
    };
    let parts = alert.window.label.split(" · ").filter(|part| {
        let part = part.to_lowercase();
        !["week", "hour", "seven"].iter().any(|word| part.contains(word)) && !part.starts_with(|c: char| c.is_numeric())
    });
    [&*name].into_iter().chain(parts).collect::<Vec<_>>().join(" · ")
}

pub fn set(tx: &mut Tx, asked: SetAlertParams) -> Result<Vec<Quota>> {
    let SetAlertParams { account_id, period, thresholds } = asked;
    let rows = all(tx, tx.app)?;
    let row = rows.iter().find(|row| row.account_id == account_id);
    let mut alerts: Alerts = tx.document(DOCUMENT)?;
    // One that is not there any more can still be turned off.
    if row.is_none() && !(thresholds.is_empty() && alerts.contains_key(&account_id)) {
        let what = if is_pooled(&account_id) {
            "is not an entry the gateway reports now"
        } else {
            tx.get::<Account>(AccountId::from_str(&account_id).map_err(|_| Error::missing("account", &account_id))?)?;
            "has no row in quotas.list now"
        };
        let data = json!({ "field": "accountId", "expected": "an accountId quotas.list returns" });
        return Err(Error::Wrong(format!("quotas.alert accountId {account_id} {what}"), data));
    }
    let alert = alerts.entry(account_id.clone()).or_default();
    alert.set.insert(period, thresholds);
    alert.set.retain(|_, shares| !shares.is_empty());
    alert.told.clear();
    // Whoever sets it sees how things stand now.
    alert.fallen(row.map_or(&[][..], |row| &row.limits.windows), tx.now);
    alerts.retain(|_, alert| !alert.set.is_empty());
    tx.put_document(DOCUMENT, &alerts)?;
    if !alerts.is_empty() {
        timers::set(tx, &Timer::Limits, tx.now + EVERY)?;
    }
    let rows = all(tx, tx.app)?;
    tx.emit(&QuotasUpdated(rows.clone()));
    Ok(rows)
}

/// When a window starts again of which the Boite before this one told.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Told {
    resets_at: Option<Time>,
}

/// The shares that a person set there, and those that they heard of, each by its account, its window and the share, on a
/// line each. They come under what was set here, but for the accounts that `moved` there.
pub fn take_over(
    tx: &mut Tx,
    set: BTreeMap<String, Shares>,
    told: BTreeMap<String, Told>,
    moved: &[&str],
) -> Result<()> {
    let mut alerts: Alerts = tx.document(DOCUMENT)?;
    alerts.retain(|account, _| !moved.contains(&&**account));
    for (account, mut set) in set {
        set.values_mut().for_each(|shares| shares.sort_unstable_by(|one, other| other.cmp(one)));
        alerts.entry(account).or_insert(Alert { set, ..Alert::default() });
    }
    for (name, Told { resets_at }) in told {
        let parts = name.splitn(3, '\n').collect::<Vec<_>>();
        let [account, window, share] = parts[..] else { continue };
        if let (Some(alert), Ok(share)) = (alerts.get_mut(account), share.parse()) {
            let known = alert.told.entry(window.into()).or_insert((share, resets_at));
            known.0 = known.0.min(share);
        }
    }
    tx.put_document(DOCUMENT, &alerts)?;
    if alerts.is_empty() { Ok(()) } else { timers::set(tx, &Timer::Limits, tx.now + EVERY) }
}

pub fn show(db: &Db, rows: &mut [Quota]) -> Result<()> {
    let mut alerts: Alerts = db.document(DOCUMENT)?;
    for row in rows {
        row.alerts = alerts.remove(&row.account_id).map(|alert| alert.set);
    }
    Ok(())
}

/// Tells of what fell since the last time.
pub fn review(tx: &mut Tx, rows: &[Quota]) -> Result<()> {
    let before: Alerts = tx.document(DOCUMENT)?;
    let mut alerts = before.clone();
    let mut news = vec![];
    for row in rows.iter().filter(|row| row.status == QuotaStatus::Ready && row.error.is_none()) {
        let Some(alert) = alerts.get_mut(&row.account_id) else { continue };
        news.extend(alert.fallen(&row.limits.windows, tx.now).into_iter().map(|(period, threshold, window)| {
            QuotaAlert {
                account_id: row.account_id.clone(),
                provider_id: row.provider_id.clone(),
                provider_name: row.provider_name.clone(),
                label: if row.label.is_empty() { row.provider_name.clone() } else { row.label.clone() },
                period,
                threshold,
                window,
                at: tx.now,
            }
        }));
    }
    if alerts != before {
        tx.put_document(DOCUMENT, &alerts)?;
    }
    for alert in news {
        push::limit(tx, &alert)?;
        tx.emit(&alert);
    }
    Ok(())
}

/// What was told of an account was of another login. With `gone`, nobody wants to hear of it any more.
pub fn forget(tx: &mut Tx, account: &str, gone: bool) -> Result<()> {
    let mut alerts: Alerts = tx.document(DOCUMENT)?;
    let Some(alert) = alerts.get_mut(account) else { return Ok(()) };
    alert.told.clear();
    if gone {
        alerts.remove(account);
    }
    tx.put_document(DOCUMENT, &alerts)
}

/// Whether it is one of those of a gateway.
fn is_pooled(account: &str) -> bool {
    account.starts_with("proxy:")
}

/// Reads what somebody wants to hear of, and nothing else: an agent may have to start for it.
async fn watch(app: &'static App, alerts: Alerts) -> Result<()> {
    if alerts.keys().any(|account| is_pooled(account)) {
        quotas::read(app, Haste::Look).await?;
    }
    if app.read(|view| quotas::rows(view))?.is_some() {
        return Ok(());
    }
    let accounts = app.read(|view| view.rows::<Account>("ORDER BY rowid", []))?;
    for account in accounts.iter().filter(|account| alerts.contains_key(&account.id.to_string())) {
        read(app, account, Haste::Look).await?;
    }
    Ok(())
}

/// Looks by itself, for as long as there is an alert.
pub fn due(tx: &mut Tx) -> Result<()> {
    let alerts: Alerts = tx.document(DOCUMENT)?;
    if alerts.is_empty() {
        return Ok(());
    }
    tx.then(|app| {
        tokio::spawn(async move {
            if let Err(error) = watch(app, alerts).await {
                log!("limits: {error:?}");
            }
        });
    });
    timers::set(tx, &Timer::Limits, tx.now + EVERY)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn window(id: &str, label: &str, used_percent: f64, resets_at: i64) -> Window {
        let resets_at = Some(Time(resets_at));
        Window { id: id.into(), label: label.into(), used_percent, resets_at, primary: None, outside_percent: None }
    }

    #[test]
    fn a_window_is_of_a_period_by_its_name() {
        for (id, label, is) in [
            ("primary", "5 hours", Some(Period::FiveHour)),
            ("secondary", "Weekly", Some(Period::Weekly)),
            ("seven_day_opus", "seven day opus", Some(Period::Weekly)),
            ("rolling", "", Some(Period::FiveHour)),
            ("a", "7-day", Some(Period::Weekly)),
            ("a", "17d", None),
            ("primary", "Monthly", None),
        ] {
            assert_eq!(period(&window(id, label, 0.0, 9)), is, "{id} {label}");
        }
    }

    #[test]
    fn a_share_is_told_once_until_the_window_starts_again() {
        let mut alert = Alert { set: [(Period::Weekly, vec![50, 20, 5])].into(), ..Alert::default() };
        let mut told = |used, resets, now| {
            let fallen =
                alert.fallen(&[window("w", "Weekly", used, resets), window("s", "Session", 99.0, 9)], Time(now));
            fallen.into_iter().map(|(_, share, _)| share).collect::<Vec<_>>()
        };
        assert_eq!(told(40.0, 100, 1), [0u8; 0]);
        assert_eq!(told(85.0, 100, 2), [20], "the lowest alone");
        assert_eq!(told(86.0, 100, 3), [0u8; 0]);
        assert_eq!(told(55.0, 100, 4), [50], "it went well back above 20");
        assert_eq!(told(96.0, 100, 5), [5]);
        assert_eq!(told(96.0, 100, 101), [0u8; 0], "it is over");
        assert_eq!(told(80.0, 200, 102), [20], "the next one");
    }
}
