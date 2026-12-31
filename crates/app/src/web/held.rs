//! The pages that are open. One is made when it is first looked at, stays as it is behind another, and goes with its tab.

use super::{
    DESIGNS, Deed, Event, FAILED, Ground, Known, OURS, Profile, Room, Seen, Site, Source, Spared, Stand, Stands, View,
    ground, known, native,
    pick::{self, Picked},
    profile, spared, stands,
};
use crate::{sheet::Setter, texts::Text};
use api::{ThreadId, references::PreviewReference};
use egui::{Context, Rect};
use std::{path::PathBuf, sync::Arc};
use web_time::{Duration, Instant};

/// A page that says nothing for so long did not open. The system does not always say so.
const SILENT: Duration = Duration::from_secs(30);
/// How often a profile is erased, and how long after a refusal: the system lets go of what a page kept only a while
/// after that page closed.
const TRIES: u32 = 5;
const AGAIN: Duration = Duration::from_secs(1);
/// How many of ours stay as they are out of sight.
const KEPT: usize = 3;

pub struct Webs {
    folder: PathBuf,
    ground: Option<Ground>,
    held: Vec<Held>,
    gone: Vec<Gone>,
}

/// A profile whose pages are closed, until what they kept is erased.
struct Gone {
    name: String,
    tries: u32,
    /// When it is tried, or nothing while the system is at it.
    next: Option<Instant>,
    /// The page that the system erases it with.
    view: Option<View>,
}

struct Held {
    page: String,
    view: Result<View, String>,
    seen: Seen,
    since: Instant,
    /// When it last had its place.
    stood: Instant,
    told: Told,
    /// What the page calls the element that the person is to point at.
    picks: Option<String>,
}

/// What one of ours was told last: its state, where it begins in its place and how tall it is, and how large all is.
#[derive(Default)]
struct Told {
    state: Option<Arc<str>>,
    at: Option<(i32, i32)>,
    zoom: Option<f32>,
}

impl Webs {
    pub fn new(folder: PathBuf) -> Self {
        Self { folder, ground: None, held: Vec::new(), gone: Vec::new() }
    }

    /// Closes them all, before the window they are in.
    pub fn clear(&mut self) {
        self.held.clear();
        self.gone.clear();
    }

    fn of(&mut self, page: &str) -> Option<&mut Held> {
        self.held.iter_mut().find(|held| held.page == page)
    }

    /// Says what is known of the tabs to what draws them.
    pub fn tell(&self, ctx: &Context, sites: &[Site]) {
        if sites.is_empty() && self.held.is_empty() && ctx.data(|data| data.get_temp::<Known>(known())).is_none() {
            return;
        }
        let known_now = sites.iter().map(|site| {
            let held = self.held.iter().find(|held| held.page == site.id);
            let seen = held.map(|held| held.seen.clone()).unwrap_or_default();
            (site.id.clone(), Seen { site: site.clone(), ..seen })
        });
        let ours = self.held.iter().filter(|held| held.is_ours()).map(|held| (held.page.clone(), held.seen.clone()));
        let all: Known = Arc::new(known_now.chain(ours).collect());
        ctx.data_mut(|data| data.insert_temp(known(), all));
    }

    /// Has the pages of this frame drawn where they stand, and the others not. Those whose tab closed go, and those of
    /// ours that were out of sight for longest.
    pub fn tend(
        &mut self,
        ctx: &Context,
        window: &impl native::HasWindowHandle,
        sites: &[Site],
        tell: impl Fn(String, Event) + Clone + Send + 'static,
    ) {
        self.ends(ctx, window, &tell);
        let mut stands = ctx.data_mut(|data| data.remove_temp::<Stands>(stands())).unwrap_or_default();
        // The last of a frame that was drawn twice.
        stands.reverse();
        self.sweep(sites, &stands);
        native::forget(ctx, |page| self.held.iter().any(|held| held.page == page));
        let spared = ctx.data_mut(|data| data.remove_temp::<Spared>(spared())).unwrap_or_default();
        // What is under us hides nothing of ours, and nothing of ours hides it.
        if !native::UNDER {
            stands.iter_mut().for_each(|stand| stand.spare(&spared));
        }
        for stand in &stands {
            if self.of(&stand.page).is_none() {
                self.open(window, stand, tell.clone());
                // Whether it opened is said by the next frame.
                ctx.request_repaint();
            }
        }
        let scale = ctx.pixels_per_point();
        // Windows leaves the keyboard in a page when a person presses beside it, and a frame in it takes it unsaid.
        let presses = !native::UNDER && ctx.input(|input| input.pointer.any_pressed());
        for held in &mut self.held {
            let stand = stands.iter().find(|stand| stand.page == held.page);
            let room = stand.and_then(|stand| Room::of(ctx, stand));
            if let Ok(view) = &mut held.view {
                if let Some(after) = view.place(room.as_ref(), scale) {
                    ctx.request_repaint_after(after);
                }
                if let Some((stand, room)) = stand.zip(room.as_ref()) {
                    held.stood = Instant::now();
                    if !held.seen.loads {
                        held.told.tell(view, (stand, room), ctx.zoom_factor());
                    }
                }
            }
            held.follow(ctx, room.as_ref().map(|room| room.seen));
            if stand.is_none() && held.picks.is_some() {
                held.pick();
            }
            let modal = ctx.memory(|memory| memory.top_modal_layer());
            let is_under = modal.is_some_and(|modal| stand.is_some_and(|stand| stand.layer != modal));
            if held.seen.holds && (room.is_none() || is_under) || presses && room.is_some() {
                held.hold(false);
            }
            if held.wait(ctx) && held.is_ours() {
                tell(held.page.clone(), Event::Said(FAILED.into()));
            }
        }
    }

