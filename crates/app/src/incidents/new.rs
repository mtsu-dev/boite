//! The form where a person says what is wrong.

use super::{Hand, PRIORITIES, list::projects, of, register::tags_in};
use crate::{
    app::Order,
    form::{Field, Form},
    pages::mcp::typed,
    sheet::Look,
    texts::{CANCEL, PROJECT, Text},
};
use api::{
    ProjectId,
    incidents::{Create, CreateParams, LONGEST_TITLE, Priority},
};

const TITLE: Text = Text("What is wrong?", "Qu'est-ce qui ne va pas ?");
const BODY: Text = Text("More about it", "Précisions");
const PRIORITY: Text = Text("Priority", "Priorité");
const TAGS: Text = Text("Tags, separated by spaces", "Étiquettes, séparées par des espaces");
const REPORT: Text = Text("Report it", "Le signaler");
const CHOOSE: Text = Text("Choose", "Choisir");

/// What they wrote of it so far.
#[derive(Clone, Default)]
pub struct New {
    pub project: Option<ProjectId>,
    title: String,
    body: String,
    priority: Priority,
    tags: String,
    /// The core was asked to keep it.
    pub sent: bool,
}

impl New {
    fn params(&self) -> Option<CreateParams> {
        let title = self.title.trim();
        let body = Some(self.body.trim()).filter(|body| !body.is_empty()).map(Into::into);
        (!title.is_empty() && title.chars().count() <= LONGEST_TITLE).then_some(CreateParams {
            scope: of(self.project?),
            title: title.into(),
            body,
            priority: Some(self.priority),
            tags: Some(tags_in(&self.tags)),
            fingerprint: None,
        })
    }
}

pub fn show(form: &mut Form, hand: &mut Hand) {
    let new = &mut hand.new;
    let (words, theme, store) = (form.view.set.words, form.view.set.theme, form.view.store);
    let mut leaves = false;
    form.card("", |form| {
        let mut all = projects(form);
        if new.project.is_none() {
            all.insert(0, (None, words.say(CHOOSE).into()));
        }
        if let Some(project) = form.pick(words.say(PROJECT), "", &all, new.project) {
            new.project = project;
        }
        let wide = Field { wide: 420.0, ..Field::default() };
        typed(form, words.say(TITLE), "", &mut new.title, wide);
        typed(form, words.say(BODY), "", &mut new.body, Field { wide: f32::INFINITY, tall: true, ..wide });
        let all = PRIORITIES.map(|(priority, _, name)| (priority, words.say(name).to_string()));
        if let Some(priority) = form.pick(words.say(PRIORITY), "", &all, new.priority) {
            new.priority = priority;
        }
        typed(form, words.say(TAGS), "", &mut new.tags, wide);
        let told = store.facts.of::<Create>();
        if let Some(Err(reason)) = told {
            form.remark(reason, theme.danger);
        }
        let rect = form.room(56.0);
        let mut right = rect.right();
        let params = new.params();
        form.part("report", params.is_some() && !(new.sent && told.is_none()), |form| {
            let reports = form.end(&mut right, rect.center().y, (None, words.say(REPORT)), Look::Primary).clicked();
            if let Some(params) = params.filter(|_| reports) {
                new.sent = true;
                form.orders.push(Order::Unlearn(|facts| facts.forget::<Create>()));
                form.orders.push(Order::learn::<Create>(params));
            }
        });
        leaves = form.end(&mut right, rect.center().y, (None, words.say(CANCEL)), Look::Bare).clicked();
    });
    if leaves {
        form.orders.push(Order::Unlearn(|facts| facts.forget::<Create>()));
        (hand.new, hand.reports) = (New::default(), false);
    }
}
