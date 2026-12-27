//! The devices that the machine of the core has, to open one here, and which tool is missing for the others.

use super::{Deed, Devices, OPENS};
use crate::{
    app::{Order, View},
    panel::{
        Wish,
        page::{Mark, Row, Rows},
    },
    sheet::{Look, icon_button, press},
    texts::{ON, REFRESH, RETURN, STARTING, Text},
    theme::{Face, TEXT_META, Theme, icon},
};
use api::mobiles::{Host, Listed, Missing, MobileId, Platform, Running};
use egui::{Id, Rect, Role, Sense, Ui, UiBuilder, WidgetInfo, pos2, vec2};

pub const ADD: Text = Text("Open a device", "Ouvrir un appareil");
const EMPTY: Text = Text(
    "No device is open in this conversation. Choose one below, or ask the agent to open one.",
    "Aucun appareil n'est ouvert dans cette conversation. Choisissez-en un ci-dessous, ou demandez à l'agent d'en ouvrir un.",
);
const NONE_OPEN: Text =
    Text("No device is open in this conversation.", "Aucun appareil n'est ouvert dans cette conversation.");
const NONE: Text = Text("No simulators or emulators were found on {}.", "Aucun simulateur ni émulateur trouvé sur {}.");
const STOPPED: Text = Text("Off", "Éteint");
const RUNS: Text = Text("Running", "Allumé");
const HEAD: f32 = 40.0;

/// Which tool the machine lacks, in the words of a person.
const fn lacks(missing: Missing) -> Text {
    match missing {
        Missing::Sdk => Text(
            "Android: Android Studio is not installed on {}. Install it there, then press Refresh.",
            "Android\u{a0}: Android Studio n'est pas installé sur {}. Installez-le sur cette machine, puis appuyez sur Actualiser.",
        ),
        Missing::PlatformTools => Text(
            "Android: the Android SDK on {} has no Platform-Tools. Add them in Android Studio's SDK Manager, then press Refresh.",
            "Android\u{a0}: le SDK Android de {} n'a pas les Platform-Tools. Ajoutez-les dans le SDK Manager d'Android Studio, puis appuyez sur Actualiser.",
        ),
        Missing::Emulator => Text(
            "Android: {} has no Android Emulator, so only connected phones and running emulators are listed. Add it in Android Studio's SDK Manager.",
            "Android\u{a0}: pas d'Android Emulator sur {}, seuls les téléphones branchés et les émulateurs déjà lancés sont listés. Ajoutez-le dans le SDK Manager d'Android Studio.",
        ),
        Missing::Mac => Text(
            "iOS: iOS Simulators run only on a Mac with Xcode.",
            "iOS\u{a0}: les simulateurs iOS ne tournent que sur un Mac avec Xcode.",
        ),
        Missing::Xcode => Text(
            "iOS: Xcode is not installed on {}. Install it there from the App Store, then press Refresh.",
            "iOS\u{a0}: Xcode n'est pas installé sur {}. Installez-le sur ce Mac depuis l'App Store, puis appuyez sur Actualiser.",
        ),
    }
}