    /// Gives the page that has the keyboard the keys of this frame, before anything of ours hears them.
    pub fn types(&mut self, ctx: &Context) {
        for held in &mut self.held {
            if let Ok(view) = &mut held.view {
                view.types(ctx, &held.page);
            }
        }
    }

    /// Shows what the pages open over themselves.
    pub fn lists(&self, ctx: &Context, set: &Setter) {
        for held in &self.held {
            if let Ok(view) = &held.view {
                view.lists(ctx, set, &held.page);
            }
        }
    }

    /// Drops those that are over with.
    fn sweep(&mut self, sites: &[Site], stands: &Stands) {
        let stays = |held: &Held| stands.iter().any(|stand| stand.page == held.page);
        self.held.retain(|held| held.is_ours() || sites.iter().any(|site| site.id == held.page));
        let mut away: Vec<_> = self.held.iter().filter(|held| held.is_spare() && !stays(held)).collect();
        away.sort_by_key(|held| std::cmp::Reverse(held.stood));
        let gone: Vec<_> = away.into_iter().skip(KEPT).map(|held| held.page.clone()).collect();
        self.held.retain(|held| !gone.contains(&held.page));
    }

    /// Closes those of ours that nothing can show again.
    pub fn leave(&mut self, is_known: impl Fn(&str) -> bool) {
        self.held.retain(|held| !held.is_ours() || is_known(&held.page));
    }

    /// Runs this in a page of ours.
    pub fn run(&mut self, page: &str, script: &str) {
        if let Some(Ok(view)) = self.of(page).filter(|held| held.is_ours()).map(|held| &held.view) {
            view.run(script);
        }
    }

    fn open(
        &mut self,
        window: &impl native::HasWindowHandle,
        stand: &Stand,
        tell: impl Fn(String, Event) + Clone + Send + 'static,
    ) {
        let ground = self.ground.get_or_insert_with(|| Ground::new(self.folder.clone()));
        let (page, says) = (stand.page.clone(), tell.clone());
        let view = View::open(window, ground, &stand.what, move |event| says(page.clone(), event));
        if view.is_err() && matches!(stand.what.source, Source::Ours { .. }) {
            tell(stand.page.clone(), Event::Said(FAILED.into()));
        }
        let problem = view.as_ref().err().cloned();
        let seen = Seen { loads: problem.is_none(), problem, ..Seen::default() };
        let (since, stood) = (Instant::now(), Instant::now());
        self.held.push(Held { page: stand.page.clone(), view, seen, since, stood, told: Told::default(), picks: None });
    }

    /// Does what a person wants of a page. The zoom and the first address of one are kept with its tab.
    pub fn does(&mut self, page: &str, deed: &Deed) {
        if matches!(deed, Deed::Erase) {
            return self.erase(page);
        }
        let Some(held) = self.of(page) else { return };
        let Ok(view) = &held.view else {
            // It is made again, and may open now.
            return self.held.retain(|held| held.page != page);
        };
        match deed {
            Deed::Go(url) => view.go(url),
            Deed::Step(forward) => view.step(*forward),
            Deed::Reload => view.reload(),
            Deed::Zoom(by) => view.zoom(*by),
            Deed::Enter => return held.hold(true),
            Deed::Pick => return held.pick(),
            Deed::Run(script) if held.page.starts_with(OURS) => return view.run(script),
            Deed::Run(_) | Deed::Tab(..) | Deed::Erase => return,
        }
        if !matches!(deed, Deed::Zoom(_)) {
            (held.seen.loads, held.seen.problem, held.since) = (true, None, Instant::now());
        }
    }

