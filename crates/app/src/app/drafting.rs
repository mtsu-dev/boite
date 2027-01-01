//! Conversations that are not sent yet: which one is shown, where it will begin, and what it runs on.

use super::{App, Order, Seat, Shown};
use crate::{
    ask::Ask,
    choices,
    composer::change::{Change, Risk, Wish as Wishes},
    drafts::{Unsent, Wish, ready},
    files::{File, Given},
    link,
    naming::same,
    phone,
    sending::{Heard, Place},
    store::News,
    texts::Text,
    voice::Dictation,
};
use api::{
    Empty, ProjectId, Time,
    composer::{Asset, AssetGet, Choice, Named, Queued},
    messages::Attachment,
    projects,
    rules::{Items, Name},
    settings::{self, FavoriteModel, ModelFavorite, ModelFavorites},
    threads::{self, AfterSwitch, PreviewAccountSwitch, SwitchParams, UpdateParams},
};
use egui::Context;
use std::mem;

const NO_AGENT: Text =
    Text("No agent is ready: sign in to one first", "Aucun agent n'est prêt : connectez-vous d'abord à l'un d'eux");

/// The files on their way from one machine to another with their draft, each with its place there.
#[derive(Clone, Debug)]
pub struct Handed {
    from: (Seat, Shown),
    to: Seat,
    left: Vec<(Place, Named)>,
}

impl App {
    /// The empty draft of a project when this is its first one, and something is written there.
    pub(super) fn vacant(&self, to: Shown) -> Shown {
        match to.draft() {
            Some(project) if to == Shown::draft_of(project) => {
                let here = self.shown.draft() == Some(project) && !self.shown.is_private();
                if here && self.composer.drafts.is_vacant(self.shown) {
                    self.shown
                } else {
                    self.composer.drafts.vacant(project)
                }
            }
            _ => to,
        }
    }

    pub(super) fn draft(&mut self, wish: Wish) -> Option<()> {
        let from = self.shown;
        match wish {
            Wish::Open(draft) => self.visit(draft),
            Wish::Cancel(draft) => self.composer.drafts.of(draft).cancel(),
            Wish::Delete(draft) => {
                self.composer.drafts.of(draft).delete();
                #[cfg(target_os = "android")]
                crate::browser::handed(|handed| handed.loses((self.hub.seat, draft)));
            }
            Wish::Settle(project) => {
                from.draft().filter(|here| *here != project)?;
                let to = self.composer.drafts.vacant(project);
                self.composer.follow(from, to);
                self.composer.drafts.carry(from, to);
                #[cfg(target_os = "android")]
                self.brings(from, (self.hub.seat, to));
                self.visit(to);
            }
            Wish::Hand(seat, project) => return self.hand(seat, project),
            Wish::Incognito => {
                from.draft()?;
                let to = if from.is_private() {
                    self.composer.drafts.vacant(self.store.apart())
                } else {
                    Shown::Unsent(Unsent::private())
                };
                self.composer.follow(from, to);
                self.composer.drafts.carry(from, to);
                #[cfg(target_os = "android")]
                self.brings(from, (self.hub.seat, to));
                self.go(to);
            }
        }
        Some(())
    }

    /// Goes where another machine wanted, with what was written for no project when that is a new one.
    pub(super) fn arrive(&mut self, seat: Seat, to: Shown) {
        let begins = mem::take(&mut self.hub.begins);
        let is_free = self.shown.draft().is_some_and(|project| project.is_none() || project == self.store.apart());
        if !(begins && is_free) || self.hand(seat, to.draft().flatten()).is_none() {
            self.head(seat, to);
        }
    }

