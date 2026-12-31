//! The steps of an update in their order, on the side of the window. What takes a while is done elsewhere.

use super::{
    Found, Heard, Moved, Phase, Source, State, Step, Why, allowed, channel,
    release::{self, Offer},
    shelf::Shelf,
    stop::{Gate, stop},
};
use crate::{
    desk::{Desk, Wish},
    link::Link,
    store::News,
};
use api::{
    Time,
    update::{AppStatus, Channel, Report, ReportParams},
};
use std::{path::PathBuf, sync::Arc, thread, time::Duration};

/// It looks again by itself after this long, and when a person comes back to the window after that long.
const EVERY: Duration = Duration::from_secs(6 * 60 * 60);
const BACK: Duration = Duration::from_secs(15 * 60);
/// The core passes on each word of how much is here to every window of its owner.
const TICK: Duration = Duration::from_secs(1);

pub struct Updater {
    folder: PathBuf,
    source: Source,
    gate: Arc<Gate>,
    pub state: State,
    /// What is newer, once it is known.
    offer: Option<Offer>,
    /// How many bytes of it are here, when all of them are and they are signed.
    ready: Option<u64>,
    /// Another machine asked for this version: it is installed as soon as it is here.
    wanted: Option<String>,
    /// It tried by itself a moment ago, and the core was at something that the window does not see: a side question, or
    /// what an agent left running.
    tried: bool,
    /// What the core of this computer was told of it last, and when.
    told: Option<(AppStatus, Time)>,
    /// When it looked last, whatever came of that.
    looked: Option<Time>,
}

impl Updater {
    /// Nothing when nobody but the person who built this program has the next one.
    pub fn new(desk: &Desk) -> Option<Self> {
        let source = desk.source.clone()?;
        // Of the core that came before, and of this one.
        let is_new = !["journal.db", "boite.db"].iter().any(|journal| desk.folder.join(journal).exists());
        let (channel, moved): (Channel, Option<Moved>) = channel::settle(&desk.folder, &source.version, is_new);
        let (ready, why) = Shelf::of(&desk.folder).find(&source);
        let (offer, ready) = ready.unzip();
        let state = State {
            phase: if ready.is_some() { Phase::Ready } else { Phase::Idle },
            current: source.version.clone(),
            version: offer.as_ref().map(|offer: &Offer| offer.version.clone()),
            channel,
            received: 0,
            total: ready,
            why,
            checked: None,
            moved,
        };
        Some(Self {
            folder: desk.folder.clone(),
            source,
            gate: desk.gate.clone(),
            state,
            offer,
            ready,
            wanted: None,
            tried: false,
            told: None,
            looked: None,
        })
    }

    /// Has the window look from time to time.
    pub fn begin(&self, tell: impl Fn(Wish) + Send + 'static) {
        let Some(soon) = self.source.soon else { return };
        thread::spawn(move || {
            thread::sleep(soon);
            loop {
                tell(Wish::Update(Step::Tick));
                thread::sleep(EVERY);
            }
        });
    }

    /// Whether the last look is old enough for one more, now that the person is back.
    pub fn is_stale(&self) -> bool {
        self.source.soon.is_some() && self.looked.is_some_and(is_old)
    }

    /// Whether it may be installed with nobody there.
    pub fn is_ready(&self) -> bool {
        self.state.phase == Phase::Ready && self.state.why.is_none() && !self.tried
    }

    /// Whether what is newer is still to be brought, and nothing went wrong with it.
    pub fn is_offered(&self) -> bool {
        self.state.phase == Phase::Available && self.state.why.is_none()
    }

    /// Tells the core of this computer how far it is, for the owner's other machines: at once what changed, and only from
    /// time to time how much of it is here.
    pub fn tell(&mut self, link: &Link) {
        let now = self.state.told();
        if let Some((told, at)) = &self.told {
            let is_more = AppStatus { received: now.received, ..told.clone() } == now;
            if *told == now || is_more && Time::now() < *at + TICK {
                return;
            }
        }
        let Ok(status) = serde_json::to_value(&now) else { return };
        link.teller::<Report>()(ReportParams { status });
        self.told = Some((now, Time::now()));
    }

    /// Its core is new, or was away: it knows nothing of this.
    pub fn again(&mut self) {
        self.told = None;
    }

