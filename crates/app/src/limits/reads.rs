//! When what is left of each account is read again. A person sees it: each bar is grey while its account is asked, and
//! takes its colour once that one answered. Nobody is asked for what is not on the screen, nor while an answer is awaited.

use crate::{app::Order, ask::Ask, facts::Fact, store::News};
use api::{
    Problem, Time,
    accounts::{Quota, QuotaProgress, QuotaStatus, Quotas, QuotasParams},
};
use egui::{Context, Id};
use std::{
    collections::HashSet,
    sync::atomic::{AtomicU64, Ordering::Relaxed},
};
use web_time::{Duration, Instant};

/// How old what is on the screen gets before it is read again.
const EVERY: Duration = Duration::from_secs(60);
/// Turns end one after the other while agents work: one reading is for all of those.
const APART: Duration = Duration::from_secs(5);
/// How long it shows that a person asked, which is one turn of the sign: an answer may come at once.
const SHOWN: Duration = Duration::from_millis(900);
/// A provider opens a window again at that time, and says so a little after.
const AFTER: i64 = 1_000;

/// Where they are on the screen: what stays there is read again and again, and the figure at the foot of the list only
/// when something happened.
pub const FOOT: u8 = 1;
pub const PAGE: u8 = 2;
pub const CARD: u8 = 4;
pub const PINNED: u8 = 8;

/// What a bar shows of the reading it is of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Read,
    /// Its account did not answer the last time.
    Old,
    /// Its account is being asked.
    Waits,
}

/// The answers of a reading.
pub enum Heard {
    One(Box<QuotaProgress>),
    All(String, Result<Vec<Quota>, Problem>),
    /// The core took what a person changed of them, and says them all as they are since.
    Changed(Vec<Quota>),
}

/// The reading that is awaited.
struct Read {
    id: String,
    landed: HashSet<String>,
    /// A person changed something since it was asked. Its answers may be of before that, and all that it finds comes as an
    /// event too.
    is_past: bool,
}

#[derive(Default)]
pub struct Reads {
    now: Option<Read>,
    /// When the last one was over, which is when the core counts from, and when it was asked.
    asked: Option<(Instant, Time)>,
    /// Until when it shows that a person asked.
    held: Option<Instant>,
    /// Where they were on the screen the last time.
    sight: u8,
    front: Option<bool>,
    /// Something happened that changes them.
    wants: bool,
    /// It happened soon after a reading: the core gave that one again, and the next is to come though nobody asks.
    again: bool,
    /// Why the last reading failed. What was known before is still there.
    pub failed: Option<String>,
}

fn sight() -> Id {
    Id::unique("where the limits are in sight")
}

/// Says that they are drawn there.
pub fn see(ctx: &Context, place: u8) {
    ctx.data_mut(|data| *data.get_temp_mut_or_default::<u8>(sight()) |= place);
}

/// Where they were drawn since the last time this was asked.
pub fn seen(ctx: &Context) -> u8 {
    ctx.data_mut(|data| data.remove_temp::<u8>(sight())).unwrap_or_default()
}

/// Asks the providers once more, for a person.
pub const fn refresh() -> Order {
    Order::Limits
}

impl Reads {
    /// How what is said of this account is to be shown.
    pub fn state(&self, quota: &Quota) -> State {
        if self.waits(&quota.account_id) {
            State::Waits
        } else if quota.status == QuotaStatus::Ready && quota.error.is_none() {
            State::Read
        } else {
            State::Old
        }
    }

    /// Whether what is said of this account is of before.
    fn waits(&self, account: &str) -> bool {
        self.is_held() || self.now.as_ref().is_some_and(|read| !read.landed.contains(account))
    }

    pub fn is_busy(&self) -> bool {
        self.is_held() || self.now.is_some()
    }

    fn is_held(&self) -> bool {
        self.held.is_some_and(|until| Instant::now() < until)
    }

    /// A turn ended, which used some of them.
    pub const fn moved(&mut self) {
        self.wants = true;
    }

    /// Asks for all of them. The providers are hurried for a person alone, and never by a paired device.
    pub fn ask(&mut self, by_hand: bool, is_guest: bool) -> Ask {
        static LAST: AtomicU64 = AtomicU64::new(0);
        let id = format!("window-{}", LAST.fetch_add(1, Relaxed));
        self.again = self.wants && self.asked.is_some_and(|(at, _)| at.elapsed() < EVERY);
        self.now = Some(Read { id: id.clone(), landed: HashSet::new(), is_past: false });
        self.asked = Some((Instant::now(), Time::now()));
        self.wants = false;
        if by_hand {
            self.held = Some(Instant::now() + SHOWN);
        }
        let params = QuotasParams { refresh: by_hand && !is_guest, request_id: Some(id.clone()) };
        Ask::of::<Quotas>(params, move |answer| News::Limits(Heard::All(id.clone(), answer)))
    }