    /// Has the draft in view begin on another machine. What it runs on is of this one, and stays.
    fn hand(&mut self, seat: Seat, project: Option<ProjectId>) -> Option<()> {
        let from = self.shown;
        from.draft()?;
        // What is being said goes along once it is written.
        if self.composer.spoken(from).is_some_and(Dictation::is_busy) {
            self.composer.part(&self.link, None);
        }
        let is_said = !self.composer.spoken(from).is_some_and(Dictation::is_busy);
        let written = self.composer.drafts.of(from);
        // The core gives a file again only once it is written down where it is.
        if !is_said || !from.is_private() && (written.is_coming() || !written.is_kept()) {
            self.hub.handing = Some((self.hub.seat, from, Wish::Hand(seat, project)));
            return Some(());
        }
        let to = self.at(seat, |app| app.composer.drafts.vacant(project))?;
        // One that leaves no trace leaves none there either.
        let given = if from.is_private() { None } else { self.composer.drafts.of(from).hand_over() };
        if let Some((text, files)) = given {
            let left = self.at(seat, |app| {
                app.composer.drafts.of(to).restore(&text);
                app.composer.drafts.of(to).typed(0.0);
                files.into_iter().map(|file| (app.composer.expect(to, &file), file)).collect()
            })?;
            self.fetch(Handed { from: (self.hub.seat, from), to: seat, left });
        }
        #[cfg(target_os = "android")]
        if from.is_private() {
            crate::browser::handed(|handed| handed.loses((self.hub.seat, from)));
        } else {
            self.brings(from, (seat, to));
        }
        self.head(seat, to);
        Some(())
    }

    /// What another app gave for the box of this conversation goes where what was written there went.
    #[cfg(target_os = "android")]
    pub(super) fn brings(&self, from: Shown, to: (Seat, Shown)) {
        crate::browser::handed(|handed| handed.moves((self.hub.seat, from), to));
    }

    /// Goes where the draft in view was to go, now that a file of it may be here. Not once the person went elsewhere.
    pub(super) fn hand_on(&mut self) {
        let here = self.hub.seat;
        if let Some((_, from, wish)) = self.hub.handing.take_if(|(seat, ..)| *seat == here)
            && !self.is_beside()
            && self.composer.drafts.named(from) == self.shown
        {
            self.draft(wish);
        }
    }

    /// Asks the core in front for the next file: it alone has it, and the other one needs it before the prompt leaves.
    fn fetch(&mut self, handed: Handed) {
        let Some((_, file)) = handed.left.first() else {
            return self.composer.drafts.of(handed.from.1).is_handed();
        };
        self.link.try_ask::<AssetGet>(Asset { asset_id: file.asset_id.clone() }, move |answer| {
            News::Then(Box::new(Order::Handed(handed.into(), answer.map_err(|problem| problem.message))))
        });
    }

    /// The file came, or did not: then it is again in the draft it was in.
    pub(super) fn handed(&mut self, ctx: &Context, mut handed: Handed, read: Result<Attachment, String>) {
        let (place, file) = handed.left.remove(0);
        let read = read.and_then(|file| Given::Sent(file.into()).read().map_err(|error| error.to_string()));
        if read.is_err() {
            self.composer.drafts.of(handed.from.1).files.push(File::known(file));
        }
        let heard = match read {
            Ok(read) => Heard::Read(place, Box::new(read)),
            Err(why) => Heard::NoFile(place, why),
        };
        self.at(handed.to, |app| app.hear(ctx, heard.into()));
        self.fetch(handed);
    }

    /// What the next prompt runs on: of the conversation in view, or of the one that begins here.
    pub(super) fn choose(&mut self, choice: Choice) {
        let Shown::Thread(id) = self.shown else {
            return self.composer.drafts.of(self.shown).choose(choice);
        };
        let Some(thread) = self.store.thread(id) else { return };
        let tokens = thread.context.as_ref().map_or(0, |read| read.tokens);
        let change = Change { thread: id, choice, tokens, fresh: true };
        match Risk::of(&self.store, thread, &change.choice, Time::now()) {
            Risk::None => self.change(Wishes::Take(id, change.choice, false)),
            Risk::Cache => self.change(Wishes::Ask(Change { fresh: false, ..change })),
            Risk::Session => {
                let params = SwitchParams { thread_id: id, account_id: change.choice.account_id };
                Ask::of::<PreviewAccountSwitch>(params, move |answer| {
                    let change = change.clone();
                    let wish = match answer {
                        Ok(after) if after.session == AfterSwitch::Fresh => Wishes::Ask(change),
                        Ok(after) => Wishes::Take(id, change.choice, after.session == AfterSwitch::Resume),
                        Err(problem) => return News::Refused(problem.message),
                    };
                    News::Then(Order::Change(wish).into())
                })
                .run(&self.link);
            }
        }
    }