impl Devices {
    pub(super) fn pick(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, words, theme) = (view.set, view.set.words, view.set.theme);
        let mut room = ui.max_rect();
        let is_first = self.sessions().is_empty();
        let is_any = matches!(&self.list, Some(Ok(list)) if !list.devices.is_empty());
        if is_first && matches!(self.list, Some(Ok(_))) {
            let said = words.say(if is_any { EMPTY } else { NONE_OPEN });
            let text = set.text(said, Theme::text(Face::Text, TEXT_META, theme.muted), room.width() - 32.0);
            let read = Rect::from_min_size(room.min + vec2(16.0, 10.0), text.size());
            room.min.y = read.bottom() + 2.0;
            let read = ui.interact(read, Id::unique("no device"), Sense::hover());
            read.widget_info(|| WidgetInfo::labeled(Role::Label, true, said));
            ui.painter().galley(read.rect.min, text, theme.muted);
        }
        let middle = room.top() + HEAD / 2.0;
        let back = pos2(room.left() + 24.0, middle);
        if !is_first && icon_button(ui, set, back, icon::ARROW_LEFT, 15.0, words.say(RETURN), true) {
            self.does(Deed::Pick(false), orders);
        }
        // One machine is named once, over all of it.
        let only = match &self.list {
            Some(Ok(list)) if is_first && list.hosts.len() == 1 => Some(words.fill(ON, &list.hosts[0].name)),
            _ => None,
        };
        let again = set.line(words.say(REFRESH), Theme::text(Face::Text, TEXT_META, theme.foreground), f32::INFINITY);
        let mark = set.icon(icon::REFRESH, 14.0, theme.foreground);
        let button = pos2(room.right() - 16.0, middle);
        let button = Rect::from_min_max(button - vec2(again.size().x + 38.0, 15.0), button + vec2(0.0, 15.0));
        let name = Theme::text(Face::Title, TEXT_META, theme.foreground);
        let left = room.left() + if is_first { 16.0 } else { 46.0 };
        let name = set.line(only.as_deref().unwrap_or(words.say(ADD)), name, button.left() - left - 8.0);
        ui.painter().galley(pos2(left, middle - name.size().y / 2.0), name, theme.foreground);
        let pressed = ui.add_enabled_ui(self.list.is_some(), |ui| {
            press(ui, Id::unique("devices again"), button, words.say(REFRESH), Look::Outline, theme).clicked()
        });
        ui.painter().galley(pos2(button.left() + 10.0, middle - mark.size().y / 2.0), mark, theme.foreground);
        ui.painter().galley(pos2(button.left() + 28.0, middle - again.size().y / 2.0), again, theme.foreground);
        if pressed.inner {
            self.does(Deed::Refresh, orders);
        }
        let body = UiBuilder::new().max_rect(room.with_min_y(room.top() + HEAD));
        let (list, opens, problem) =
            (self.list.clone(), self.opens.clone(), self.problem.as_ref().map(|why| why.say(set.words).to_owned()));
        ui.scope_builder(body, |ui| {
            self.page.show(ui, view, self.revision, orders, |rows| {
                if let Some(problem) = &problem {
                    rows.words(problem, set.theme.danger);
                }
                match &list {
                    Some(Ok(list)) => {
                        for host in &list.hosts {
                            on(rows, host, list, (only.is_none(), opens.as_ref()));
                        }
                    }
                    other => rows.missing(other.as_ref().and_then(|list| list.as_ref().err())),
                }
            });
        });
    }
}

/// What one machine has, and the tools that it lacks.
fn on(rows: &mut Rows, host: &Host, list: &Listed, (named, opens): (bool, Option<&MobileId>)) {
    let (words, theme) = (rows.set.words, rows.set.theme);
    let devices: Vec<_> = list.devices.iter().filter(|one| one.host_id == host.id).collect();
    if named && !rows.section(&words.fill(ON, &host.name), devices.len()) {
        return;
    }
    for support in &host.platforms {
        match (support.missing, &support.reason) {
            (Some(missing), _) => rows.told(&words.fill(lacks(missing), &host.name)),
            (None, Some(reason)) if !support.available => rows.told(reason),
            _ => {}
        }
    }
    if devices.is_empty() {
        rows.told(&words.fill(NONE, &host.name));
    }
    for one in devices {
        let (state, ink) = match one.state {
            _ if opens == Some(&one.id) => (STARTING, theme.muted),
            Running::Stopped => (STOPPED, theme.muted),
            Running::Booting => (STARTING, theme.muted),
            Running::Running => (RUNS, theme.success),
        };
        let system = if one.platform == Platform::Ios { "iOS" } else { "Android" };
        rows.row(Row {
            key: one.id.to_string(),
            mark: Some(Mark::Icon(icon::PHONE, theme.muted)),
            title: one.name.clone(),
            under: [Some(system), one.runtime.as_deref()].into_iter().flatten().collect::<Vec<_>>().join(" · "),
            end: words.say(state).into(),
            ink: Some(ink),
            order: opens.is_none().then(|| Order::Panel(Wish::Flip(format!("{OPENS}{}", one.id)))),
            ..Row::default()
        });
    }
}