    /// After a frame: whether they are to be read now. `known` is nothing until the core said them once.
    pub fn is_due(&mut self, ctx: &Context, seen: u8, is_connected: bool, known: Option<&[Quota]>) -> bool {
        let front = ctx.input(|input| input.viewport().focused.unwrap_or(input.focused));
        let opened = seen & !self.sight & !FOOT != 0;
        let came_back = self.front == Some(false) && front;
        (self.sight, self.front) = (seen, Some(front));
        self.held = self.held.filter(|until| Instant::now() < *until);
        if let Some(until) = self.held {
            ctx.request_repaint_after(until - Instant::now());
        }
        if !is_connected {
            // Whoever comes to a core asks it for them, and nobody answers what was asked before.
            self.now = None;
        }
        let Some(known) = known.filter(|_| is_connected) else {
            // The first answer finds them still to be opened: the other accounts may keep it waiting.
            self.sight = 0;
            return false;
        };
        let (at, time) = *self.asked.get_or_insert_with(|| (Instant::now(), Time::now()));
        if seen == 0 || self.now.is_some() {
            return false;
        }
        let now = Time::now().0;
        let resets = || known.iter().flat_map(|quota| &quota.limits.windows).filter_map(|window| window.resets_at);
        let next = resets().map(|reset| reset.0 + AFTER).filter(|reset| *reset > time.0).min();
        self.wants |= came_back || next.is_some_and(|reset| reset <= now);
        if opened {
            return true;
        }
        let stays = (self.again || seen & !FOOT != 0).then_some(EVERY);
        let wait = if self.wants { Some(APART) } else { stays }.map(|wait| wait.saturating_sub(at.elapsed()));
        if wait == Some(Duration::ZERO) {
            return true;
        }
        let reset = next.and_then(|reset| u64::try_from(reset - now).ok()).map(Duration::from_millis);
        if let Some(wait) = wait.into_iter().chain(reset).min() {
            ctx.request_repaint_after(wait);
        }
        false
    }

    /// An account answered. Gives all that is known then.
    pub fn one(&mut self, known: Option<&Vec<Quota>>, one: QuotaProgress) -> Option<Fact> {
        let read = self.now.as_mut().filter(|read| read.id == one.request_id)?;
        read.landed.insert(one.quota.account_id.clone());
        if read.is_past {
            return None;
        }
        let mut all = known.cloned().unwrap_or_default();
        match all.iter_mut().find(|quota| quota.account_id == one.quota.account_id) {
            Some(quota) => *quota = one.quota,
            None => all.push(one.quota),
        }
        Some(Fact::of::<Quotas>(Ok(all)))
    }

    /// All of them did, or the core says why not. What was known stays when there is nothing better.
    pub fn all(&mut self, is_known: bool, id: &str, answer: Result<Vec<Quota>, Problem>) -> Option<Fact> {
        let read = self.now.take_if(|read| read.id == id)?;
        if let Some((over, _)) = &mut self.asked {
            *over = Instant::now();
        }
        self.failed = None;
        if read.is_past {
            return None;
        }
        self.failed = answer.as_ref().err().map(|problem| problem.message.clone()).filter(|_| is_known);
        self.failed.is_none().then(|| Fact::of::<Quotas>(answer))
    }