    /// Asks the person about a choice, or has the conversation take it. The answer may come once they are elsewhere.
    pub(super) fn change(&mut self, wish: Wishes) {
        let here = self.shown.thread();
        self.composer.change = None;
        let (id, choice, require_saved_session) = match wish {
            Wishes::Take(id, choice, knows) if here == Some(id) => (id, choice, knows),
            Wishes::Ask(change) if here == Some(change.thread) => return self.composer.change = Some(change),
            _ => return,
        };
        let Some(thread) = self.store.threads.get_mut(id) else {
            return;
        };
        let was = choices::of(thread);
        let params = UpdateParams {
            account_id: (was.account_id != choice.account_id).then_some(choice.account_id),
            model: (was.model != choice.model).then(|| choice.model.clone()),
            effort: (was.effort != choice.effort).then(|| choice.effort.clone()),
            speed: choice.speed.clone().filter(|speed| was.speed.as_ref() != Some(speed)),
            permission_mode: (was.permission_mode != choice.permission_mode).then_some(choice.permission_mode),
            require_saved_session,
            ..same(id)
        };
        // It is what the person sees at once; the core says it again, or what it is in its place.
        if was.provider_id == choice.provider_id {
            choices::put(thread, choice.clone());
            let (left, last) = self.store.choosing.entry(id).or_insert_with(|| (0, choice.clone()));
            (*left, *last) = (*left + 1, choice);
            self.link.try_ask::<threads::Update>(params, move |answer| {
                News::Chosen(id, answer.err().map(|problem| problem.message))
            });
        } else {
            self.tell::<threads::Update>(params);
        }
    }

    /// Every device has the same stars: the list that changed last is the one they keep.
    pub(super) fn star(&mut self, agent: String, id: String, name: String) {
        // The whole list is written each time: one that is not known yet would be lost.
        if !self.store.has_settings() {
            return;
        }
        let models = self.store.provider(&agent).map_or(Vec::new(), |provider| provider.models.clone());
        let stars = &mut self.store.favorites;
        let before = stars.len();
        stars.retain(|star| star.provider_id.0 != agent || star.model.id.0 != id);
        // Unstarring a model from its agent's list removes a favorite saved under an older alias too.
        stars.retain(|star| {
            if star.provider_id.0 != agent {
                return true;
            }
            let Some((resolved, alias)) = api::providers::resolve(&models, &star.model.id.0) else {
                return true;
            };
            let effort = alias.and_then(|alias| alias.effort.as_deref());
            let default = resolved.effort.as_ref().and_then(|effort| effort.default.as_deref());
            !(resolved.id == id && (effort.is_none() || effort == default))
        });
        if stars.len() == before {
            let model = FavoriteModel { id: Name(id), name: Name(name) };
            stars.push(ModelFavorite { provider_id: Name(agent), model, account: None });
        }
        let list = ModelFavorites { at: Time::now().0.unsigned_abs(), items: Items(stars.clone()) };
        if let Ok(list) = serde_json::to_value(list) {
            self.tell::<settings::Set>([("modelFavorites".to_string(), list)].into_iter().collect());
        }
    }