    pub fn take(&mut self, step: Step, alone: bool, link: &Link) {
        match step {
            Step::Tick | Step::Look => self.look(step == Step::Tick, link),
            Step::Follow(channel) if !self.state.is_busy() => {
                if let Err(error) = channel::follow(&self.folder, channel, &self.source.version) {
                    self.state.why = Some(error.into());
                    return;
                }
                Shelf::of(&self.folder).clear();
                (self.offer, self.ready, self.state.version) = (None, None, None);
                (self.state.channel, self.state.phase) = (channel, Phase::Idle);
                self.look(false, link);
            }
            Step::Bring => self.bring(link),
            Step::Install => self.install(true, alone, link),
            Step::Alone if self.is_ready() => {
                self.tried = true;
                self.install(false, alone, link);
            }
            Step::Cancel if self.state.phase == Phase::Waiting => self.gate.cancel(),
            Step::Seen => {
                self.state.moved = None;
                if let Err(error) = channel::see(&self.folder) {
                    self.state.why = Some(error.into());
                }
            }
            Step::Follow(_) | Step::Alone | Step::Cancel => {}
        }
    }

    /// Whether it looks from now on. One that cannot is not asked again at each frame.
    fn starts(&mut self, by_itself: bool) -> bool {
        if self.state.is_busy() {
            return false;
        }
        self.looked = Some(Time::now());
        if let Err(why) = allowed::check(false) {
            // Nobody asked, and the card says who decides.
            self.state.why = (!by_itself).then_some(why);
            return false;
        }
        self.state.phase = Phase::Checking;
        true
    }

    fn look(&mut self, by_itself: bool, link: &Link) {
        if !self.starts(by_itself) {
            return;
        }
        let (source, channel, folder) = (self.source.clone(), self.state.channel, self.folder.clone());
        link.aside(move || {
            let found = if channel == Channel::Nightly && !channel::is_asked(&folder) {
                Err(Why::Unasked)
            } else {
                release::look(&source, channel).map(|found| match found {
                    Found::Offers(offer, _) => {
                        let ready = Shelf::of(&folder).has(&source, &offer);
                        Found::Offers(offer, ready)
                    }
                    other => other,
                })
            };
            News::Update(Heard::Looked(found))
        });
    }

    fn bring(&mut self, link: &Link) {
        let Some(offer) = self.offer.clone().filter(|_| !self.state.is_busy() && self.ready.is_none()) else { return };
        if let Err(why) = allowed::check(false) {
            self.state.why = Some(why);
            return;
        }
        (self.state.phase, self.state.received, self.state.total) = (Phase::Downloading, 0, None);
        let (source, folder) = (self.source.clone(), self.folder.clone());
        link.along(move |tell| {
            let says = |here, total| tell(News::Update(Heard::Has(here, total)));
            let brought = Shelf::of(&folder).bring(&source, &offer, &says);
            tell(News::Update(Heard::Brought(brought)));
        });
    }

    fn install(&mut self, is_asked: bool, alone: bool, link: &Link) {
        let Some(offer) = self.offer.clone().filter(|_| self.state.phase == Phase::Ready) else { return };
        if let Err(why) = allowed::check(!is_asked) {
            self.state.why = is_asked.then_some(why);
            return;
        }
        (self.state.phase, self.wanted) = (Phase::Waiting, None);
        self.gate.close();
        let (source, folder, gate) = (self.source.clone(), self.folder.clone(), self.gate.clone());
        link.along(move |tell| {
            let installs = || tell(News::Update(Heard::Installs));
            let done = replace((&source, &offer, &folder), &gate, (is_asked, alone), &installs);
            let was_at_work = !is_asked && matches!(done, Err(None));
            if done.is_err() {
                gate.open();
            }
            tell(News::Update(match done {
                Ok(next) => Heard::Installed(next),
                Err(why) => Heard::Stays(why),
            }));
            if was_at_work {
                thread::sleep(source.again);
                tell(News::Update(Heard::Again));
            }
        });
    }

    pub fn hear(&mut self, heard: Heard, link: &Link) {
        match heard {
            Heard::Looked(found) => {
                self.found(found);
                self.go_on(link);
            }
            Heard::Has(here, total) => (self.state.received, self.state.total) = (here, total),
            Heard::Brought(Ok(size)) => {
                (self.state.phase, self.state.why, self.ready) = (Phase::Ready, None, Some(size));
                (self.state.received, self.state.total) = (size, Some(size));
                self.go_on(link);
            }
            Heard::Brought(Err(why)) => {
                (self.state.phase, self.state.why, self.wanted) = (Phase::Failed, Some(why), None);
            }
            Heard::Installs => self.state.phase = Phase::Installing,
            Heard::Stays(why) => (self.state.phase, self.state.why) = (Phase::Ready, why),
            Heard::Again => self.tried = false,
            // The window goes.
            Heard::Installed(_) => {}
            Heard::Wanted(version) => {
                self.wanted = Some(version);
                self.go_on(link);
            }
        }
    }