    /// A person changed something of them.
    pub fn changed(&mut self, all: Vec<Quota>) -> Fact {
        self.now.iter_mut().for_each(|read| read.is_past = true);
        Fact::of::<Quotas>(Ok(all))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use api::accounts::Window;

    fn quota(id: &str, used: f64, resets_at: Option<Time>) -> Quota {
        let window = Window {
            id: "weekly".into(),
            label: "Weekly".into(),
            used_percent: used,
            resets_at,
            duration_ms: None,
            primary: None,
            outside_percent: None,
        };
        let quota = serde_json::json!({
            "accountId": id, "providerId": "codex", "providerName": "Codex", "label": id, "enabled": true,
            "status": "ready", "checkedAt": null, "error": null, "windows": [window],
        });
        serde_json::from_value(quota).unwrap()
    }

    fn known(fact: Option<Fact>) -> Vec<Quota> {
        fact.unwrap().read::<Quotas>().unwrap().clone()
    }

    #[test]
    fn each_account_waits_until_it_answered_and_only_the_newest_reading_is_heard() {
        let mut reads = Reads::default();
        let mut all = vec![quota("a", 10.0, None), quota("b", 20.0, None)];
        assert!(!reads.waits("a") && !reads.is_busy());
        reads.ask(false, false);
        let first = reads.now.as_ref().unwrap().id.clone();
        assert!(reads.waits("a") && reads.waits("b") && reads.is_busy());
        let one = |id: &str, used| Box::new(QuotaProgress { request_id: id.into(), quota: quota("b", used, None) });
        all = known(reads.one(Some(&all), *one(&first, 50.0)));
        assert!(reads.waits("a") && !reads.waits("b"));
        assert_eq!(all.iter().map(|quota| quota.limits.windows[0].used_percent).collect::<Vec<_>>(), [10.0, 50.0]);
        reads.ask(false, false);
        assert!(reads.one(Some(&all), *one(&first, 60.0)).is_none() && reads.waits("b"));
        assert!(reads.all(true, &first, Ok(Vec::new())).is_none() && reads.is_busy());
        let second = reads.now.as_ref().unwrap().id.clone();
        assert_eq!(known(reads.all(true, &second, Ok(all))).len(), 2);
        assert!(!reads.is_busy());
        // One that fails says why, over what was known.
        reads.ask(false, false);
        let third = reads.now.as_ref().unwrap().id.clone();
        let problem = Problem { code: 1, message: "Busy".into(), data: None };
        assert!(reads.all(true, &third, Err(problem)).is_none());
        assert_eq!((reads.failed.as_deref(), reads.is_busy()), (Some("Busy"), false));
    }

    #[test]
    fn a_reading_from_before_a_change_of_a_person_does_not_undo_it() {
        let mut reads = Reads::default();
        let mut ask = || {
            reads.ask(false, false);
            reads.now.as_ref().unwrap().id.clone()
        };
        let (_, id) = (ask(), ask());
        let all = known(Some(reads.changed(vec![quota("a", 10.0, None)])));
        let one = QuotaProgress { request_id: id.clone(), quota: quota("a", 20.0, None) };
        assert!(reads.one(Some(&all), one).is_none() && !reads.waits("a"));
        assert!(reads.all(true, &id, Ok(Vec::new())).is_none() && !reads.is_busy());
        // Nor does it say that it failed, over what the change gave.
        reads.ask(false, false);
        let id = reads.now.as_ref().unwrap().id.clone();
        reads.changed(all.clone());
        let problem = Problem { code: 1, message: "Busy".into(), data: None };
        assert!(reads.all(true, &id, Err(problem)).is_none() && reads.failed.is_none() && !reads.is_busy());
        // The next one is asked after it.
        reads.ask(false, false);
        let next = reads.now.as_ref().unwrap().id.clone();
        assert_eq!(known(reads.all(true, &next, Ok(all))).len(), 1);
    }

    #[test]
    fn they_are_read_when_they_come_in_sight_and_when_something_moved_and_never_out_of_sight() {
        let ctx = Context::default();
        let focus = |focused| {
            let input = egui::RawInput { focused, ..Default::default() };
            let mut frame = ctx.run_ui(input, |_| {});
            frame.textures_delta.clear();
        };
        focus(true);
        let passed = Time(Time::now().0 - 90_000);
        let all = [quota("a", 10.0, Some(passed))];
        let mut reads = Reads::default();
        let due = |reads: &mut Reads, seen, ago: u64| {
            if let Some((at, time)) = &mut reads.asked {
                (*at, time.0) = (Instant::now() - Duration::from_secs(ago), Time::now().0 - ago as i64 * 1000);
            }
            let is_due = reads.is_due(&ctx, seen, true, Some(&all));
            if is_due {
                reads.ask(false, false);
                assert!(!reads.is_due(&ctx, seen | CARD, true, Some(&all)), "never two at once");
                (reads.now, reads.sight) = (None, seen);
            }
            is_due
        };
        assert!(!due(&mut reads, FOOT, 0), "the foot of the list is always there");
        assert!(!reads.is_due(&ctx, FOOT | PAGE, true, None), "the core did not say them yet");
        assert!(due(&mut reads, FOOT | PAGE, 0), "the page opens");
        assert!(!due(&mut reads, FOOT | PAGE, 30));
        assert!(due(&mut reads, FOOT | PAGE, 61), "it stays open");
        assert!(due(&mut reads, FOOT | PAGE | CARD, 1), "the card opens over it");
        // The account opens again after the last reading.
        assert!(!due(&mut reads, FOOT, 30) && due(&mut reads, FOOT, 100) && !due(&mut reads, FOOT, 30));
        reads.moved();
        assert!(!due(&mut reads, FOOT, 1), "another one was just read");
        assert!(due(&mut reads, FOOT, 6) && !due(&mut reads, FOOT, 6));
        assert!(
            due(&mut reads, FOOT, 61) && !due(&mut reads, FOOT, 61),
            "what the core had just read is read once more"
        );
        reads.moved();
        assert!(!due(&mut reads, 0, 1000), "nobody sees them");
        reads.wants = false;
        focus(false);
        assert!(!due(&mut reads, FOOT, 30));
        focus(true);
        assert!(due(&mut reads, FOOT, 30), "the window is in front again");
        // Without its core nothing is awaited, and whoever comes back to it asks by itself.
        reads.ask(false, false);
        assert!(!reads.is_due(&ctx, PAGE, false, Some(&all)) && !reads.is_busy());
    }
}
