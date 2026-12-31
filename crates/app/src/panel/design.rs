//! The canvas of the designs of a project: its screens side by side, what was said of them, and what a person changes.
//!
//! The system draws it. The page is ours, `design/`, with each screen in a frame that has no origin and loads nothing but
//! the files of its design. The page asks the core for what is in [`answer`] and for nothing else, always in the name of
//! the conversation that it is beside.

mod words;

use super::{Asks, Pane, Surface, Wish, lost};
use crate::{
    app::{Canvas, Order, View},
    sheet::Setter,
    shown::live,
    texts::Text,
    theme::INTER,
    web::{self, Deed, Opening, Profile, Source},
    words::Words,
};
use api::{
    Method, ThreadId,
    designs::{
        Annotate, Create, Delete, ExtractSystem, Get, Import, List, ROOT, RemoveFrame, Save, Updated, WriteFrame,
    },
    references::PreviewReference,
};
use base64::{Engine, prelude::BASE64_STANDARD};
use client::Told;
use egui::{Id, Rect, Ui};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::{Value, json};
use std::{net::IpAddr, sync::Arc};

pub const DESIGN: Text = Text("Design", "Design");

const HEAD: &str = r#"<!doctype html><meta charset="utf-8"><meta http-equiv="Content-Security-Policy" content="default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src data: blob: CORE/file/; font-src data: CORE/file/; media-src data: blob: CORE/file/; form-action 'none'; base-uri 'none'">"#;
const STYLE: &str = include_str!("design/style.css");
/// In the order in which each needs the one before it.
const SCRIPTS: [&str; 10] = [
    include_str!("design/icons.js"),
    include_str!("design/draw.js"),
    include_str!("design/view.js"),
    include_str!("design/frame.js"),
    include_str!("design/canvas.js"),
    include_str!("design/bars.js"),
    include_str!("design/inspector.js"),
    include_str!("design/main.js"),
    include_str!("design/acts.js"),
    include_str!("design/start.js"),
];

/// What the page of ours says. The key tells it from what is in one of its frames.
#[derive(Deserialize)]
struct Said {
    key: String,
    ask: Option<Ask>,
    /// The design that is in view.
    slug: Option<String>,
    /// An element that the person pointed at.
    refer: Option<PreviewReference>,
    pins: Option<Pins>,
    /// A file to open.
    source: Option<String>,
}

#[derive(Deserialize)]
struct Ask {
    id: u64,
    method: String,
    params: Value,
}

#[derive(Deserialize)]
struct Pins {
    slug: String,
    pins: Vec<PreviewReference>,
}

