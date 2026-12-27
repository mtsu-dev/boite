//! What a page said by itself and what was done in it, in the place of its picture.

use super::{Browser, Deed};
use crate::{
    app::{Order, View},
    panel::page::{Mark, Page, Row},
    sheet::{Setter, icon_button},
    texts::{REFRESH, Text},
    theme::{Face, TEXT_BODY, Theme, icon},
};
use api::browser::Complaint;
use egui::{Rect, Ui, UiBuilder, pos2};
use serde::Deserialize;
use serde_json::Value;

pub const REPORT: Text = Text("Page diagnostics and actions", "Diagnostics et actions de la page");
const TO_PAGE: Text = Text("Back to the page", "Revenir à la page");
const FORGET: Text = Text("Clear the list", "Effacer la liste");
const EVENTS: Text = Text("Page events", "Événements de la page");
const ACTIONS: Text = Text("Actions", "Actions");
const NO_EVENTS: Text = Text("No page events captured.", "Aucun événement capturé.");
const NO_ACTIONS: Text = Text("No actions recorded yet.", "Aucune action enregistrée pour le moment.");
const OMITTED: Text = Text("{} older or oversized events omitted.", "{} événements anciens ou trop volumineux omis.");
const HEAD: f32 = 40.0;

#[derive(Default)]
pub struct Report {
    pub page: Page,
    revision: u64,
    told: Option<Result<Told, String>>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
struct Told {
    entries: Vec<Complaint>,
    /// How many more there were.
    dropped: u32,
    history: Vec<Past>,
}

/// One thing that was done in the page.
#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Past {
    action: String,
    ok: bool,
    duration_ms: u64,
    error: Option<String>,
}

impl Report {
    /// The core answers with what there was before it forgot it.
    pub fn hears(&mut self, told: Result<Value, String>, clear: bool) {
        self.revision += 1;
        self.told = Some(told.and_then(|told| match clear {
            true => Ok(Told::default()),
            false => serde_json::from_value(told).map_err(|error| error.to_string()),
        }));
    }
}

impl Browser {
    pub(super) fn reports(&mut self, ui: &mut Ui, view: &View, room: Rect, orders: &mut Vec<Order>) {
        let (set, middle) = (view.set, room.top() + HEAD / 2.0);
        for (at, mark, name, deed) in [
            (room.left() + 24.0, icon::ARROW_LEFT, TO_PAGE, Deed::Return),
            (room.right() - 56.0, icon::REFRESH, REFRESH, Deed::Report { clear: false }),
            (room.right() - 24.0, icon::TRASH, FORGET, Deed::Report { clear: true }),
        ] {
            let pressed = ui
                .push_id("report", |ui| icon_button(ui, set, pos2(at, middle), mark, 15.0, set.words.say(name), true));
            if pressed.inner {
                self.does(deed, orders);
            }
        }
        let title = Theme::text(Face::Title, TEXT_BODY, set.theme.foreground);
        let title = set.line(set.words.say(REPORT), title, room.width() - 128.0);
        ui.painter().galley(pos2(room.left() + 46.0, middle - title.size().y / 2.0), title, set.theme.foreground);
        let Some(Report { page, revision, told }) = &mut self.report else { return };
        ui.scope_builder(UiBuilder::new().max_rect(room.with_min_y(room.top() + HEAD)), |ui| {
            page.show(ui, view, *revision, orders, |rows| match told {
                Some(Ok(told)) => told.lay(rows),
                other => rows.missing(other.as_ref().and_then(|told| told.as_ref().err())),
            });
        });
    }
}

impl Told {
    fn lay(&self, rows: &mut crate::panel::page::Rows) {
        let Setter { words, theme, .. } = *rows.set;
        if rows.section(words.say(EVENTS), self.entries.len()) {
            if self.dropped > 0 {
                rows.none(&words.fill(OMITTED, self.dropped.to_string()));
            }
            if self.entries.is_empty() {
                rows.none(words.say(NO_EVENTS));
            }
            for one in &self.entries {
                let ink = if one.level == "error" { theme.danger } else { theme.muted };
                let of = [&*one.kind, &one.level].into_iter().chain(one.url.as_deref()).collect::<Vec<_>>();
                rows.row(Row {
                    mark: Some(Mark::Icon(icon::WARNING, ink)),
                    title: one.text.clone(),
                    under: of.join(" · "),
                    tip: one.text.clone(),
                    ..Row::default()
                });
            }
        }
        if rows.section(words.say(ACTIONS), self.history.len()) {
            if self.history.is_empty() {
                rows.none(words.say(NO_ACTIONS));
            }
            for one in &self.history {
                let (mark, ink) = if one.ok { (icon::CHECK, theme.muted) } else { (icon::CLOSE, theme.danger) };
                rows.row(Row {
                    mark: Some(Mark::Icon(mark, ink)),
                    title: one.action.clone(),
                    under: one.error.clone().unwrap_or_default(),
                    end: format!("{} ms", one.duration_ms),
                    tip: one.error.clone().unwrap_or_default(),
                    ..Row::default()
                });
            }
        }
    }
}
