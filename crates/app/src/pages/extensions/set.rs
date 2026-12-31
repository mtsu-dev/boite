//! The settings that an extension declares, drawn as those of Boite are. A switch, a choice and a slider that is let go
//! are kept at once, and what is typed once its person is done with it. What is refused stays there with the reason.

use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form},
    sheet::{ring, steps},
    texts::Text,
    theme::{Face, TEXT_META, Theme},
};
use api::plugins::{Plugin, SetSettings, SetSettingsParams, Setting, SettingKind};
use egui::{Key, Rect, Role, Sense, WidgetInfo, pos2, vec2};
use serde_json::{Value, json};
use std::collections::HashMap;

const MUST: Text = Text("Must be {}.", "Doit être {}.");
/// A text is no longer.
const LONGEST: usize = 1000;

/// What a person set one to, until the core has it.
struct Draft {
    said: String,
    sent: Option<(Mark, Value)>,
    /// How many answers had come once it was taken.
    taken: Option<u64>,
    wrong: Option<String>,
}

#[derive(Default)]
pub struct Drafts(HashMap<String, Draft>);

fn written(value: &Value) -> String {
    value.as_str().map_or_else(|| value.to_string(), String::from)
}

/// What a value has to be, when it is not. The words are those of the contracts, in the English of every manifest.
fn problem(setting: &Setting, value: &Value) -> Option<String> {
    match setting.kind {
        SettingKind::Switch => (!value.is_boolean()).then(|| "true or false".into()),
        SettingKind::Text => {
            let is_line = |text: &str| text.chars().count() <= LONGEST && !text.contains(['\n', '\r']);
            let is_right = value.as_str().is_some_and(is_line);
            (!is_right).then(|| format!("a string of at most {LONGEST} characters on one line"))
        }
        SettingKind::Select => {
            let all: Vec<_> = setting.options.iter().flatten().map(|option| &*option.value).collect();
            let is_one = value.as_str().is_some_and(|value| all.contains(&value));
            (!is_one).then(|| format!("one of {}", all.join(", ")))
        }
        SettingKind::Number | SettingKind::Slider => {
            let Setting { min, max, step, .. } = setting;
            let from = min.map(|min| format!(" from {min}")).unwrap_or_default();
            let range = [
                min.map(|min| format!("at least {min}")),
                max.map(|max| format!("at most {max}")),
                step.map(|step| format!("a multiple of {step}{from}")),
            ];
            let is_right = value.as_f64().is_some_and(|value| {
                let steps = step.map_or(0.0, |step| (value - min.unwrap_or_default()) / step);
                min.is_none_or(|min| value >= min)
                    && max.is_none_or(|max| value <= max)
                    && (steps - steps.round()).abs() < 1e-9
            });
            let said: Vec<_> = ["a number".into()].into_iter().chain(range.into_iter().flatten()).collect();
            (!is_right).then(|| said.join(", "))
        }
    }
}

/// What it is set to: what was kept while that is still right.
fn value(plugin: &Plugin, setting: &Setting) -> Value {
    let kept = plugin.setting_values.get(&setting.key).filter(|kept| problem(setting, kept).is_none());
    kept.unwrap_or(&setting.default).clone()
}

/// A number as JSON has it: one without a fraction is whole.
fn number(value: f64) -> Value {
    if value.fract() == 0.0 && value.abs() < 9e15 { json!(value as i64) } else { json!(value) }
}

fn is_same(one: &Value, other: &Value) -> bool {
    one == other || one.as_f64().is_some_and(|number| other.as_f64() == Some(number))
}

impl Drafts {
    pub fn show(&mut self, form: &mut Form, plugin: &Plugin) {
        for setting in &plugin.settings {
            let now = value(plugin, setting);
            self.settle(form, setting, &now);
            form.part(&setting.key, true, |form| self.one(form, plugin, setting, &now));
        }
    }

    /// Forgets what the core has by now, and keeps why it refused.
    fn settle(&mut self, form: &Form, setting: &Setting, now: &Value) {
        let facts = &form.view.store.facts;
        let Some(draft) = self.0.get_mut(&setting.key) else { return };
        let Some((mark, sent)) = &draft.sent else { return };
        let is_there = is_same(sent, now);
        match facts.to::<SetSettings>(*mark) {
            Some(Err(reason)) => (draft.sent, draft.wrong) = (None, Some(reason.into())),
            Some(Ok(_)) if is_there || draft.taken.is_some_and(|came| facts.came > came + 1) => {
                self.0.remove(&setting.key);
            }
            Some(Ok(_)) => draft.taken = draft.taken.or(Some(facts.came)),
            None => {}
        }
    }

