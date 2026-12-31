//! How a setting is drawn: from what its line says of it, whether this window keeps it or the core.

use super::{Page, halves, policy, which};
use crate::{
    app::{Order, View},
    form::{Field, Form, Signs},
    phone,
    store::Store,
    texts::Text,
};
use serde_json::Value;

/// The settings that go together, under a title.
pub struct Card {
    pub page: Page,
    /// None when the page has only this one.
    pub title: Option<Text>,
    pub tips: Tips,
    pub lines: &'static [Line],
}

/// Where the explanations of the lines of a card are.
pub enum Tips {
    /// Behind an `i` beside the name of each.
    Each,
    /// All behind the one of the title, after what that one says itself.
    Title(Option<Text>),
}

#[derive(Clone, Copy)]
pub struct Line {
    /// Where it is in the settings: names with a dot between them.
    pub key: &'static str,
    pub control: Control,
    pub name: Text,
    pub about: Option<Text>,
    /// What it is for is written under its name, and not behind an `i`.
    is_written: bool,
    /// What is written under its name beside the `i`.
    under: Option<Text>,
    /// What comes of each choice, written under the name of the line in the place of what it is for.
    pub says: &'static [Text],
    /// Drawn before the name of each choice.
    signs: Option<Signs>,
    /// The key of another that must be on, or chosen, for this one to do anything.
    needs: Option<&'static str>,
    /// The key of another that must be on for there to be this one at all, then what the core must have.
    under_key: Option<&'static str>,
    /// The experiment that it is a part of.
    tried: Option<&'static str>,
    feature: Option<&'static str>,
    /// It is there while something can be put behind the window.
    is_of_glass: bool,
    /// A phone has it elsewhere, or no use for it.
    is_wide: bool,
    /// It is about the installed program, which the page of a browser is not.
    is_of_program: bool,
    /// Only a machine of Windows does it: another says so, and the line can only be read.
    is_of_windows: bool,
    /// Drawn before its name.
    sign: Option<char>,
    /// The builds that have it, said after what it is for.
    stage: Option<(Text, Text)>,
    /// Drawn under it: what comes of what it is set to.
    then: Option<fn(&mut Form)>,
    /// A number that has half of the row, beside another one.
    is_half: bool,
    /// What is written under its name in the place of the rest, when this machine cannot do it.
    fails: Option<fn(&View) -> Option<Text>>,
}

