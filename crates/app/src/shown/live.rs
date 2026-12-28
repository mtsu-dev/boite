//! A page that an agent published, live in its answer: on the ground of the conversation, as tall as it says it is.
//!
//! What draws it is a page of ours around it, `live.html`. The one of the agent is in a frame of its own origin there:
//! the core serves it, it loads nothing from anywhere, and all it says goes through ours, as one of [`Word`].

use super::{Held, NOT_HAD, SAVED, Which};
use crate::{
    app::{Order, View},
    desk::bar,
    said::Scene,
    sheet::{Setter, Sheet, icon_button},
    store::Conversation,
    texts::{DOWNLOAD, Text},
    theme::{Face, TEXT_META, Theme, icon},
    web::{self, Opening, Profile, Source},
};
use api::messages::{Artifact, InlineView, Part};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{Color32, Context, Id, Modal, Rect, Role, Sense, Ui, Vec2, WidgetInfo, pos2, vec2};
use serde::Deserialize;
use serde_json::{Map, Value, json};
use std::sync::Arc;

const REPLAY: Text = Text("Play again", "Rejouer");
const ENLARGE: Text = Text("View full size", "Afficher en grand");
const REDUCE: Text = Text("Close full size", "Fermer la vue agrandie");

/// How far it reaches out of its column on each side: it keeps that free itself.
const BLEED: f32 = 4.0;
/// Under this width it is as tall as on a phone.
const NARROW: f32 = 520.0;
const TALLEST: f32 = 2400.0;
const LEAST: f32 = 24.0;

/// How a page stands that is drawn in its answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// What draws it, once the core said where it is.
    pub html: Option<Arc<str>>,
    pub asked: bool,
    /// It did not come, or left its address: its card takes its place.
    pub failed: bool,
    /// How tall it says it is.
    pub tall: Option<f32>,
    /// How many times it was played again.
    pub runs: u32,
}

/// What is wanted of such a page, by a person or by itself.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Word {
    /// It is in view, and nobody asked for it yet.
    #[serde(skip)]
    Ask,
    Ready,
    Failed,
    Tall(f32),
    /// The wheel went that far over it.
    Scroll(f32),
    Link(String),
    Replay,
    Enlarge,
    #[serde(skip)]
    Reduce,
    Save,
}

/// What the sheet of an answer holds of one.
pub struct Live {
    of: Which,
    title: String,
    html: Option<Arc<str>>,
    asked: bool,
    page: String,
    state: Arc<str>,
}

/// What the page of a frame is called.
pub fn page((message, part): Which, runs: u32) -> String {
    format!("{}{message}/{part}/{runs}", web::OURS)
}

/// The room of a page in its answer. None for one that has a card instead.
pub fn live(scene: &Scene, of: Which, file: &Artifact, width: f32) -> Option<Sheet> {
    let view = file.view.as_ref().filter(|_| web::draws())?;
    let frame = scene.open.frames.get(&of).cloned().unwrap_or_default();
    if frame.failed {
        return None;
    }
    let mut sheet = Sheet::default();
    let place = Rect::from_min_size(pos2(-BLEED, -BLEED), vec2(width + 2.0 * BLEED, tall(view, width, frame.tall)));
    let live = Live {
        of,
        title: view.title.clone(),
        html: frame.html,
        asked: frame.asked,
        page: page(of, frame.runs),
        state: state(scene.set, scene.open, of, false),
    };
    sheet.live(place, live);
    sheet.size = vec2(width, place.bottom() - BLEED);
    Some(sheet)
}

fn tall(view: &InlineView, width: f32, said: Option<f32>) -> f32 {
    let known = if width < NARROW { view.narrow_height.unwrap_or(view.height) } else { view.height };
    said.unwrap_or(known as f32).round().clamp(LEAST, TALLEST)
}

impl Live {
    pub fn show(&self, ui: &Ui, place: Rect, orders: &mut Vec<Order>) {
        if !ui.is_rect_visible(place) {
            return;
        }
        let Some(html) = &self.html else {
            if !self.asked {
                orders.push(Order::Frame(self.of, Word::Ask));
            }
            return;
        };
        let theme = &Theme::of(ui.ctx());
        web::floor(ui, &self.page, &self.title, place.intersect(ui.clip_rect()), theme, orders);
        web::stand(ui, &self.page, opening(html, &self.state, theme), place);
    }
}

fn opening(html: &Arc<str>, state: &Arc<str>, theme: &Theme) -> Opening {
    let [red, green, blue, _] = theme.background.to_array();
    Opening {
        source: Source::Ours { html: html.clone(), state: state.clone(), ground: [red, green, blue] },
        profile: Profile::Private,
    }
}

