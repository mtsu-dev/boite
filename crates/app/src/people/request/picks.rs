//! What a person picks for a yes when it is not what was found for them: another project, or the conversation that
//! answers.

use super::{super::accept, ACCEPT};
use crate::{
    form::{CONTROL, Field, Form},
    menu,
    texts::Text,
    theme::icon,
};
use api::{ProjectId, ThreadId, contacts::Request};
use egui::pos2;

const ACCEPT_OTHER: Text = Text("Accept into another project", "Accepter dans un autre projet");
const SEARCH: Text = Text("Search conversations and mochis", "Chercher une conversation ou un mochi");
const NOTHING: Text = Text("No conversation here yet", "Aucune conversation ici pour l'instant");
const NO_MATCH: Text = Text("No conversation matches \"{}\"", "Aucune conversation ne correspond à «\u{a0}{}\u{a0}»");
/// How many conversations show at once.
const PICKS: usize = 6;

/// The other projects a yes can share.
pub fn another(
    form: &Form,
    asked: &Request,
    (left, middle): (f32, f32),
    chosen: Option<ProjectId>,
) -> Option<ProjectId> {
    let set = form.view.set;
    let id = form.ui.scope_id().with(("into", &asked.id));
    let pressed = menu::small(form.ui, set, id, pos2(left + 14.0, middle), icon::MORE, set.words.say(ACCEPT_OTHER));
    let mut into = None;
    menu::under(&pressed, |ui| {
        menu::head(ui, set, set.words.say(ACCEPT_OTHER));
        for project in accept::projects(form.view.store) {
            if menu::choice(ui, set, Some(project.id) == chosen, &project.name, None) {
                into = Some(project.id);
            }
        }
    });
    into
}

/// The conversations here, by their titles: the person picks the one that answers.
pub fn conversation(form: &mut Form) -> Option<ThreadId> {
    let (words, store) = (form.view.set.words, form.view.store);
    let rect = form.more(CONTROL + 8.0);
    let place = rect.with_max_y(rect.top() + CONTROL);
    form.write(place, words.say(SEARCH), "", Field { hint: words.say(SEARCH), stays: true, ..Field::default() });
    let asked = form.held(words.say(SEARCH)).unwrap_or_default().trim().to_lowercase();
    let own = store.people.state.as_ref().and_then(|state| state.bot.as_ref()?.thread_id.parse().ok());
    let mut all: Vec<_> = store
        .threads
        .iter()
        .filter(|thread| thread.parent_thread_id.is_none() && !thread.incognito && Some(thread.id) != own)
        .filter(|thread| thread.title.to_lowercase().contains(&asked))
        .collect();
    all.sort_by_key(|thread| std::cmp::Reverse(thread.updated_at));
    if all.is_empty() {
        let none = if asked.is_empty() { words.say(NOTHING).into() } else { words.fill(NO_MATCH, asked) };
        form.remark(&none, form.view.set.theme.muted);
    }
    let mut picked = None;
    for thread in all.into_iter().take(PICKS) {
        let project = thread.project_id.and_then(|project| Some(&*store.project(project)?.name)).unwrap_or_default();
        form.part(thread.id, true, |form| {
            if form.does(&thread.title, project, words.say(ACCEPT)) {
                picked = Some(thread.id);
            }
        });
    }
    picked
}
