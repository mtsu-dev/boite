//! What is under the switch of Discord: what is shared, what the friends of the person see, and where.

use crate::{
    app::Order,
    experiments::Experiment,
    form::Form,
    pages::table,
    pictures,
    texts::Text,
    theme::{Face, RADIUS_LG, RADIUS_MD, RADIUS_SM, TEXT_BODY, TEXT_META, Theme},
};
use api::Time;
use egui::{Id, Rect, Role, Sense, StrokeKind, TextureHandle, TextureOptions, WidgetInfo, pos2, vec2};
use serde_json::Value;
use std::time::Duration;

const PROJECTS_ABOUT: Text = Text(
    "Your friends see which project the agents work on. Off: only how many agents and sub agents work",
    "Vos amis voient sur quel projet travaillent les agents. Désactivé\u{a0}: seulement combien d'agents et de sous-agents travaillent",
);
const WHIPS: Text = Text("Show whips cracked today", "Afficher les coups de fouet du jour");
const WHIPS_ABOUT: Text = Text(
    "Your friends see how many times you cracked the Whip today, on every machine. The count starts again at midnight",
    "Vos amis voient combien de fois vous avez fait claquer le fouet aujourd'hui, sur toutes vos machines. Le compteur repart à zéro à minuit",
);
const PREVIEW: Text = Text("What your friends see", "Ce que voient vos amis, toujours en anglais");
const PLAYING: Text = Text("Playing", "Joue à");
const ELAPSED: Text = Text("{} elapsed", "{} écoulées");
const NONE: Text = Text(
    "No chat app is listening on this computer. Open Discord, Vesktop or another client with rich presence: it shows up within 15 seconds.",
    "Aucune application de discussion n'écoute sur cet ordinateur. Ouvrez Discord, Vesktop ou un autre client qui affiche ce statut\u{a0}: il apparaît en moins de 15 secondes.",
);
const SHOWN_IN: Text = Text("Shown in {}", "Affiché dans {}");
const UNNAMED: Text = Text("a client without an account name", "un client sans nom de compte");
const ELSEWHERE: Text = Text(
    "Shows only from the desktop app, connected to the Boite on this computer",
    "S'affiche seulement depuis l'application de bureau, connectée au Boite de cet ordinateur",
);

const WIDE: f32 = 352.0;
const LOGO: f32 = 60.0;

/// What a build is called there, and its mark.
fn brand(version: &str) -> (&'static str, &'static [u8]) {
    match version.split_once('-').map(|(_, rest)| rest.split('.').next().unwrap_or_default()) {
        None => ("Boite", include_bytes!("../../icons/boite.png")),
        Some("nightly") => {
            ("boite (de nuit)", include_bytes!("../../../../apps/shell/src-tauri/icons-nightly/128x128.png"))
        }
        Some(_) => ("Boite Dev", include_bytes!("../../../../apps/shell/src-tauri/icons-dev/128x128.png")),
    }
}

/// As Discord counts: `04:41`, `1:02:09`.
fn clock(since: Time) -> String {
    let total = (Time::now().0 - since.0).max(0) / 1000;
    let (hours, minutes, seconds) = (total / 3600, total / 60 % 60, total % 60);
    if hours > 0 { format!("{hours}:{minutes:02}:{seconds:02}") } else { format!("{minutes:02}:{seconds:02}") }
}

/// All of it, while the switch above is on.
pub fn card(form: &mut Form, projects: &str) {
    let words = form.view.set.words;
    let is_on = |key| table::value(&form.view, key) == &Value::Bool(true);
    let whips = is_on("window.presence.whips");
    let tried = table::value(&form.view, "window.experiments");
    let has_whip = serde_json::to_value(Experiment::Whip)
        .is_ok_and(|whip| tried.as_array().is_some_and(|tried| tried.contains(&whip)));
    let mut all = vec![("window.presence.projects", projects, PROJECTS_ABOUT, is_on("window.presence.projects"))];
    if whips || has_whip {
        all.push(("window.presence.whips", words.say(WHIPS), WHIPS_ABOUT, whips));
    }
    for (key, name, about, on) in all {
        form.about(words.say(about));
        if form.switch(name, "", on) {
            form.orders.push(Order::Set(key, Value::Bool(!on)));
        }
    }
    preview(form);
    status(form);
}