/// The page over all of the window. Returns whether it stays there: it gives the keyboard back to where it was.
pub fn large(ui: &Ui, view: &View, of: Which, orders: &mut Vec<Order>) -> bool {
    let set = view.set;
    let Some(open) = view.store.open.as_ref().filter(|open| view.shown.thread() == Some(open.thread)) else {
        return false;
    };
    let (Some(frame), Some(Part::Artifact(file))) = (open.frames.get(&of), open.part(of.0, of.1)) else {
        return false;
    };
    let Some((html, told)) = frame.html.as_ref().zip(file.view.as_ref()).filter(|_| !frame.failed) else {
        return false;
    };
    let window = ui.ctx().content_rect();
    let shown = Modal::new(Id::unique("large page")).frame(egui::Frame::NONE).show(ui.ctx(), |ui| {
        ui.allocate_exact_size(window.size(), Sense::hover());
        ui.painter().rect_filled(window, 0, set.theme.background);
        let edge = (window.width() * 0.04).clamp(12.0, 48.0);
        let room = Rect::from_min_max(bar::below(ui.ctx()).min + vec2(edge, 12.0), window.max - Vec2::splat(edge));
        let (head, _) = room.split_top_bottom_at_y(room.top() + 30.0);
        let title = set.line(&told.title, Theme::text(Face::Text, TEXT_META, set.theme.muted), head.width() - 50.0);
        let said = ui.interact(head, Id::unique("large page title"), Sense::hover());
        said.widget_info(|| WidgetInfo::labeled(Role::Heading, true, &told.title));
        ui.painter().galley(pos2(head.left(), head.center().y - title.size().y / 2.0), title, Color32::PLACEHOLDER);
        let at = pos2(head.right() - 15.0, head.center().y);
        let closes = icon_button(ui, set, at, icon::CLOSE, 16.0, set.words.say(REDUCE), true);
        let place = room.with_min_y(head.bottom() + 12.0);
        let page = page(of, frame.runs);
        web::floor(ui, &page, &told.title, place, set.theme, orders);
        web::stand(ui, &page, opening(html, &state(set, open, of, true), set.theme), place);
        closes
    });
    let stays = !shown.inner && !shown.should_close();
    if !stays {
        ui.memory_mut(|memory| memory.request_focus(web::ground(&page(of, frame.runs))));
    }
    stays
}

/// The page of ours around the one that the core serves there.
pub fn host(core: &str, address: &str, title: &str) -> Arc<str> {
    let from = format!("http://{core}");
    let given = json!({ "url": format!("{from}{address}"), "title": title }).to_string();
    // A title ends no script.
    let given = given.replace('<', "\\u003c");
    include_str!("live.html").replace("{from}", &from).replace("{given}", &given).into()
}

/// What it is told: how the window looks, what its buttons are called, and whether it has all of the window.
fn state(set: &Setter, open: &Conversation, of: Which, large: bool) -> Arc<str> {
    let saved = matches!(open.files.get(&of), Some(Held::There(_)));
    let failed = match open.files.get(&of) {
        Some(Held::Failed(_, why)) => Some(format!("{}. {why}", set.words.say(NOT_HAD))),
        _ => None,
    };
    let save = failed.unwrap_or_else(|| set.words.say(if saved { SAVED } else { DOWNLOAD }).into());
    let names = json!({ "replay": set.words.say(REPLAY), "enlarge": set.words.say(ENLARGE), "save": save });
    json!({ "theme": theme(set.theme), "names": names, "saved": saved, "large": large }).to_string().into()
}

/// The faces of the window, for the page to be read in them: it can load none.
pub fn faces(ctx: &Context) -> String {
    let known = ctx.fonts(|fonts| fonts.definitions().font_data.clone());
    let faces = [("Inter", "inter-400"), ("Geist Mono", "geist-400")];
    let face = |(family, name): (&str, &str)| {
        let bytes = BASE64_STANDARD.encode((*known.get(name)?.font).as_ref());
        Some(format!("boite.face('{family}','{bytes}',{{weight:'100 900'}});"))
    };
    faces.into_iter().filter_map(face).collect()
}

