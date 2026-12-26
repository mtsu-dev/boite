//! Conversations that are not sent yet: which one is shown, where it will begin, and what it runs on.

use super::{App, Shown};
use crate::{
    choices,
    drafts::{Unsent, Wish},
    naming::same,
    store::News,
    texts::Text,
};
use api::{
    Empty, ProjectId, Time,
    composer::{Choice, Queued},
    projects,
    rules::{Items, Name},
    settings::{self, FavoriteModel, ModelFavorite, ModelFavorites},
    threads::{self, UpdateParams},
};

const NO_AGENT: Text =
    Text("No agent is ready: sign in to one first", "Aucun agent n'est prêt : connectez-vous d'abord à l'un d'eux");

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
            Wish::Delete(draft) => self.composer.drafts.of(draft).delete(),
            Wish::Settle(project) => {
                from.draft().filter(|here| *here != project)?;
                let to = self.composer.drafts.vacant(project);
                self.composer.drafts.carry(from, to);
                self.visit(to);
            }
            Wish::Incognito => {
                from.draft()?;
                let to = if from.is_private() {
                    self.composer.drafts.vacant(self.store.apart())
                } else {
                    Shown::Unsent(Unsent::private())
                };
                self.composer.drafts.carry(from, to);
                self.go(to);
            }
        }
        Some(())
    }

    /// What the next prompt runs on: of the conversation in view, or of the one that begins here.
    pub(super) fn choose(&mut self, choice: Choice) {
        let Shown::Thread(id) = self.shown else {
            return self.composer.drafts.of(self.shown).choose(choice);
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
        let stars = &mut self.store.favorites;
        let before = stars.len();
        stars.retain(|star| star.provider_id.0 != agent || star.model.id.0 != id);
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
    pub(super) fn begin(&mut self, shown: Shown, prompt: Queued) {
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
        if !self.store.connected && !shown.is_private() {
            // The core sends it by itself, once it hears of it.
            written.choice = Some(choice);
            written.send(prompt, false);
            return self.visit(self.vacant(Shown::draft_of(shown.draft().flatten())));
        }
        match shown.draft().flatten().or_else(|| self.store.apart()) {
            Some(project) => self.create(shown, project, choice, prompt),
            None => self.link.try_ask::<projects::Drafts>(Empty {}, move |answer| match answer {
                Ok(project) => News::Apart(project, shown, prompt),
                Err(problem) => News::NotSent(shown, prompt, problem.message),
            }),
        }
    }

    fn create(&mut self, shown: Shown, project_id: ProjectId, choice: Choice, prompt: Queued) {
        let written = self.composer.drafts.of(shown);
        written.choice = None;
        let worktree = written.worktree.take().filter(|on| *on).map(|_| threads::NewWorktree::default());
        let Choice { provider_id, account_id, permission_mode, model, effort, speed } = choice;
        let params = threads::CreateParams {
            project_id,
            provider_id,
            account_id,
            title: None,
            cwd: None,
            worktree,
            model,
            effort,
            speed: speed.flatten(),
            permission_mode: Some(permission_mode),
            incognito: shown.is_private(),
            context: None,
            client_request_id: None,
            preparation_id: None,
            subscribe: false,
            first: None,
        };
        self.link.try_ask::<threads::Create>(params, move |answer| {
            let made = answer.map_err(|problem| problem.message);
            match made.and_then(|thread| thread.read().map_err(|error| error.to_string())) {
                Ok(thread) => News::Created(Box::new(thread), Some((shown, prompt))),
                Err(reason) => News::NotSent(shown, prompt, reason),
            }
        });
    }
}