    /// Creates the conversation of a draft, whose prompt follows it. One of no project has the folder of those first.
    pub(super) fn begin(&mut self, ctx: &Context, shown: Shown, prompt: Queued) {
        let shown = self.composer.drafts.named(shown);
        let written = self.composer.drafts.of(shown);
        let chosen = written.choice.clone().or_else(|| choices::first(&self.store));
        if chosen.is_none() && !self.store.knows_agents() {
            return self.wait_early(shown, Box::new(prompt), false);
        }
        let Some(choice) = chosen else {
            written.back(prompt);
            self.store.problems.say(self.words.say(NO_AGENT));
            return;
        };
        (self.store.mode, self.sidebar.kept.mode) = (Some(choice.permission_mode), Some(choice.permission_mode));
        let follows = !written.is_free();
        if (!self.store.connected || written.is_owing() || follows) && !shown.is_private() {
            // The core sends it by itself, once it hears of it and has its files, after what waits there already.
            written.choice = Some(choice);
            written.send_held(prompt);
            // The page shows what waits and goes on with its conversation. A phone has no other.
            if follows || phone::is_on(ctx) {
                return;
            }
            return self.visit(self.vacant(Shown::draft_of(shown.draft().flatten())));
        }
        written.hold(&prompt);
        match shown.draft().flatten().or_else(|| self.store.apart()) {
            Some(project) => self.create(shown, project, choice, prompt),
            None => self.link.try_ask::<projects::Drafts>(Empty {}, move |answer| match answer {
                Ok(project) => News::Apart(project, shown, prompt),
                Err(problem) if link::is_cut(&problem) => News::Cut(shown, prompt.into(), None),
                Err(problem) => News::NotSent(shown, prompt, problem.message),
            }),
        }
    }

    fn create(&mut self, shown: Shown, project_id: ProjectId, choice: Choice, prompt: Queued) {
        let isolated = self.composer.drafts.of(shown).begins(&prompt.id);
        let asked = ready::asked(shown, project_id, choice, isolated);
        let preparation_id = self.composer.drafts.ready.take(&self.link, &asked, &prompt.id);
        let first = ready::first(&prompt);
        // The core knows by its name one that comes again.
        let client_request_id = Some(prompt.id.clone());
        self.make(shown, prompt, threads::CreateParams { preparation_id, first, client_request_id, ..asked });
    }

    pub(super) fn make(&self, shown: Shown, prompt: Queued, asked: threads::CreateParams) {
        let again = asked.clone();
        self.link.try_ask::<threads::Create>(asked, move |answer| match answer {
            Ok(thread) => match thread.read() {
                Ok(thread) => News::Created(Box::new(thread), Some((shown, prompt))),
                Err(error) => News::NotSent(shown, prompt, error.to_string()),
            },
            Err(problem) if link::is_cut(&problem) => News::Cut(shown, prompt.into(), Some(again.into())),
            Err(problem) if again.preparation_id.is_some() && ready::is_lost(&problem) => {
                News::Then(Order::Begin(shown, prompt.into(), again.into()).into())
            }
            Err(problem) => News::NotSent(shown, prompt, problem.message),
        });
    }

    /// What was made ready for this one is not there any more: it begins as any other.
    pub(super) fn begin_anew(&self, shown: Shown, prompt: Queued, mut asked: threads::CreateParams) {
        if let Some(lost) = asked.preparation_id.take() {
            ready::give_back(&self.link, lost);
        }
        self.make(shown, prompt, asked);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::Words;

    #[test]
    fn a_star_waits_for_the_others_to_be_known() {
        let folder = std::env::temp_dir().join(format!("boite-star-{}", std::process::id()));
        // No core answers there: the window never hears which stars there are.
        let mut app = App::new(&Context::default(), folder.clone(), Words::of("en")).unwrap();
        app.star("echo".into(), "echo-1".into(), "Echo".into());
        assert!(app.store.favorites.is_empty(), "a list of one would take the place of what the core has");
        drop(app);
        let _ = std::fs::remove_dir_all(folder);
    }
}