    /// Closes the pages of a profile, and erases what they kept.
    fn erase(&mut self, name: &str) {
        // Another name would be another folder.
        if let Profile::Named(name) = Profile::from(profile(name)) {
            self.held.retain(|held| held.is_ours() || profile(&held.page) != name);
            self.gone.retain(|gone| gone.name != name);
            self.gone.push(Gone { name, tries: 0, next: Some(Instant::now()), view: None });
        }
    }

    /// Has the system erase the profiles whose time it is.
    fn ends(
        &mut self,
        ctx: &Context,
        window: &impl native::HasWindowHandle,
        tell: &(impl Fn(String, Event) + Clone + Send + 'static),
    ) {
        for gone in &mut self.gone {
            let Some(next) = gone.next else { continue };
            let left = next.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                ctx.request_repaint_after(left);
                continue;
            }
            (gone.next, gone.tries) = (None, gone.tries + 1);
            let ground = self.ground.get_or_insert_with(|| Ground::new(self.folder.clone()));
            let (name, says) = (gone.name.clone(), tell.clone());
            gone.view = ground.erase(window, &gone.name, move |event| says(name.clone(), event));
        }
    }

    /// Hears whether what a profile kept is gone. Gives why it is not, once that was tried often enough.
    pub fn erased(&mut self, name: &str, why: Option<&str>) -> Option<String> {
        let at = self.gone.iter().position(|gone| gone.name == name)?;
        let gone = &mut self.gone[at];
        gone.view = None;
        if why.is_some() && gone.tries < TRIES {
            gone.next = Some(Instant::now() + AGAIN);
            return None;
        }
        self.gone.remove(at);
        why.map(Into::into)
    }

    /// Says this over a page.
    pub fn note(&mut self, page: &str, notice: Text) {
        if let Some(held) = self.of(page) {
            held.seen.notice = Some(notice);
        }
    }

    /// Takes note of what a page did, and of what its tab is now called. Gives what the person pointed at in it.
    pub fn hear(&mut self, page: &str, event: &Event, site: &mut Site) -> Option<PreviewReference> {
        if *event == Event::Again {
            // It is made at the next frame, where its tab says that it was.
            self.held.retain(|held| held.page != page);
            return None;
        }
        let held = self.of(page)?;
        let has_failed = held.is_ours() && matches!(event, Event::Said(said) if said == FAILED);
        if held.seen.holds && (has_failed || *event == Event::Broke) {
            // The system would keep the keyboard for what is gone.
            held.hold(false);
        }
        if has_failed {
            // What it stood in shows something else, or asks for another one.
            self.held.retain(|held| held.page != page);
            return None;
        }
        if let Ok(view) = &mut held.view {
            match event {
                Event::Began(_) => view.begins(),
                Event::Drawn => view.drew(),
                _ => {}
            }
        }
        if let Event::Goes(_) | Event::Began(_) = event {
            // What it was to say went with the page.
            (held.picks, held.seen.picks, held.seen.notice) = (None, false, None);
        }
        if *event == Event::Broke {
            // Another one is made when the person asks for it.
            (held.view, held.seen) = (Err(String::new()), Seen { problem: Some(String::new()), ..Seen::default() });
            return None;
        }
        let view = held.view.as_ref().ok()?;
        match event {
            Event::Goes(_) => (held.seen.loads, held.seen.problem, held.since) = (true, None, Instant::now()),
            Event::Began(_) => {
                held.seen.problem = None;
                // Its zoom goes with the page before it.
                if site.zoom != 1.0 {
                    view.zoom(site.zoom);
                }
            }
            Event::Done(_) => held.seen.loads = false,
            Event::Title(title) => site.title.clone_from(title),
            Event::Leaves(_) => held.hold(false),
            Event::Holds(holds) => held.seen.holds = *holds,
            Event::Refused(_) => held.seen.loads = false,
            Event::Window(_)
            | Event::Said(_)
            | Event::Changed
            | Event::Drawn
            | Event::Unframed
            | Event::Broke
            | Event::Again
            | Event::Erased(_) => {}
        }
        if let Event::Began(url) | Event::Done(url) = event
            && url != super::BLANK
        {
            site.url.clone_from(url);
        }
        if let Ok(view) = &held.view
            && matches!(event, Event::Began(_) | Event::Done(_) | Event::Title(_))
        {
            held.seen.ways = view.ways();
        }
        if let Event::Refused(address) = event {
            return held.picked(address, &site.url);
        }
        None
    }
}

