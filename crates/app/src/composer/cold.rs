//! A message for a long conversation that its provider no longer remembers. The agent would read all of it again, so
//! the person is asked whether it is made short first.

use crate::{
    app::Shown,
    drafts::Written,
    folders::end,
    kept::Cold as Kept,
    menu,
    pages::usage::Measure,
    sheet::{Look, Setter},
    store::Store,
    texts::{CANCEL, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme},
};
use api::{
    ThreadId, Time, TurnId,
    threads::{Thread, ThreadStatus},
};
use egui::{Frame, Id, Margin, Modal, Sense, Ui, vec2};

const TITLE: Text = Text(
    "Compact this {} token conversation before sending?",
    "Compacter cette conversation de {} jetons avant d'envoyer\u{a0}?",
);
const BODY: Text = Text(
    "Its prompt cache has expired, so this message would make the agent read the whole conversation again uncached. Compacting first replaces it with a summary of about 20k tokens: this turn costs a little more, every later one less. Your message goes as soon as the compaction ends.",
    "Son cache de prompt a expiré\u{a0}: ce message ferait relire toute la conversation à l'agent hors cache. Compacter d'abord le remplace par un résumé d'environ 20k jetons\u{a0}: ce tour coûte un peu plus, chacun des suivants moins. Votre message part dès la fin de la compaction.",
);
pub const COMPACT_FIRST: Text = Text("Compact, then send", "Compacter, puis envoyer");
pub const AS_IT_IS: Text = Text("Send as is", "Envoyer tel quel");
const REMEMBER: Text = Text("Remember my choice on this device", "Retenir mon choix sur cet appareil");

/// A shorter conversation has little to lose: its summary takes about a third of this.
const LONG: u64 = 60_000;
/// How long a provider remembers when it does not say, in milliseconds.
const USUAL: i64 = 3_600_000;
const WIDE: f32 = 440.0;

/// A message that waits for the answer, still in its box.
#[derive(Clone, Debug)]
pub struct Cold {
    pub thread: ThreadId,
    tokens: u64,
    /// What the box held: with anything else in it, the person thinks again.
    text: String,
    files: Vec<u64>,
    /// The core says that the agent can, and nothing is chosen yet.
    pub asks: bool,
    /// Another draft opens once it is sent.
    pub goes: bool,
    remember: bool,
}

/// What the person wants of it, and whether for the next ones too.
#[derive(Clone, Debug)]
pub enum Wish {
    Weigh(Box<Cold>),
    Compact { always: bool },
    Send { always: bool },
    Leave,
}

/// What the core says of it.
pub enum Said {
    Can(bool),
    /// The turn that makes it short, or why there is none.
    Behind(Result<TurnId, String>),
}

impl Cold {
    /// The prompt of the box, when it is one of those.
    pub fn of(store: &Store, shown: Shown, written: &Written) -> Option<Self> {
        let thread = store.thread(shown.thread()?)?;
        let kept = store.settings.get("window").and_then(|window| window.get("cold")).cloned();
        let kept = kept.and_then(|kept| serde_json::from_value::<Kept>(kept).ok()).unwrap_or_default();
        let ordinary = written.is_free() && !written.text.trim_start().starts_with('/');
        let tokens = forgotten(thread, Time::now()).filter(|_| ordinary && kept != Kept::Send)?;
        let files = written.files.iter().map(|file| file.number).collect();
        Some(Self {
            thread: thread.id,
            tokens,
            text: written.text.clone(),
            files,
            asks: false,
            goes: false,
            remember: false,
        })
    }

    pub fn holds(&self, written: &Written) -> bool {
        self.text == written.text && written.files.iter().map(|file| file.number).eq(self.files.iter().copied())
    }

    /// Draws the question over the window.
    pub(super) fn show(&mut self, ui: &Ui, set: &Setter) -> Option<Wish> {
        let (theme, words) = (set.theme, set.words);
        let frame = Frame::popup(ui.style()).corner_radius(18).inner_margin(Margin::same(20)).fill(theme.surface_2);
        let shown = Modal::new(Id::unique("cold")).frame(frame).show(ui.ctx(), |ui| {
            ui.set_width(WIDE);
            ui.spacing_mut().item_spacing.y = 0.0;
            let mut say = |text: String, face, size, ink| {
                let said = set.text(text, Theme::text(face, size, ink), WIDE);
                let place = ui.allocate_response(vec2(WIDE, said.size().y), Sense::hover());
                place.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, said.text()));
                ui.painter().galley(place.rect.min, said.clone(), ink);
                ui.add_space(10.0);
            };
            let tokens = words.measured(Measure::Tokens, self.tokens as f64);
            say(words.fill(TITLE, tokens), Face::Title, TEXT_BODY, theme.foreground);
            say(words.say(BODY).into(), Face::Text, TEXT_META, theme.muted);
            if menu::choice(ui, set, self.remember, words.say(REMEMBER), None) {
                self.remember = !self.remember;
            }
            ui.add_space(14.0);
            let foot = ui.allocate_response(vec2(WIDE, 34.0), Sense::hover()).rect;
            let always = self.remember;
            let (left, compact) = end(ui, set, foot.right_bottom(), words.say(COMPACT_FIRST), Look::Primary);
            let (left, send) = end(ui, set, left - vec2(8.0, 0.0), words.say(AS_IT_IS), Look::Outline);
            let (_, leave) = end(ui, set, left - vec2(8.0, 0.0), words.say(CANCEL), Look::Bare);
            let chosen = [(compact, Wish::Compact { always }), (send, Wish::Send { always }), (leave, Wish::Leave)];
            chosen.into_iter().find_map(|(pressed, wish)| pressed.then_some(wish))
        });
        let leaves = shown.should_close();
        shown.inner.or_else(|| leaves.then_some(Wish::Leave))
    }
}

/// How many tokens the next message has read again, when nothing runs and they are enough to ask.
pub fn forgotten(thread: &Thread, now: Time) -> Option<u64> {
    let read = thread.context.as_ref().filter(|read| read.pending != Some(true) && read.tokens >= LONG)?;
    let rests = matches!(thread.status, ThreadStatus::Idle | ThreadStatus::Error);
    let cold = match &thread.prompt_cache {
        // Another model never knew it, and a summary by the one before is not what the person wants.
        Some(cache) if cache.model != thread.model || cache.account_id != thread.account_id => false,
        Some(cache) => {
            let most = cache.max_seconds.unwrap_or_default().max(cache.ttl_seconds);
            now.0 - cache.at.0 >= i64::from(most) * 1000
        }
        None => read.breakdown.is_some_and(|parts| parts.cache > 0) && now.0 - read.at.0 >= USUAL,
    };
    (rests && cold).then_some(read.tokens)
}

/// Whether this is where the person still is, with the same words.
pub fn stands(cold: &Cold, shown: Shown, written: &Written) -> bool {
    shown == Shown::Thread(cold.thread) && cold.holds(written)
}
