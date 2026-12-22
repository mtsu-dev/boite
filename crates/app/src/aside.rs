//! A question beside the turn, and its answer, in a card above the box. Neither is part of the conversation: they go when
//! the person closes the card or goes elsewhere.

use crate::{
    app::{Order, View},
    link::Link,
    markdown, menu,
    sheet::spinner,
    store::News,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    RequestId, ThreadId,
    asides::{AsideAnswered, AsideParams, AskAside, AskAsideParams, CancelAside, ForkAside},
};
use egui::{Id, Rect, Role, ScrollArea, Sense, StrokeKind, Ui, UiBuilder, WidgetInfo, pos2, vec2};

const TITLE: Text = Text("Side question", "Question de côté");
const WAIT: Text = Text("Answering your side question", "Réponse à votre question en cours");
const CLOSE: Text = Text("Close the side answer", "Fermer la réponse de côté");
/// How much of the window an answer takes before it scrolls.
const MOST: f32 = 0.4;

pub struct Aside {
    pub about: AsideParams,
    question: String,
    /// The answer, or why there is none.
    answer: Option<Result<String, String>>,
    laid: Vec<markdown::Block>,
}

impl Aside {
    pub fn ask(link: &Link, thread_id: ThreadId, question: String) -> Self {
        let about = AsideParams { thread_id, request_id: RequestId::new().to_string() };
        let params = AskAsideParams { thread_id, question: question.clone(), request_id: about.request_id.clone() };
        let request_id = about.request_id.clone();
        link.ask::<AskAside>(params, move |answer| match answer {
            Ok(_) => News::Done,
            Err(problem) => {
                News::Aside(AsideAnswered { thread_id, request_id, answer: None, error: Some(problem.message) })
            }
        });
        Self { about, question, answer: None, laid: Vec::new() }
    }

    pub fn hear(&mut self, heard: AsideAnswered) {
        if heard.request_id == self.about.request_id {
            self.answer = Some(heard.answer.ok_or_else(|| heard.error.unwrap_or_default()));
        }
    }

    /// Nobody waits for it any more.
    pub fn leave(self, link: &Link) {
        if self.answer.is_none() {
            link.ask::<CancelAside>(self.about, |_| News::Done);
        }
    }

    /// Draws it on what is below. Says how much room it takes.
    pub fn show(&mut self, ui: &mut Ui, view: &View, below: Rect, orders: &mut Vec<Order>) -> f32 {
        let (set, theme, words) = (view.set, view.set.theme, view.set.words);
        let width = below.width() - 28.0;
        let asked = set.text(&*self.question, Theme::text(Face::Text, TEXT_META, theme.muted), width);
        let said = match &self.answer {
            Some(Ok(answer)) => markdown::prose(set, answer, width, theme.foreground, &mut self.laid),
            Some(Err(why)) => markdown::prose(set, why, width, theme.danger, &mut self.laid),
            None => crate::sheet::Sheet::default(),
        };
        let shown = if self.answer.is_none() { 22.0 } else { said.size.y.min(set.ctx.content_rect().height() * MOST) };
        let tall = 38.0 + asked.size().y + 10.0 + shown + 14.0;
        let place =
            Rect::from_min_max(pos2(below.left(), below.top() - 8.0 - tall), pos2(below.right(), below.top() - 8.0));
        let card = ui.interact(place, Id::unique("aside"), Sense::click_and_drag());
        let state = if self.answer.is_none() { words.say(WAIT) } else { words.say(TITLE) };
        card.widget_info(|| WidgetInfo::labeled(Role::Group, true, format!("{state}: {}", self.question)));
        ui.painter().rect(place, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        let title = set.line(words.say(TITLE), Theme::text(Face::Title, TEXT_BODY, theme.foreground), width);
        ui.painter().galley(pos2(place.left() + 14.0, place.top() + 10.0), title, theme.foreground);
        let mut right = pos2(place.right() - 20.0, place.top() + 20.0);
        if menu::small(ui, set, Id::unique("close aside"), right, icon::CLOSE, words.say(CLOSE)).clicked() {
            orders.push(Order::Unaside);
        }
        right.x -= 30.0;
        if matches!(self.answer, Some(Ok(_)))
            && menu::small(ui, set, Id::unique("fork aside"), right, icon::FORK, words.fork_here()).clicked()
        {
            let about = self.about.clone();
            orders.push(Order::link(move |link| {
                let forked = |thread| News::Created(Box::new(thread), None);
                link.ask::<ForkAside>(about.clone(), move |answer| News::read(answer, forked));
            }));
        }
        let top = place.top() + 38.0;
        let under = pos2(place.left() + 14.0, top + asked.size().y + 10.0);
        ui.painter().galley(pos2(under.x, top), asked, theme.muted);
        if self.answer.is_none() {
            spinner(ui, under + vec2(7.0, 10.0), 4.75, theme.accent_text);
            let wait = set.line(words.say(WAIT), Theme::text(Face::Text, TEXT_META, theme.muted), width);
            ui.painter().galley(under + vec2(22.0, 10.0 - wait.size().y / 2.0), wait, theme.muted);
            return tall + 8.0;
        }
        let room = Rect::from_min_size(under, vec2(width + 8.0, shown));
        ui.scope_builder(UiBuilder::new().max_rect(room).id_salt("aside"), |ui| {
            ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
                let at = ui.allocate_response(vec2(width, said.size.y), Sense::hover()).rect.min;
                said.draw(ui, Id::unique("aside said"), at, orders);
            });
        });
        tall + 8.0
    }
}