impl Told {
    /// Tells a page what changed for it.
    fn tell(&mut self, view: &View, (stand, room): (&Stand, &Room), zoom: f32) {
        let Source::Ours { state, .. } = &stand.what.source else { return };
        if self.zoom.replace(zoom) != Some(zoom) {
            view.zoom(zoom);
        }
        if self.state.as_ref() != Some(state) {
            view.run(&format!("boite.be({state})"));
            self.state = Some(state.clone());
        }
        let at = (stand.whole.top() - room.all.top(), stand.whole.height());
        let at = (at.0.round() as i32, at.1.round() as i32);
        if self.at.replace(at) != Some(at) {
            view.run(&format!("boite.at({},{})", at.0, at.1));
        }
    }
}

impl Held {
    fn is_ours(&self) -> bool {
        self.page.starts_with(OURS)
    }

    /// Whether it can be made again as it was.
    fn is_spare(&self) -> bool {
        self.is_ours() && !self.page.starts_with(DESIGNS)
    }

    /// Has it follow what the person does where it stands, if it is seen.
    fn follow(&mut self, ctx: &Context, place: Option<Rect>) {
        let Some((view, place)) = self.view.as_mut().ok().zip(place) else { return };
        if let Some(holds) = view.follow(ctx, &self.page, place) {
            if holds {
                ctx.memory_mut(|memory| memory.request_focus(ground(&self.page)));
            }
            self.hold(holds);
        }
    }

    /// Has the person point at something in it, or no longer.
    fn pick(&mut self) {
        let Ok(view) = &self.view else { return };
        self.seen.notice = None;
        if self.picks.take().is_some() {
            view.run(pick::STOP);
        } else {
            let request = ThreadId::new().to_string();
            view.run(&pick::begin(&request));
            self.picks = Some(request);
        }
        self.seen.picks = self.picks.is_some();
        self.hold(self.seen.picks);
    }

    fn picked(&mut self, address: &str, page: &str) -> Option<PreviewReference> {
        let picked = pick::chosen(address, self.picks.as_deref()?, page)?;
        (self.picks, self.seen.picks) = (None, false);
        self.hold(false);
        match picked {
            Picked::One(one) => return Some(*one),
            Picked::Nothing => {}
            Picked::Wrong => self.seen.notice = Some(pick::FAILED),
        }
        None
    }

    /// Gives the keyboard to the page, or takes it back.
    fn hold(&mut self, holds: bool) {
        if let Ok(view) = &self.view {
            view.hold(holds);
            self.seen.holds = holds;
        }
    }

    /// Says that it did not open, once it was silent for too long.
    fn wait(&mut self, ctx: &Context) -> bool {
        if !self.seen.loads {
            return false;
        }
        if let Some(left) = SILENT.checked_sub(self.since.elapsed()) {
            ctx.request_repaint_after(left);
            return false;
        }
        (self.seen.loads, self.seen.problem) = (false, Some(String::new()));
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{Deed, Event, FAILED, Held, Instant, OURS, Seen, Site, TRIES, Told, Webs};
    use std::path::PathBuf;

    #[test]
    fn a_page_of_ours_that_ended_makes_room_for_another_and_a_site_says_that_it_did() {
        let mut webs = Webs::new(PathBuf::new());
        let ours = format!("{OURS}one");
        let now = Instant::now();
        let holds = |page: &str| Held {
            page: page.into(),
            view: Err(String::new()),
            seen: Seen { holds: true, ..Seen::default() },
            since: now,
            stood: now,
            told: Told::default(),
            picks: None,
        };
        webs.held = vec![holds(&ours), holds("site")];
        let _ = webs.hear(&ours, &Event::Said(FAILED.into()), &mut Site::default());
        let _ = webs.hear("site", &Event::Broke, &mut Site::default());
        let left = webs.held.iter().map(|held| (&*held.page, held.seen.holds, held.seen.problem.is_some()));
        let left: Vec<_> = left.collect();
        assert_eq!(left, [("site", false, true)]);
    }

    #[test]
    fn a_profile_that_is_still_in_use_is_erased_again() {
        let mut webs = Webs::new(PathBuf::new());
        webs.does("p-one", &Deed::Erase);
        for tries in 1..=TRIES {
            (webs.gone[0].tries, webs.gone[0].next) = (tries, None);
            let why = webs.erased("p-one", Some("in use"));
            assert_eq!(why.is_some(), tries == TRIES);
            assert!(why.is_some() || webs.gone[0].next.is_some());
        }
        assert!(webs.gone.is_empty());
        webs.does("p-one", &Deed::Erase);
        assert_eq!((webs.erased("p-one", None), webs.gone.len()), (None, 0));
    }
}