fn preview(form: &mut Form) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let Some(told) = &form.view.store.presence.told else { return };
    form.note(words.say(PREVIEW), theme.muted);
    let has_button = told.button.is_some();
    let tall = 12.0 + 18.0 + 8.0 + 76.0 + if has_button { 40.0 } else { 0.0 } + 12.0;
    let room = form.more(tall + 14.0);
    let place = Rect::from_min_size(room.min, vec2(room.width().min(WIDE), tall));
    form.ui.painter().rect(place, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
    let inside = place.shrink(12.0);
    let text = |face, size, ink| Theme::text(face, size, ink);
    let playing = words.say(PLAYING).to_uppercase();
    form.read(inside.min, set.line(playing, text(Face::Title, TEXT_META, theme.muted), inside.width()), theme.muted);
    let (name, mark) = brand(&form.view.store.boite);
    let logo = Rect::from_min_size(inside.min + vec2(0.0, 34.0), vec2(LOGO, LOGO));
    let id = Id::unique(("brand", name));
    let known = form.ui.data(|data| data.get_temp::<TextureHandle>(id));
    let picture = known.unwrap_or_else(|| {
        let made = pictures::read(mark, 128).unwrap_or_default();
        let made = form.ui.ctx().load_texture(name, made, TextureOptions::LINEAR);
        form.ui.data_mut(|data| data.insert_temp(id, made.clone()));
        made
    });
    egui::Image::new((picture.id(), logo.size())).corner_radius(RADIUS_MD).paint_at(form.ui, logo);
    let since = told.started_at.map(|since| words.fill(ELAPSED, clock(since)));
    let lines = [
        Some((name, Face::Title, theme.foreground)),
        Some((&*told.details, Face::Text, theme.foreground)),
        told.state.as_deref().map(|state| (state, Face::Text, theme.foreground)),
        since.as_deref().map(|since| (since, Face::Text, theme.muted)),
    ];
    let wide = inside.width() - LOGO - 12.0;
    let lines: Vec<_> = lines
        .into_iter()
        .flatten()
        .map(|(said, face, ink)| (set.line(said, text(face, TEXT_BODY, ink), wide), ink))
        .collect();
    let tall: f32 = lines.iter().map(|(line, _)| line.size().y).sum();
    let mut at = pos2(logo.right() + 12.0, logo.center().y - tall / 2.0);
    for (line, ink) in lines {
        let below = line.size().y;
        form.read(at, line, ink);
        at.y += below;
    }
    if let Some(button) = &told.button {
        let ground = Rect::from_min_max(pos2(inside.left(), inside.bottom() - 28.0), inside.max);
        form.ui.painter().rect_filled(ground, RADIUS_SM, theme.surface_3);
        let said = set.line(button, text(Face::Medium, TEXT_BODY, theme.foreground), ground.width());
        form.ui.painter().galley(ground.center() - said.size() / 2.0, said, theme.foreground);
    }
    if since.is_some() {
        form.ui.ctx().request_repaint_after(Duration::from_secs(1));
    }
}

/// Which chat apps show it now.
fn status(form: &mut Form) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let Some(status) = &form.view.store.presence.status else { return };
    let targets = match status {
        None => return form.remark(words.say(ELSEWHERE), theme.muted),
        Some(status) if status.targets.is_empty() => return form.remark(words.say(NONE), theme.muted),
        Some(status) => &status.targets,
    };
    let names: Vec<_> = targets.iter().map(|one| one.user.as_deref().unwrap_or(words.say(UNNAMED))).collect();
    let sockets: Vec<_> = targets.iter().map(|one| &*one.socket).collect();
    let place = form.more(30.0);
    let middle = place.top() + 9.0;
    form.ui.painter().circle_filled(pos2(place.left() + 4.0, middle), 4.0, theme.success);
    let said = words.fill(SHOWN_IN, names.join(", "));
    let id = form.ui.scope_id().with("shown in");
    let read = form.ui.interact(place, id, Sense::hover());
    read.widget_info(|| WidgetInfo::labeled(Role::Label, true, &said));
    let line = |text: &str, face, room| set.line(text, Theme::text(face, TEXT_META, theme.muted), room);
    let said = line(&said, Face::Text, place.width() * 0.6);
    let left = place.left() + 16.0;
    let after = left + said.size().x + 8.0;
    form.ui.painter().galley(pos2(left, middle - said.size().y / 2.0), said, theme.muted);
    let sockets = line(&sockets.join(" · "), Face::Mono, (place.right() - after).max(0.0));
    form.ui.painter().galley(pos2(after, middle - sockets.size().y / 2.0), sockets, theme.muted.gamma_multiply(0.8));
}

#[cfg(test)]
mod tests {
    use super::brand;

    #[test]
    fn a_build_goes_by_its_name() {
        let names = ["2.0.0", "2.0.0-nightly.20261111.1", "2.0.0-test.0"].map(|version| brand(version).0);
        assert_eq!(names, ["Boite", "boite (de nuit)", "Boite Dev"]);
    }
}