    fn one(&mut self, form: &mut Form, plugin: &Plugin, setting: &Setting, now: &Value) {
        let (name, about) = (&*setting.label, setting.description.as_deref().unwrap_or_default());
        let draft = self.0.get(&setting.key);
        let sent = draft.and_then(|draft| draft.sent.as_ref()).map_or(now, |(_, sent)| sent);
        let said = draft.map_or_else(|| written(now), |draft| draft.said.clone());
        let next = match setting.kind {
            SettingKind::Switch => {
                let on = sent.as_bool().unwrap_or_default();
                form.switch(name, about, on).then(|| json!(!on))
            }
            SettingKind::Select => {
                let options = setting.options.as_deref().unwrap_or_default();
                let all: Vec<_> = options.iter().enumerate().map(|(nth, one)| (nth, one.label.clone())).collect();
                let at = options.iter().position(|one| Some(&*one.value) == sent.as_str()).unwrap_or(usize::MAX);
                form.menu(name, about, &all, at).map(|nth| json!(options[nth].value))
            }
            SettingKind::Slider => slider(form, setting, sent),
            SettingKind::Number => {
                let look = Field { wide: 120.0, ..Field::default() };
                let text = form.field(name, about, &said, look);
                text.map(|text| {
                    let text = text.trim().replace(',', ".");
                    text.parse().ok().filter(|number: &f64| number.is_finite()).map_or(json!(text), number)
                })
            }
            SettingKind::Text => form.field(name, about, &said, Field::default()).map(Value::String),
        };
        if let Some(next) = next {
            self.set(form, plugin, setting, (next, now));
        }
        if let Some(wrong) = self.0.get(&setting.key).and_then(|draft| draft.wrong.as_ref()) {
            form.remark(wrong, form.view.set.theme.danger);
        }
    }

    fn set(&mut self, form: &mut Form, plugin: &Plugin, setting: &Setting, (next, now): (Value, &Value)) {
        let is_sent = self.0.get(&setting.key).is_some_and(|draft| draft.sent.is_some());
        if !is_sent && is_same(&next, now) {
            self.0.remove(&setting.key);
            return;
        }
        let mut draft = Draft { said: written(&next), sent: None, taken: None, wrong: None };
        if let Some(expected) = problem(setting, &next) {
            draft.wrong = Some(form.view.set.words.fill(MUST, expected));
        } else {
            let mark = Mark::next();
            let values = json!({ &setting.key: &next });
            let params = SetSettingsParams { id: plugin.id.clone(), values };
            form.orders.push(Order::learn_to::<SetSettings>(mark, params));
            draft.sent = Some((mark, next));
        }
        self.0.insert(setting.key.clone(), draft);
    }
}

/// From where to where a slider goes. A manifest may say only where it begins, past the end that others have.
fn range(setting: &Setting) -> (f64, f64) {
    let min = setting.min.unwrap_or_else(|| setting.max.map_or(0.0, |max| max.min(0.0)));
    (min, setting.max.unwrap_or(100.0).max(min))
}

/// The value at a share of the range, on a step.
fn on_step(setting: &Setting, value: f64) -> f64 {
    let (min, max) = range(setting);
    let Some(step) = setting.step.filter(|step| *step > 0.0) else { return value.clamp(min, max) };
    // The last step may be short of the end.
    let last = ((max - min) / step + 1e-9).floor();
    let steps = ((value - min) / step).round().clamp(0.0, last);
    let exact = min + steps * step;
    (exact * 1e9).round() / 1e9
}