/// What a person sets it with. Values are written as JSON.
#[derive(Clone, Copy)]
pub enum Control {
    Switch,
    /// On is this value, off is none.
    Given(&'static str),
    /// Whether a list has this word.
    Holds(&'static str),
    /// Whether a list does not have it.
    Lacks(&'static str),
    Number(u32, u32, Text),
    Choice(&'static [(&'static str, Text)]),
    /// A few words, with what they look like.
    Words(&'static str),
    /// One on each line.
    Lines(&'static str),
    /// The same of what may have spaces in it.
    Names(&'static str),
    /// What no line can say: it draws itself.
    Drawn(fn(&mut Form, &'static str)),
}

pub const fn line(key: &'static str, control: Control, name: Text, about: Option<Text>) -> Line {
    Line {
        key,
        control,
        name,
        about,
        is_written: false,
        under: None,
        says: &[],
        signs: None,
        needs: None,
        under_key: None,
        tried: None,
        feature: None,
        is_of_glass: false,
        is_wide: false,
        is_of_program: false,
        is_of_windows: false,
        sign: None,
        stage: None,
        then: None,
        is_half: false,
        fails: None,
    }
}

impl Line {
    pub const fn needs(self, key: &'static str) -> Self {
        Self { needs: Some(key), ..self }
    }

    /// One of those that show below a switch while it is on.
    pub const fn below(self, key: &'static str, sign: char) -> Self {
        Self { under_key: Some(key), sign: Some(sign), ..self }
    }

    /// The same without a sign, for one that draws all that is below.
    pub const fn shown_with(self, key: &'static str) -> Self {
        Self { under_key: Some(key), ..self }
    }

    /// One that is there while this experiment is on.
    pub const fn tried(self, experiment: &'static str) -> Self {
        Self { tried: Some(experiment), ..self }
    }

    pub const fn with(self, feature: &'static str) -> Self {
        Self { feature: Some(feature), ..self }
    }

    pub const fn of_glass(self) -> Self {
        Self { is_of_glass: true, ..self }
    }

    pub const fn wide(self) -> Self {
        Self { is_wide: true, ..self }
    }

    pub const fn program(self) -> Self {
        Self { is_of_program: true, ..self }
    }

    pub const fn windows(self) -> Self {
        Self { is_of_windows: true, ..self }
    }

    /// What each of its choices does. An older core that does not have the setting has no such line.
    pub const fn says(self, says: &'static [Text]) -> Self {
        Self { says, ..self }
    }

    pub const fn signs(self, signs: Signs) -> Self {
        Self { signs: Some(signs), ..self }
    }

    pub const fn under(self, said: Text) -> Self {
        Self { under: Some(said), ..self }
    }

    pub const fn staged(self, stage: (Text, Text)) -> Self {
        Self { stage: Some(stage), ..self }
    }

    pub const fn then(self, then: fn(&mut Form)) -> Self {
        Self { then: Some(then), ..self }
    }

    pub const fn half(self) -> Self {
        Self { is_half: true, ..self }
    }

    pub const fn fails(self, fails: fn(&View) -> Option<Text>) -> Self {
        Self { fails: Some(fails), ..self }
    }

    pub const fn written(self) -> Self {
        Self { is_written: true, ..self }
    }
}

const NOTHING: Value = Value::Null;
const WINDOWS_ONLY: Text = Text("Works only on a Windows machine.", "Fonctionne uniquement sur une machine Windows.");

/// What a setting is, or nothing when the core does not know it.
pub fn value<'a>(view: &View<'a>, key: &str) -> &'a Value {
    kept(view.store, key)
}

/// The name of what is chosen in a line that has a few choices.
pub fn chosen(view: &View, key: &str) -> Option<Text> {
    let line = super::lines::CARDS.iter().flat_map(|card| card.lines).find(|line| line.key == key)?;
    let Control::Choice(all) = line.control else { return None };
    let now = value(view, key).to_string();
    all.iter().find(|(is, _)| *is == now).map(|(_, name)| *name)
}

fn kept<'a>(store: &'a Store, key: &str) -> &'a Value {
    let mut parts = key.split('.');
    let top = parts.next().and_then(|top| store.settings.get(top));
    parts.try_fold(top.unwrap_or(&NOTHING), |at, part| at.get(part)).unwrap_or(&NOTHING)
}

/// One line by itself, after a sign, where another surface sets the same: only its name and its choices.
pub fn one(form: &mut Form, key: &str, sign: Option<char>) {
    let Some(line) = super::lines::CARDS.iter().flat_map(|card| card.lines).find(|line| line.key == key) else {
        return;
    };
    sign.into_iter().for_each(|sign| form.sign(sign));
    form.idle = !line.is_of_use(&form.view);
    form.lock(policy::holds(&form.view, line.key));
    Line { says: &[], signs: None, ..*line }.show(form, true);
}

impl Card {
    /// Draws its lines, and brings into view the one a person came for.
    pub fn show(&self, form: &mut Form, goal: &mut Option<&'static str>) {
        let (view, words) = (form.view, form.view.set.words);
        if !self.lines.iter().any(|line| line.is_there(&view)) {
            return;
        }
        // The head of a page on a phone may have said it.
        let is_said = |title: &Text| phone::is_on(view.set.ctx) && title.0 == self.page.name().0;
        let title = self.title.filter(|title| !is_said(title)).map_or("", |title| words.say(title));
        if let Tips::Title(about) = self.tips {
            form.explain(about.map(|about| ("", words.say(about))));
            let lines = self.lines.iter().filter(|line| !line.is_written && line.is_there(&view));
            form.explain(lines.filter_map(|line| Some((words.say(line.name), words.say(line.about?)))));
        }
        form.card(title, |form| {
            if self.page == Page::Experiments {
                which::applies(form, self.page, self.lines.iter().all(|line| line.key.starts_with("window.")));
            }
            let halves: Vec<_> = self.lines.iter().filter(|line| line.is_half).collect();
            for line in self.lines.iter().filter(|line| line.is_there(&view)) {
                if line.is_half {
                    // The first draws them all, and what comes of them.
                    if halves.first().is_some_and(|first| first.key == line.key) {
                        halves::show(form, &halves, goal);
                        halves.iter().filter_map(|line| line.then).for_each(|then| then(form));
                    }
                    continue;
                }
                let top = form.ui.cursor();
                form.part(line.name.0, line.is_of_use(&form.view), |form| {
                    form.lock(policy::holds(&form.view, line.key));
                    line.show(form, matches!(self.tips, Tips::Each));
                    line.then.into_iter().for_each(|then| then(form));
                });
                if goal.take_if(|goal| *goal == line.key).is_some() {
                    form.ui.scroll_to_rect(top.with_max_y(form.ui.cursor().top()), Some(egui::Align::Center));
                }
            }
        });
    }
}

impl Line {
    pub fn is_there(&self, view: &View) -> bool {
        let store = view.store;
        let is_on = |value: Option<&Value>| value == Some(&Value::Bool(true));
        (!self.is_of_glass || !store.materials.is_empty())
            && !(self.is_wide && phone::is_on(view.set.ctx))
            && !(self.is_of_program && cfg!(afar))
            && self.feature.is_none_or(|feature| is_on(store.features.get(feature)))
            && self.under_key.is_none_or(|key| is_on(Some(kept(store, key))))
            && (self.says.is_empty() || !store.has_settings() || !kept(store, self.key).is_null())
            && self.tried.is_none_or(|one| {
                kept(store, "window.experiments").as_array().is_some_and(|tried| tried.iter().any(|name| name == one))
            })
    }

    /// Why it does nothing on this machine, if it does not.
    pub(super) fn elsewhere(&self, view: &View) -> Option<String> {
        self.is_elsewhere(view.store).then(|| view.set.words.say(WINDOWS_ONLY).into())
    }

    pub(super) fn is_of_use(&self, view: &View) -> bool {
        !self.is_elsewhere(view.store)
            && (self.key.starts_with("window.") || view.store.has_settings())
            && self.needs.is_none_or(|key| !matches!(value(view, key), Value::Null | Value::Bool(false)))
    }

    fn is_elsewhere(&self, store: &Store) -> bool {
        self.is_of_windows && !store.os.is_empty() && store.os != "windows"
    }

    /// `explains` when it has the `i` that says what it is for.
    fn show(&self, form: &mut Form, explains: bool) {
        let (words, at) = (form.view.set.words, value(&form.view, self.key));
        let (name, about) = (words.say(self.name), self.about.map(|about| words.say(about)));
        if explains && !self.is_written {
            form.explain(about.map(|about| ("", about)));
            form.explain(self.stage.map(|(name, hint)| (words.say(name), words.say(hint))));
        }
        self.stage.into_iter().for_each(|(name, _)| form.stage(words.say(name)));
        let fails = self.fails.and_then(|fails| fails(&form.view));
        let under = self.is_elsewhere(form.view.store).then_some(WINDOWS_ONLY).or(fails).or(self.under);
        let under = under.map(|under| words.say(under));
        let about = under.or(about.filter(|_| self.is_written)).unwrap_or_default();
        let text = at.as_str().unwrap_or_default();
        self.sign.into_iter().for_each(|sign| form.sign(sign));
        let to = match self.control {
            Control::Switch => {
                let on = at.as_bool().unwrap_or_default();
                form.switch(name, about, on).then_some(Value::Bool(!on))
            }
            Control::Given(value) => form
                .switch(name, about, !at.is_null())
                .then(|| if at.is_null() { serde_json::from_str(value).unwrap_or_default() } else { Value::Null }),
            Control::Holds(word) | Control::Lacks(word) => {
                let held = at.as_array().cloned().unwrap_or_default();
                let has = held.iter().any(|one| one == word);
                let rest = held.into_iter().filter(|one| one != word);
                let on = has == matches!(self.control, Control::Holds(_));
                form.switch(name, about, on).then(|| rest.chain((!has).then(|| word.into())).collect())
            }
            Control::Number(least, most, unit) => {
                let now = if at.is_null() { String::new() } else { at.to_string() };
                let hint = format!("{least} - {most}");
                let hint = if most == u32::MAX { "" } else { &*hint };
                let field = Field { wide: 120.0, hint, unit: words.say(unit), ..Field::default() };
                form.field(name, about, &now, field).map(|text| number(&text))
            }
            Control::Choice(all) => {
                let all: Vec<_> = all.iter().map(|(value, text)| (*value, words.say(*text).to_string())).collect();
                let now = at.to_string();
                let nth = all.iter().position(|(value, _)| *value == now).unwrap_or_default();
                let about = self.says.get(nth).map_or(about, |says| words.say(*says));
                self.signs.into_iter().for_each(|signs| form.signs(signs, 12.0));
                form.pick(name, about, &all, &now).and_then(|chosen| serde_json::from_str(chosen).ok())
            }
            Control::Words(hint) => form.field(name, about, text, Field { hint, ..Field::default() }).map(written),
            Control::Drawn(draw) => {
                draw(form, words.say(self.name));
                None
            }
            Control::Lines(hint) | Control::Names(hint) => {
                let lines: Vec<_> = at.as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                let split = |text: String| match self.control {
                    Control::Names(_) => {
                        text.lines().map(str::trim).filter(|line| !line.is_empty()).map(Value::from).collect()
                    }
                    _ => text.split_whitespace().map(Value::from).collect(),
                };
                form.prose(name, about, &lines.join("\n"), hint).map(split)
            }
        };
        form.orders.extend(to.map(|to| Order::Set(self.key, to)));
    }
}

/// What was written as a number, or as it is: the core says why it does not take it.
pub(super) fn number(text: &str) -> Value {
    if text.trim().is_empty() { Value::Null } else { text.trim().parse::<u32>().map_or(text.into(), Value::from) }
}

fn written(text: String) -> Value {
    if text.trim().is_empty() { Value::Null } else { text.into() }
}

#[cfg(test)]
mod tests {
    use super::{Card, Line};
    use crate::{
        app::{HOME, Machines, Shown, View},
        form::{self, Written},
        kept::Kept,
        pages::{Page, lines::CARDS},
        sheet::Setter,
        store::{Change, Store},
        theme::Theme,
        words::Words,
    };
    use egui::{
        Context, RawInput, Rect,
        accesskit::{Role, Toggled},
        vec2,
    };

    /// A machine whose page is opened before it answered: a press then turned back on what was on.
    #[test]
    fn nothing_is_turned_before_the_core_said_what_is_on() {
        let has = |line: &Line| line.key == "asyncQuestions";
        let card: &Card = CARDS.iter().find(|card| card.lines.iter().any(has)).expect("its card");
        let (ctx, mut store) = (Context::default(), Store::default());
        Theme::install(&ctx);
        ctx.enable_accesskit();
        let draw = |store: &Store| {
            let screen = Rect::from_min_size(egui::Pos2::ZERO, vec2(900.0, 900.0));
            let input = RawInput { screen_rect: Some(screen), ..RawInput::default() };
            let mut frame = ctx.run_ui(input, |ui| {
                let set = &Setter { ctx: &ctx, theme: &Theme::of(&ctx), words: Words::of("en") };
                let machines = Machines::alone(store);
                let view = View { set, store, shown: Shown::Settings(Page::General), seat: HOME, machines };
                let kept = (&mut Written::default(), &mut Vec::new());
                form::page(ui, view, (screen, form::WIDE, "page"), kept, |form| card.show(form, &mut None));
            });
            frame.textures_delta.clear();
            let nodes = frame.platform_output.accesskit_update.expect("what a reader is told").nodes;
            let is_it = |node: &egui::accesskit::Node| {
                node.role() == Role::Switch && node.label() == Some("Let agents ask without stopping")
            };
            let switch = nodes.into_iter().map(|(_, node)| node).find(is_it).expect("the switch");
            (switch.is_disabled(), switch.toggled())
        };
        store.settings.insert("window".into(), serde_json::to_value(Kept::default()).expect("the window's"));
        assert!(draw(&store).0, "it can be turned");
        store.apply(Change::Settings(Box::default()));
        assert_eq!(draw(&store), (false, Some(Toggled::True)));
    }

    #[test]
    fn the_general_page_has_the_order_of_the_web() {
        let general = CARDS.iter().filter(|card| card.page.at(false) == Page::General);
        let titles: Vec<_> = general.filter_map(|card| card.title.map(|title| title.0)).collect();
        assert_eq!(
            titles,
            [
                "Conversation list",
                "In the conversation",
                "Notifications",
                "Agent replies",
                "Windows and sound",
                "What agents may do alone",
                "Workspace",
                "Worktrees",
                "Boite on this computer",
                "Discord rich presence",
            ]
        );
    }

    /// Followed through what is there at first, a key that leads nowhere is one that was written wrong.
    #[test]
    fn every_line_is_about_a_setting() {
        let mut all = serde_json::to_value(api::settings::Settings::default()).expect("settings");
        all["window"] = serde_json::to_value(Kept::default()).expect("the window's");
        all["cacheKeepalive"] = serde_json::json!({ "hours": 4 });
        all["discordPresence"] = false.into();
        all["autoCompact"]["cacheExpiryMinTokens"] = 60_000.into();
        all["autoCompact"]["cacheExpiryMinCacheSeconds"] = 1800.into();
        for line in CARDS.iter().flat_map(|card| card.lines) {
            for key in [Some(line.key), line.needs, line.under_key].into_iter().flatten() {
                let found = key.split('.').try_fold(&all, |at, part| at.get(part));
                assert!(found.is_some(), "{key} is no setting");
            }
        }
    }
}