/// What such a page is drawn with, by the names of `VIEW_TOKENS` in `packages/contracts/src/view.ts`.
pub fn theme(theme: &Theme) -> Value {
    let mut vars = Map::new();
    for all in [SHAPE, if theme.dark { DARK } else { LIGHT }] {
        let each = all.split(';').filter_map(|one| one.split_once(':'));
        vars.extend(each.map(|(name, value)| (format!("--{}", name.trim()), value.trim().into())));
    }
    for (name, colour) in [
        ("background", theme.background),
        ("surface", theme.card),
        ("surface-2", theme.surface_2),
        ("surface-3", theme.surface_3),
        ("border", theme.border),
        ("edge", theme.edge),
        ("hover", theme.hover),
        ("active", theme.active),
        ("foreground", theme.foreground),
        ("muted-foreground", theme.muted),
        ("subtle", theme.subtle),
        ("accent", theme.accent),
        ("accent-soft", theme.accent_soft),
        ("accent-ink", theme.accent_ink),
        ("success", theme.success),
        ("live", theme.live),
        ("danger", theme.danger),
        ("control-surface", theme.surface_2),
        ("control-hover", theme.surface_3),
    ] {
        let [red, green, blue, alpha] = colour.to_srgba_unmultiplied();
        let value = format!("rgb({red} {green} {blue}/{:.3})", f32::from(alpha) / 255.0);
        vars.insert(format!("--color-{name}"), value.into());
    }
    json!({ "scheme": if theme.dark { "dark" } else { "light" }, "vars": vars })
}

const SHAPE: &str = "radius-sm:6px;radius-md:8px;radius-lg:12px;font-sans:'Inter',ui-sans-serif,system-ui,sans-serif;\
    font-mono:'Geist Mono',ui-monospace,Consolas,monospace;text-xs:13.5px;text-sm:13.5px;text-base:14px;text-md:16px;\
    text-lg:20px;text-reading:16px;leading-reading:1.65;control:30px;control-sm:26px;input:34px;control-glaze:none;\
    color-reasoning-on:#fff;dur-1:90ms;dur-2:150ms;dur-3:220ms;ease-out-quint:cubic-bezier(.22,1,.36,1)";
const DARK: &str = "series-1:#d95926;series-2:#3987e5;series-3:#199e70;series-4:#9085e9;series-5:#c98500;\
    series-6:#d55181;series-7:#008300;series-8:#e66767;\
    shadow-e1:inset 0 1px 0 rgb(255 255 255/.05),0 1px 2px rgb(0 0 0/.4),0 6px 14px -6px rgb(0 0 0/.55);\
    shadow-e2:0 8px 24px rgb(0 0 0/.45),0 0 0 1px rgb(255 255 255/.05)";
const LIGHT: &str = "series-1:#eb6834;series-2:#2a78d6;series-3:#18a070;series-4:#4a3aa7;series-5:#bf8200;\
    series-6:#e26092;series-7:#008300;series-8:#e34948;\
    shadow-e1:0 1px 2px rgb(0 0 0/.08),inset 0 1px 0 rgb(255 255 255/.6);\
    shadow-e2:0 8px 24px rgb(0 0 0/.12),0 0 0 1px rgb(0 0 0/.06)";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_has_all_that_it_may_be_drawn_with() {
        let written = include_str!("../../../../packages/contracts/src/view.ts");
        let (_, names) = written.split_once("export const VIEW_TOKENS = [").unwrap();
        let names: Vec<_> = names.split_once(']').unwrap().0.split('\'').filter(|one| one.starts_with("--")).collect();
        assert!(names.len() > 40);
        for dark in [true, false] {
            let theme = theme(Theme::plain(dark, 0));
            let missing: Vec<_> = names.iter().filter(|name| !theme["vars"][**name].is_string()).collect();
            assert!(missing.is_empty(), "{missing:?}");
        }
    }

    #[test]
    fn a_page_asks_for_nothing_else() {
        let read = |said: &str| serde_json::from_str::<Word>(said).ok();
        assert_eq!(read(r#"{"tall":321.5}"#), Some(Word::Tall(321.5)));
        assert_eq!(read(r#"{"link":"https://a.b"}"#), Some(Word::Link("https://a.b".into())));
        assert_eq!([r#""save""#, r#""replay""#].map(read), [Some(Word::Save), Some(Word::Replay)]);
        for wrong in [r#""ask""#, r#""reduce""#, r#"{"tall":"high"}"#, r#"{"run":"alert(1)"}"#, "nothing"] {
            assert_eq!(read(wrong), None, "{wrong}");
        }
    }

    #[test]
    fn a_title_ends_no_script() {
        let host = host("127.0.0.1:1", "/view/a", "</script><script>alert(1)</script>");
        assert!(!host.contains("<script>alert"), "{host}");
    }
}