/// A line with a slider. Gives the value once it is let go, or moved from the keyboard.
fn slider(form: &mut Form, setting: &Setting, now: &Value) -> Option<Value> {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let (min, max) = range(setting);
    let now = now.as_f64().unwrap_or(min);
    let place = form.line(&setting.label, setting.description.as_deref().unwrap_or_default(), 220.0);
    let line = Rect::from_center_size(place.center() - vec2(24.0, 0.0), vec2(172.0, 4.0));
    let moved =
        form.ui.interact(line.expand2(vec2(8.0, 12.0)), form.ui.scope_id().with("slider"), Sense::click_and_drag());
    let pointed = moved.interact_pointer_pos().map(|at| {
        on_step(setting, min + f64::from(((at.x - line.left()) / line.width()).clamp(0.0, 1.0)) * (max - min))
    });
    let is_over = moved.drag_stopped() || moved.clicked();
    let shown = pointed.unwrap_or(now);
    let mut next = pointed.filter(|_| is_over);
    moved.widget_info(|| WidgetInfo::labeled(Role::Slider, form.ui.is_enabled(), &setting.label));
    let by = setting.step.unwrap_or((max - min) / 100.0);
    let asked = steps(form.ui, &moved, Some(min..=max));
    if asked != 0 && form.ui.is_enabled() {
        next = next.or(Some(on_step(setting, now + asked as f64 * by)));
    }
    if moved.has_focus() && form.ui.is_enabled() {
        let filter = egui::EventFilter { horizontal_arrows: true, vertical_arrows: true, ..Default::default() };
        form.ui.memory_mut(|memory| memory.set_focus_lock_filter(moved.id, filter));
        let ways = [(Key::ArrowRight, by), (Key::ArrowUp, by), (Key::ArrowLeft, -by), (Key::ArrowDown, -by)];
        let steps: f64 =
            form.ui.input(|input| ways.iter().filter(|(key, _)| input.key_pressed(*key)).map(|(_, by)| *by).sum());
        let ends = form.ui.input(|input| [Key::Home, Key::End].map(|key| input.key_pressed(key)));
        next = next.or((steps != 0.0).then(|| on_step(setting, now + steps)));
        next = next.or(ends[0].then_some(min)).or(ends[1].then(|| on_step(setting, max)));
        ring(form.ui, line.expand(8.0), theme);
    }
    let value = next.unwrap_or(shown);
    form.ui.ctx().accesskit_node_builder(moved.id, |node| node.set_numeric_value(value));
    let share = if max > min { ((value - min) / (max - min)).clamp(0.0, 1.0) as f32 } else { 0.0 };
    let knob = pos2(line.left() + line.width() * share, line.center().y);
    let painter = form.ui.painter();
    painter.rect_filled(line, 2, theme.surface_3);
    painter.rect_filled(line.with_max_x(knob.x), 2, theme.accent);
    painter.circle(knob, 7.0, theme.accent, Theme::hairline(theme.edge));
    let said = set.line(number(value).to_string(), Theme::text(Face::Text, TEXT_META, theme.muted), 48.0);
    let at = pos2(place.right() - said.size().x, line.center().y - said.size().y / 2.0);
    painter.galley(at, said, theme.muted);
    next.filter(|next| (next - now).abs() > 1e-9).map(number)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setting(more: Value) -> Setting {
        let mut all = json!({ "key": "a", "label": "A", "default": 0 });
        more.as_object().unwrap().iter().for_each(|(name, value)| all[name] = value.clone());
        serde_json::from_value(all).unwrap()
    }

    #[test]
    fn a_value_that_the_manifest_does_not_take_is_said_as_the_contracts_do() {
        let volume = setting(json!({ "type": "slider", "min": 1, "max": 10, "step": 3 }));
        let says = |value: Value| problem(&volume, &value);
        assert_eq!(says(json!(7)), None);
        let whole = "a number, at least 1, at most 10, a multiple of 3 from 1";
        assert_eq!(says(json!(8)).as_deref(), Some(whole));
        assert_eq!(says(json!("many")).as_deref(), Some(whole));
        let text = setting(json!({ "type": "text", "default": "" }));
        assert!(problem(&text, &json!("a\nb")).is_some() && problem(&text, &json!("a b")).is_none());
    }

    #[test]
    fn a_slider_stands_on_its_steps() {
        let volume = setting(json!({ "type": "slider", "min": 0, "max": 1, "step": 0.1 }));
        assert_eq!([0.34, 0.99, 7.0].map(|value| on_step(&volume, value)), [0.3, 1.0, 1.0]);
        let short = setting(json!({ "type": "slider", "min": 0, "max": 10, "step": 4 }));
        assert_eq!(on_step(&short, 10.0), 8.0, "the end is on no step");
        assert_eq!((number(3.0), number(0.3)), (json!(3), json!(0.3)));
    }

    #[test]
    fn a_slider_whose_ends_are_the_wrong_way_round_stays_where_it_is() {
        for (more, only) in [
            (json!({ "type": "slider", "min": 1000 }), 1000.0),
            (json!({ "type": "slider", "min": 1000, "step": 50 }), 1000.0),
            (json!({ "type": "slider", "min": 5, "max": 1, "step": 1 }), 5.0),
        ] {
            assert_eq!(on_step(&setting(more), 1200.0), only);
        }
        assert_eq!(on_step(&setting(json!({ "type": "slider", "max": -5 })), 3.0), -5.0);
    }
}
