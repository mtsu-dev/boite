//! Going back over what was sent: the arrows walk the prompts of the conversation, and one that is sent again takes the
//! place of the one it was.

use super::{Composer, field::put_caret};
use crate::{
    app::{Order, Shown, View},
    drafts::{Instead, Written},
    files::{File, Given},
    link::Link,
    menu,
    sending::Heard,
    sheet::Setter,
    store::{Conversation, Message, News},
    texts::Text,
    theme::{Face, TEXT_META, Theme, icon, pad},
    waiting::Wish,
    web::points,
};
use api::{
    MessageId, ThreadId, attachments,
    messages::{Attachment, File as FilePart, Image, Kind, Outline, Part, PartParams, Role},
    references::PreviewReference,
};
use egui::{Galley, Id, Key, Modifiers, Popup, Pos2, Rect, Sense, Ui, WidgetInfo, pos2, vec2};
use std::sync::Arc;

const REPLACES: Text = Text(
    "Editing a sent message: sending replaces it and everything after it, and restores the files those turns changed",
    "Modification d'un message envoyé : l'envoi le remplace, avec tout ce qui suit, et restaure les fichiers que ces tours ont modifiés",
);
const STOP_EDITING: Text = Text("Stop editing (Esc)", "Arrêter la modification (Échap)");
const WAITED: Text = Text("Editing a queued message", "Modification d'un message en attente");
const WAIT_AGAIN: Text = Text("Put it back in the queue (Esc)", "Le remettre dans la file (Échap)");

/// Where the arrows are among the prompts, and what they put in the box: another text ends the walk.
pub(super) struct Walk {
    thread: ThreadId,
    at: usize,
    text: String,
}

/// A prompt as it was typed, and which message it is unless it is a command.
struct Sent {
    text: String,
    points: Vec<PreviewReference>,
    message: Option<MessageId>,
}

fn sent(message: &Message) -> Option<Sent> {
    let run = |part: &Part| match part {
        Part::Tool(call) if call.user_run.is_some() => Some(format!("!{}", call.input["command"].as_str()?)),
        _ => None,
    };
    match message.head.role {
        Role::User => {
            let texts =
                || message.parts.iter().filter_map(|part| if let Part::Text(text) = part { Some(text) } else { None });
            // One that came without its end would be sent again without it.
            let whole = texts().all(|text| text.omitted.is_none());
            let text = texts().map(points::shown).collect::<Vec<_>>().join("\n");
            let points = texts().next().map(|text| points::read(&text.more)).unwrap_or_default();
            (whole && !text.is_empty()).then_some(Sent { text, points, message: Some(message.head.id) })
        }
        Role::System => {
            message.parts.first().and_then(run).map(|text| Sent { text, points: Vec::new(), message: None })
        }
        Role::Assistant => None,
    }
}

impl Composer {
    /// Whether Escape is for the box: a list over it is open, or it holds a prompt that waited.
    pub fn keeps_escape(&self, shown: Shown) -> bool {
        let waited = |written: &Written| matches!(written.instead, Some(Instead::Waiting(..)));
        self.suggest.open || self.drafts.get(shown).is_some_and(waited)
    }

    /// Walks the prompts with the arrows, and lets go of one with Escape. Says whether the box holds one.
    pub(super) fn recall(&mut self, ui: &Ui, view: &View, orders: &mut Vec<Order>) -> bool {
        let written = self.drafts.of(view.shown);
        let open = view.store.open.as_ref().filter(|open| view.shown == Shown::Thread(open.thread));
        self.walk.take_if(|walk| Some(walk.thread) != view.shown.thread() || walk.text != written.text);
        let Some(open) = open.filter(|_| super::field::is_here(ui) && !Popup::is_any_open(ui.ctx())) else {
            return self.walk.is_some();
        };
        let pressed = |key| ui.input_mut(|input| input.consume_key(Modifiers::NONE, key));
        if written.instead.is_some() && !self.suggest.open && pressed(Key::Escape) {
            written.let_go();
            self.walk = None;
            return false;
        }
        if written.is_going() {
            self.walk = None;
            return false;
        }
        let blank = written.text.is_empty() && written.is_empty();
        if self.walk.is_none() && !blank {
            return false;
        }
        let waited = matches!(written.instead, Some(Instead::Waiting(..)));
        if self.walk.is_none() && (waited || written.has_some_waiting()) {
            if pressed(Key::ArrowUp) {
                // One that was erased here is among them again.
                written.part();
                orders.extend(written.last().map(|last| Order::Waiting(Wish::Change(last.id.clone()))));
            }
            return false;
        }
        let at = self.walk.as_ref().map(|walk| walk.at);
        let to = match (pressed(Key::ArrowUp), at) {
            (true, at) => at.map_or(0, |at| at + 1),
            (false, Some(at)) if pressed(Key::ArrowDown) => match at.checked_sub(1) {
                Some(newer) => newer,
                None => {
                    written.walk_on();
                    self.walk = None;
                    return false;
                }
            },
            (false, _) => return at.is_some(),
        };
        // Past the first of those that are here, it stays.
        let Some(prompt) = open.messages.iter().rev().filter_map(sent).nth(to) else {
            return at.is_some();
        };
        written.walk_on();
        written.text.clone_from(&prompt.text);
        written.points.clear();
        written.points.before(prompt.points, &prompt.text);
        written.typed(ui.input(|input| input.time));
        // While the agent works it is only words, to be said again.
        if let Some(message) = prompt.message.filter(|_| open.running().is_none() && written.queued.is_empty()) {
            written.instead = Some(Instead::Sent(message, false));
            orders.push(Order::Bring(message));
        }
        put_caret(ui.ctx(), prompt.text.chars().count());
        self.walk = Some(Walk { thread: open.thread, at: to, text: prompt.text });
        true
    }