pub struct Design {
    page: String,
    key: String,
    /// Where the files of a design are, and the page that takes them from there.
    core: String,
    html: Option<Arc<str>>,
    /// What it opens on.
    slug: Option<String>,
    frame: Option<String>,
    /// What it was told of the window, and what that was made of.
    state: Option<(Value, &'static str, Arc<str>)>,
    /// It is there, and hears what it is told.
    opened: bool,
    failed: bool,
    tells: Vec<String>,
    wants: Vec<Order>,
}

/// The page, which has the core at this address and says this key.
pub fn page(core: &str, key: &str) -> String {
    let head = HEAD.replace("CORE", core);
    let (scripts, inter) = (SCRIPTS.concat(), BASE64_STANDARD.encode(INTER));
    format!(
        "{head}<style>@font-face{{font-family:Inter;font-weight:100 900;src:url(data:font/ttf;base64,{inter})}}{STYLE}</style><main></main><script>(() => {{ const KEY = '{key}', CORE = '{core}';\n{scripts}}})();</script>"
    )
}

/// What the page is told first, and each time the window has other colours or another language.
pub fn state(theme: &Value, words: &'static Words, slug: Option<&str>, frame: Option<&str>) -> Value {
    json!({ "theme": theme, "lang": words.code(), "words": words::all(words), "slug": slug, "frame": frame })
}

impl Default for Design {
    fn default() -> Self {
        let (core, html, slug, frame, state, tells, wants) = <_>::default();
        Self {
            page: format!("{}{}", web::DESIGNS, ThreadId::new()),
            key: ThreadId::new().to_string(),
            core,
            html,
            slug,
            frame,
            state,
            opened: false,
            failed: false,
            tells,
            wants,
        }
    }
}

/// Where a pane finds the design that was in view the last time.
fn last(thread: ThreadId) -> Id {
    Id::unique("design in view").with(thread)
}

fn answered(id: u64, answer: Result<String, String>) -> String {
    match answer {
        Ok(answer) => format!("boite.answer({id},{answer})"),
        Err(why) => format!("boite.answer({id},null,{})", json!(why)),
    }
}

/// Has the core answer the page. What it says is written for the page away from the window.
fn send<M>(page: &str, id: u64, params: Value, asks: &Asks) -> Result<(), String>
where
    M: Method<Params: DeserializeOwned + Send + 'static, Answer: Serialize>,
{
    let params = serde_json::from_value(params).map_err(|error| error.to_string())?;
    let read = move |answer: Result<M::Answer, String>| {
        answered(id, answer.and_then(|answer| serde_json::to_string(&answer).map_err(|error| error.to_string())))
    };
    let page = page.to_string();
    // The next page counts what it asks from the start: what this one asked is none of it.
    asks.read::<Design, M, _>(params, read, move |pane, script, _| {
        if pane.page == page {
            pane.tells.push(script);
        }
    });
    Ok(())
}

/// Asks the core for what the page wants, if that is one of these.
fn answer(page: &str, Ask { id, method, mut params }: Ask, asks: &Asks) -> Result<(), String> {
    params["threadId"] = json!(asks.thread);
    macro_rules! known {
        ($($known:ident),*) => {
            match &*method {
                $(<$known as Method>::NAME => send::<$known>(page, id, params, asks),)*
                _ => Err(method),
            }
        };
    }
    known!(List, Get, Create, Save, WriteFrame, RemoveFrame, Annotate, Import, ExtractSystem, Delete)
}

impl Design {
    /// Makes the page anew, on the design that was in view.
    fn begin(&mut self, core: String) {
        *self = Self { slug: self.slug.take(), frame: self.frame.take(), core, ..Self::default() };
        self.html = Some(page(&self.core, &self.key).into());
    }

    fn hear(&mut self, said: Said, asks: &Asks) {
        if let Some(ask) = said.ask.filter(|ask| ask.params.is_object()) {
            let id = ask.id;
            if let Err(why) = answer(&self.page, ask, asks) {
                self.tells.push(answered(id, Err(why)));
            }
        }
        if said.slug.is_some() {
            self.slug = said.slug;
        }
        if let Some(one) = said.refer {
            self.wants.push(Order::Design(Canvas::Refer(self.page.clone(), one.into())));
        }
        if let Some(Pins { slug, pins }) = said.pins {
            self.wants.push(Order::Design(Canvas::Attach(self.page.clone(), slug, pins)));
        }
        let is_inside = |path: &String| {
            path.strip_prefix(ROOT).is_some_and(|rest| rest.starts_with('/'))
                && !path.split('/').any(|step| step == "..")
        };
        if let Some(path) = said.source.filter(is_inside) {
            self.wants.push(Order::Panel(Wish::Show(Surface::File(path))));
        }
    }