    fn found(&mut self, found: Result<Found, Why>) {
        let state = &mut self.state;
        match found {
            Err(why) => {
                // What is here can still be installed.
                state.phase = if self.ready.is_some() { Phase::Ready } else { Phase::Failed };
                state.why = Some(why);
                // Nothing brings one that this Boite could not take.
                if self.offer.is_none() {
                    state.version = None;
                }
                self.wanted = None;
                return;
            }
            Ok(Found::Current) => {
                (state.phase, state.version, self.offer, self.ready) = (Phase::Current, None, None, None);
            }
            Ok(Found::Blocked(version)) => {
                (state.phase, state.version) = (Phase::Blocked, Some(version));
                (self.offer, self.ready) = (None, None);
            }
            Ok(Found::Offers(offer, ready)) => {
                state.phase = if ready.is_some() { Phase::Ready } else { Phase::Available };
                (state.version, state.total) = (Some(offer.version.clone()), ready);
                (self.offer, self.ready) = (Some(offer), ready);
            }
        }
        (state.why, state.checked) = (None, Some(Time::now()));
        self.tried = false;
    }

    /// Does the next thing that another machine waits for.
    fn go_on(&mut self, link: &Link) {
        let Some(wanted) = self.wanted.clone() else { return };
        match self.state.phase {
            _ if self.state.is_busy() => {}
            Phase::Ready if self.state.version.as_ref() == Some(&wanted) => self.install(true, false, link),
            Phase::Available if self.state.version.as_ref() == Some(&wanted) => self.bring(link),
            Phase::Available | Phase::Ready | Phase::Current | Phase::Blocked if self.state.checked.is_some() => {
                self.wanted = None;
            }
            _ => self.look(false, link),
        }
    }
}

/// Whether a look made then is to be made again for a person who is back. The clock of another machine can be ahead.
pub fn is_old(at: Time) -> bool {
    !(at..=at + BACK).contains(&Time::now())
}

type Done<T> = Result<T, Option<Why>>;

/// Checks the package, has the core end, then changes the program. Until the last of these nothing is changed.
fn replace(
    (source, offer, folder): (&Source, &Offer, &std::path::Path),
    gate: &Gate,
    (is_asked, alone): (bool, bool),
    installs: &dyn Fn(),
) -> Done<Option<super::Next>> {
    let shelf = Shelf::of(folder);
    let package = shelf.package(source);
    let is_signed = || super::seal::check(&package, offer, &source.version, &source.key).map_err(Some);
    is_signed()?;
    let lock = stop(folder, gate, is_asked, installs)?;
    // An installer that locks the folder itself would find it taken.
    let _lock = lock.filter(|_| !source.package.locks());
    // The core may have taken its time.
    allowed::check(!is_asked).map_err(Some)?;
    let _pinned = pin(&package).map_err(|error| Some(error.into()))?;
    is_signed()?;
    shelf.starts(offer).map_err(Some)?;
    source.package.put(&package, alone).map_err(|why| {
        shelf.stays();
        Some(why)
    })
}

/// Keeps others from changing what was checked until it runs.
#[cfg(windows)]
fn pin(package: &std::path::Path) -> std::io::Result<std::fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Others may read it, and that is all.
    std::fs::File::options().read(true).share_mode(1).open(package)
}

#[cfg(not(windows))]
fn pin(package: &std::path::Path) -> std::io::Result<std::fs::File> {
    std::fs::File::open(package)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::update::Package;

    #[test]
    fn a_look_that_failed_is_not_made_again_at_the_next_frame() {
        let source = Source {
            version: "2.0.0".into(),
            package: Package::Image("Boite".into()),
            feed: String::new(),
            releases: Vec::new(),
            key: String::new(),
            soon: Some(EVERY),
            again: EVERY,
        };
        let long_ago = Time(Time::now().0 - 16 * 60_000);
        let state = State {
            phase: Phase::Current,
            current: "2.0.0".into(),
            version: None,
            channel: Channel::Stable,
            received: 0,
            total: None,
            why: None,
            checked: Some(long_ago),
            moved: None,
        };
        let mut updater = Updater {
            folder: PathBuf::new(),
            source,
            gate: Arc::default(),
            state,
            offer: None,
            ready: None,
            wanted: None,
            tried: false,
            told: None,
            looked: None,
        };
        assert!(!updater.is_stale(), "it looks soon after its start");
        updater.looked = Some(long_ago);
        assert!(updater.is_stale() && updater.starts(false) && !updater.starts(false));
        updater.found(Err(Why::Silent));
        assert_eq!((updater.state.phase, updater.state.checked), (Phase::Failed, Some(long_ago)));
        assert!(!updater.is_stale(), "with no network it would look without end");
    }
}