    /// Brings the files of a prompt in the box that replaces it.
    pub fn bring(&mut self, link: &Link, open: &Conversation, message_id: MessageId) -> Option<()> {
        let shown = Shown::Thread(open.thread);
        let message = open.messages.iter().find(|message| message.head.id == message_id)?;
        let mut files = Vec::new();
        for (part_index, part) in message.parts.iter().enumerate() {
            let (kind, mime_type, name) = match part {
                // Nobody has it to send again.
                Part::Image(Image { outline: Outline { gone: Some(_), .. }, .. })
                | Part::File(FilePart { outline: Outline { gone: Some(_), .. }, .. }) => continue,
                Part::Image(image) => (Kind::Image, image.mime_type.clone(), image.alt.clone()),
                Part::File(file) => (Kind::File, file.mime_type.clone(), file.name.clone()),
                _ => continue,
            };
            let coming = File::coming(name.clone().unwrap_or_else(|| mime_type.clone()), kind == Kind::Image);
            let place = (shown, coming.number);
            self.drafts.of(shown).brought.push(coming.number);
            files.push(coming);
            let part = PartParams { thread_id: open.thread, message_id, part_index };
            link.try_ask::<attachments::Read>(part.into(), move |answer| {
                let read = answer.map_err(|problem| problem.message).and_then(|bytes| {
                    let file = Attachment { kind, mime_type, data: bytes.data, name };
                    Given::Sent(Box::new(file)).read().map_err(|error| error.to_string())
                });
                News::from(match read {
                    Ok(read) => Heard::Read(place, Box::new(read)),
                    Err(why) => Heard::NoFile(place, why),
                })
            });
        }
        // Its text names them by their place among all: those that the person added come after.
        drop(self.drafts.of(shown).files.splice(0..0, files));
        Some(())
    }
}

/// What the box replaces, as a line of it.
pub(super) fn line(set: &Setter, written: Option<&Written>, width: f32) -> Option<Arc<Galley>> {
    let said = match written?.instead.as_ref()? {
        Instead::Sent(..) => REPLACES,
        Instead::Waiting(..) => WAITED,
    };
    Some(set.text(
        set.words.say(said),
        Theme::text(Face::Text, TEXT_META, set.theme.accent_text),
        width - pad::IN - 57.0,
    ))
}

/// Draws it, with the way out at its end. Says whether that was pressed.
pub(super) fn intent(ui: &Ui, set: &Setter, line: Arc<Galley>, at: Pos2, right: f32, waited: bool) -> bool {
    let middle = at.y + line.size().y / 2.0;
    let mark = set.icon(icon::PENCIL, 13.0, set.theme.accent_text);
    ui.painter().galley(pos2(at.x, at.y + 3.0), mark, set.theme.accent_text);
    let told = ui.interact(Rect::from_min_size(at, line.size()), Id::unique("what is edited"), Sense::hover());
    told.widget_info(|| WidgetInfo::labeled(egui::Role::Label, true, line.text()));
    ui.painter().galley(at + vec2(21.0, 0.0), line.clone(), set.theme.accent_text);
    let name = set.words.say(if waited { WAIT_AGAIN } else { STOP_EDITING });
    menu::small(ui, set, Id::unique("stop editing"), pos2(right - 10.0, middle), icon::CLOSE, name).clicked()
}