    fn draw(&mut self, ui: &Ui, set: &Setter, html: Arc<str>, room: Rect, orders: &mut Vec<Order>) {
        let (theme, lang) = (live::theme(set.theme), set.words.code());
        if self.state.as_ref().is_none_or(|(known, was, _)| *known != theme || *was != lang) {
            let state = state(&theme, set.words, self.slug.as_deref(), self.frame.as_deref()).to_string().into();
            self.state = Some((theme, lang, state));
        }
        let Some((.., state)) = &self.state else { return };
        let [red, green, blue, _] = set.theme.background.to_array();
        let source = Source::Ours { html, state: state.clone(), ground: [red, green, blue] };
        let place = web::floor(ui, &self.page, set.words.say(DESIGN), room, set.theme, orders);
        web::stand(ui, &self.page, Opening { source, profile: Profile::Private }, place);
    }
}

impl Pane for Design {
    fn ask(&mut self, asks: &Asks) {
        if self.opened {
            // What it had not heard of went by while it was behind another, or while the core was away.
            self.tells.push("boite.again()".into());
        }
        if let Some(end) = &asks.store.endpoint {
            let host = end.host.parse::<IpAddr>().ok().filter(|host| !host.is_unspecified());
            let core = format!("http://{}:{}", host.map_or("127.0.0.1".into(), |host| host.to_string()), end.port);
            if self.core != core {
                // Another core has the files elsewhere: the page is made again for that one.
                self.begin(core);
            }
        }
    }

    fn told(&mut self, told: &Told, asks: &Asks) {
        let updated = told.read::<Updated>().ok().filter(|event| event.thread_id == asks.thread && self.opened);
        self.tells.extend(updated.map(|event| format!("boite.updated({})", json!(event))));
    }

    fn aim(&mut self, at: &str, _: &Asks) {
        let (slug, frame) = at.split_once('#').unwrap_or((at, ""));
        let named = |name: &str| Some(name.to_string()).filter(|name| !name.is_empty());
        let (slug, frame) = (named(slug), named(frame));
        if self.opened {
            // Without a name, the one in view stays there.
            self.tells.extend(slug.map(|slug| format!("boite.aim({},{})", json!(slug), json!(frame))));
        } else {
            (self.slug, self.frame, self.state) = (slug, frame, None);
        }
    }

    fn page(&self) -> Option<String> {
        self.html.as_ref().map(|_| self.page.clone())
    }

    fn is_patient(&self) -> bool {
        true
    }

    fn said(&mut self, said: &str, asks: &Asks) {
        match serde_json::from_str::<Said>(said) {
            Ok(said) if said.key == self.key => {
                // It is where it was told to open.
                (self.opened, self.frame) = (true, None);
                self.hear(said, asks);
            }
            // The system says so of a page that it could not open.
            Err(_) if said == web::FAILED => (self.failed, self.opened) = (true, false),
            _ => {}
        }
    }

    fn flip(&mut self, _: &str, _: &Asks) {}

    fn show(&mut self, ui: &mut Ui, view: &View, orders: &mut Vec<Order>) {
        let (set, room) = (view.set, ui.max_rect());
        if let Some(thread) = view.shown.thread() {
            // It is made again each time the panel opens.
            if self.slug.is_none() && !self.opened {
                self.slug = ui.data(|data| data.get_temp(last(thread)));
            } else if let Some(slug) = &self.slug {
                ui.data_mut(|data| data.insert_temp(last(thread), slug.clone()));
            }
        }
        orders.append(&mut self.wants);
        orders.extend(self.tells.drain(..).map(|script| Deed::Run(script).to(&self.page)));
        if web::draws() && !self.failed {
            return self.html.clone().into_iter().for_each(|html| self.draw(ui, set, html, room, orders));
        }
        if lost::show(ui, set, room) {
            let core = std::mem::take(&mut self.core);
            self.begin(core);
            ui.ctx().request_repaint();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_is_whole_and_says_its_words_in_both_languages() {
        let page = page("http://127.0.0.1:1", "mine");
        assert_eq!((page.matches("</script").count(), page.matches("<!--").count()), (1, 0), "its text would end it");
        assert_eq!(page.matches("CORE/").count(), 0);
        let named = |text: &str| -> Vec<String> {
            let words = text.split("words.").skip(1);
            words.map(|rest| rest.chars().take_while(char::is_ascii_alphanumeric).collect()).collect()
        };
        let known = words::all(Words::of("en"));
        let missing: Vec<_> = named(&page).into_iter().filter(|name| !known.contains_key(name)).collect();
        assert!(missing.is_empty(), "{missing:?}");
    }
}
