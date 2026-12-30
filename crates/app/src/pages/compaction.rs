//! When conversations are made shorter by themselves: what all of them do, and what those of one kind do in its place.

use crate::{
    app::Order,
    facts::Mark,
    form::{Field, Form, Tile, hand, keep},
    store::Store,
    texts::{RECOMMENDED, TOKENS, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    rules::{Items, Whole},
    settings::{self, AutoCompact, CompactionByType, CompactionPolicy, Moment},
};
use egui::{Id, Rect, vec2};
use serde::de::DeserializeOwned;
use serde_json::Value;

pub const TITLE: Text = Text("Compaction defaults by agent type", "Compaction par type d'agent");
const OWN: Text = Text("Customize {}", "Personnaliser\u{a0}: {}");
const OWN_HINT: Text = Text(
    "Each type inherits the common settings until customized. Customizing copies the common compaction policy. Turn this off to restore inheritance.",
    "Chaque type hérite des réglages communs tant qu'il n'est pas personnalisé. La personnalisation reprend la politique de compaction commune. Désactivez-la pour rétablir l'héritage.",
);
pub(super) const INHERITS: Text = Text("Uses the common settings.", "Utilise les réglages communs.");
const BY_ITSELF: Text = Text(
    "Conversations compact at your own token limit and at the idle moments you pick",
    "Les conversations se compactent à votre limite de jetons et aux moments calmes choisis",
);
const BEHIND: Text = Text(
    "Automatic compactions run in the background while you work",
    "Les compactions automatiques se font en arrière-plan pendant que vous travaillez",
);
pub(super) const WHEN: Text = Text("Idle moments", "Moments d'inactivité");
const SIZE: Text = Text("Context size", "Taille du contexte");
const NO_LIMIT: Text = Text(
    "Off: no token limit. The turn-end and background moments can compact at any size; cache expiry keeps its smallest context below.",
    "Désactivé\u{a0}: aucune limite de jetons. Les moments de fin de tour et d'arrière-plan peuvent compacter quelle que soit la taille\u{a0}; l'expiration du cache garde son plus petit contexte ci-dessous.",
);
const LIMIT: Text = Text(
    "Compacts when this limit is reached, regardless of selected moments: at the next safe native tool boundary where supported, otherwise between turns. Turn-end and background moments compact from 85% of it (at least 64,000 tokens); cache expiry does not wait for it.",
    "Compacte dès cette limite atteinte, quels que soient les moments sélectionnés\u{a0}: au prochain point sûr entre outils natifs si le protocole le permet, sinon entre deux tours. Les moments de fin de tour et d'arrière-plan compactent à partir de 85\u{a0}% de cette limite (au moins 64\u{a0}000 jetons)\u{a0}; l'expiration du cache reste indépendante.",
);
pub(super) const ANY_SIZE: Text = Text("Any size", "Toute taille");
const ANY_LIFE: Text = Text("Any lifetime", "Toute durée");
pub(super) const NATIVE: Text = Text("Native summary prompt", "Résumé natif");
const RANGE: Text = Text("A whole number from 1000 to 10000000.", "Un nombre entier de 1000 à 10000000.");

/// What the core does where a rule names none: `packages/contracts/src/settings.ts`.
pub(super) const LEAST_TOKENS: u32 = 100_000;
pub(super) const LEAST_SECONDS: u32 = 3600;
/// What the limit is when it is turned on.
const FIRST: u32 = 200_000;
const LIMITS: [Option<u32>; 4] = [Some(100_000), Some(200_000), Some(400_000), Some(800_000)];
const FLOORS: [Option<u32>; 4] = [None, Some(60_000), Some(100_000), Some(200_000)];
const LIVES: [Option<u32>; 3] = [None, Some(1800), Some(3600)];

/// The conversations that a rule is for.
#[derive(Clone, Copy, Default, PartialEq)]
enum Kind {
    #[default]
    Common,
    Agent,
    Subagent,
    Bot,
}

impl Kind {
    const ALL: [Self; 4] = [Self::Common, Self::Agent, Self::Subagent, Self::Bot];

    const fn name(self) -> Text {
        match self {
            Self::Common => Text("Common", "Commun"),
            Self::Agent => Text("Conversations", "Conversations"),
            Self::Subagent => Text("Subagents", "Sous-agents"),
            Self::Bot => Text("Mochis", "Mochis"),
        }
    }

    /// Its place among the rules of their own.
    const fn of(self, all: &mut CompactionByType) -> Option<&mut Option<CompactionPolicy>> {
        match self {
            Self::Common => None,
            Self::Agent => Some(&mut all.agent),
            Self::Subagent => Some(&mut all.subagent),
            Self::Bot => Some(&mut all.bot),
        }
    }
}

/// The conversations that a rule of their own is for, by its key.
pub(super) fn kind(key: &str) -> Option<Text> {
    let kind = match key {
        "agent" => Kind::Agent,
        "subagent" => Kind::Subagent,
        "bot" => Kind::Bot,
        _ => return None,
    };
    Some(kind.name())
}

/// When nobody waits for a conversation.
pub(super) const fn when(moment: Moment) -> Text {
    match moment {
        Moment::CacheExpiry => Text("Before the prompt cache expires", "Avant l'expiration du cache de prompt"),
        Moment::Background => {
            Text("While the agent waits on background work", "Pendant que l'agent attend un travail en arrière-plan")
        }
        Moment::TurnEnd => Text("As soon as the agent has finished", "Dès que l'agent a terminé"),
    }
}

/// How long a cache lasts.
pub(super) fn lasts(words: &Words, seconds: Option<u32>) -> String {
    match seconds {
        None => words.say(ANY_LIFE).into(),
        Some(life) if life.is_multiple_of(3600) => format!("{}\u{a0}h", life / 3600),
        Some(life) => format!("{}\u{a0}min", (life + 30) / 60),
    }
}

/// What a person has in hand on the card.
#[derive(Clone, Default)]
struct Hand {
    kind: Kind,
    /// What was sent, until the core answers each: the next change goes on from the last of its setting.
    sent: Vec<(Mark, &'static str, Value)>,
    refused: Option<String>,
    /// The field that holds no number the core would take.
    wrong: Option<&'static str>,
    /// The limit before it was turned off, which it has again once it is on.
    limit: Option<u32>,
}

impl Hand {
    /// A setting as it will be once what was sent is taken.
    fn read<T: DeserializeOwned + Default>(&self, store: &Store, key: &str) -> T {
        let sent = self.sent.iter().rfind(|(_, sent, _)| *sent == key).map(|(.., value)| value);
        let value = sent.or_else(|| store.settings.get(key)).cloned().unwrap_or_default();
        serde_json::from_value(value).unwrap_or_default()
    }

    fn common(&self, store: &Store) -> CompactionPolicy {
        CompactionPolicy {
            auto_compact: self.read(store, "autoCompact"),
            background_compaction: self.read(store, "backgroundCompaction"),
            compaction_summary: self.read(store, "compactionSummary"),
        }
    }

    /// The rule that this kind has of its own.
    fn own(&self, store: &Store) -> Option<CompactionPolicy> {
        self.kind.of(&mut self.read(store, "compactionByType"))?.take()
    }

    fn send(&mut self, form: &mut Form, key: &'static str, value: Value) {
        let mark = Mark::next();
        let params = [(key.to_string(), value.clone())].into_iter().collect();
        form.orders.push(Order::learn_to::<settings::Set>(mark, params));
        self.sent.push((mark, key, value));
        self.refused = None;
    }

    /// Writes the rule of its kind, or takes it away. Those of the others stay as they are.
    fn write_own(&mut self, form: &mut Form, own: Option<CompactionPolicy>) {
        let mut all = self.read(form.view.store, "compactionByType");
        if let Some(place) = self.kind.of(&mut all) {
            *place = own;
        }
        self.send(form, "compactionByType", serde_json::json!(all));
    }

    fn write(&mut self, form: &mut Form, (was, now): (&CompactionPolicy, CompactionPolicy)) {
        if self.kind != Kind::Common {
            return self.write_own(form, Some(now));
        }
        if was.auto_compact != now.auto_compact {
            self.send(form, "autoCompact", serde_json::json!(now.auto_compact));
        } else if was.background_compaction != now.background_compaction {
            self.send(form, "backgroundCompaction", now.background_compaction.into());
        } else {
            self.send(form, "compactionSummary", serde_json::json!(now.compaction_summary));
        }
    }
}

/// Draws with what is in hand, as the core left it.
fn holding(form: &mut Form, draw: impl FnOnce(&mut Form, &mut Hand)) {
    let (store, id) = (form.view.store, Id::unique("compaction"));
    let mut hand = hand::<Hand>(form.ui.ctx(), store, id);
    let Hand { sent, refused, .. } = &mut hand;
    sent.retain(|(mark, ..)| match store.facts.to::<settings::Set>(*mark) {
        None => true,
        // The settings have it by now, or never will.
        Some(answer) => {
            answer.err().into_iter().for_each(|reason| *refused = Some(reason.into()));
            false
        }
    });
    draw(form, &mut hand);
    keep(form.ui.ctx(), store, id, hand);
}

/// Draws a part of the rule of the kind that is chosen, and sends what the person changed in it. A kind with no rule
/// of its own shows the common one, which is not changed there.
fn change(form: &mut Form, draw: impl FnOnce(&mut Form, &mut CompactionPolicy, &mut Hand)) {
    holding(form, |form, hand| {
        let own = hand.own(form.view.store);
        if own.is_none() && hand.kind != Kind::Common {
            form.ui.disable();
        }
        let was = own.unwrap_or_else(|| hand.common(form.view.store));
        let mut now = was.clone();
        draw(form, &mut now, hand);
        // One that is not changed there is drawn as it reads, which may not be how it is written.
        if now != was && form.ui.is_enabled() {
            hand.write(form, (&was, now));
        }
    });
}

/// Which conversations the rest of the card is about, and whether they have a rule of their own.
pub fn kinds(form: &mut Form, _: &'static str) {
    let words = form.view.set.words;
    holding(form, |form, hand| {
        let all = Kind::ALL.map(|kind| (kind, words.say(kind.name()).to_string()));
        if let Some(kind) = form.spread(&all, hand.kind) {
            // What is wrong in a field is of the kind that is left.
            form.written.clear();
            (hand.kind, hand.wrong, hand.limit) = (kind, None, None);
        }
        if hand.kind != Kind::Common {
            let own = hand.own(form.view.store);
            let name = words.fill(OWN, words.say(hand.kind.name()));
            form.about(words.say(OWN_HINT));
            let under = if own.is_some() { "" } else { words.say(INHERITS) };
            if form.switch(&name, under, own.is_some()) {
                let next = if own.is_some() { None } else { Some(hand.common(form.view.store)) };
                hand.write_own(form, next);
            }
        }
        if let Some(refused) = &hand.refused {
            form.note(refused, form.view.set.theme.danger);
        }
    });
}

pub fn rule(form: &mut Form, name: &'static str) {
    change(form, |form, policy, _| {
        let is_on = policy.auto_compact.is_some();
        if form.switch(name, form.view.set.words.say(BY_ITSELF), is_on) {
            let moments = Items(vec![Moment::Background, Moment::CacheExpiry]);
            policy.auto_compact = (!is_on).then(|| AutoCompact { moments, ..AutoCompact::default() });
        }
    });
}

/// A rule that names neither a moment nor a size does nothing: it is off.
fn or_off(policy: &mut CompactionPolicy) {
    policy.auto_compact.take_if(|rule| rule.tokens.is_none() && rule.moments.0.is_empty());
}

pub fn before_expiry(form: &mut Form, name: &'static str) {
    moment(form, name, Moment::CacheExpiry);
}

pub fn while_waiting(form: &mut Form, name: &'static str) {
    moment(form, name, Moment::Background);
}

pub fn once_done(form: &mut Form, name: &'static str) {
    moment(form, name, Moment::TurnEnd);
}

fn moment(form: &mut Form, name: &str, which: Moment) {
    let words = form.view.set.words;
    let (sign, says) = match which {
        Moment::CacheExpiry => (icon::TIMER, words.say(RECOMMENDED)),
        Moment::Background => (icon::HOURGLASS, ""),
        Moment::TurnEnd => (icon::CIRCLE_CHECK, ""),
    };
    change(form, |form, policy, _| {
        let Some(rule) = &mut policy.auto_compact else { return };
        if which == Moment::CacheExpiry {
            form.above(words.say(WHEN));
        }
        let is_on = rule.moments.0.contains(&which);
        if form.tile(Tile { sign, name, says, on: Some(is_on) }, 0.0).1 {
            rule.moments.0.retain(|moment| *moment != which);
            rule.moments.0.extend((!is_on).then_some(which));
            rule.moments.0.sort_unstable();
        }
        or_off(policy);
    });
}

pub fn limit(form: &mut Form, name: &'static str) {
    let words = form.view.set.words;
    change(form, |form, policy, hand| {
        let Some(rule) = &mut policy.auto_compact else { return };
        form.above(words.say(SIZE));
        let now = rule.tokens.as_ref().map(|tokens| tokens.0);
        form.about(words.say(if now.is_some() { LIMIT } else { NO_LIMIT }));
        hand.limit = now.or(hand.limit);
        let tile = Tile { sign: icon::RULER, name, says: "", on: Some(now.is_some()) };
        let turned = if now.is_none() {
            form.tile(tile, 0.0).1
        } else {
            let (chosen, turned) = sized(form, &mut hand.wrong, (name, tile), &LIMITS, now);
            rule.tokens = chosen.unwrap_or(now).map(Whole);
            turned
        };
        if turned {
            rule.tokens = if now.is_some() { None } else { Some(Whole(hand.limit.unwrap_or(FIRST))) };
        }
        or_off(policy);
    });
}

/// Whether a rule says something of the caches that expire. A mochi that wakes cold follows it without the moment.
fn minds_caches(rule: &AutoCompact, kind: Kind) -> bool {
    kind == Kind::Bot || rule.moments.0.contains(&Moment::CacheExpiry)
}

pub fn floor(form: &mut Form, name: &'static str) {
    change(form, |form, policy, hand| {
        let Some(rule) = policy.auto_compact.as_mut().filter(|rule| minds_caches(rule, hand.kind)) else { return };
        let now = rule.cache_expiry_min_tokens.as_ref().map(|least| least.as_ref().map(|least| least.0));
        let tile = Tile { sign: icon::TIMER_OFF, name, says: "", on: None };
        let now = now.unwrap_or(Some(LEAST_TOKENS));
        if let Some(chosen) = sized(form, &mut hand.wrong, (name, tile), &FLOORS, now).0 {
            rule.cache_expiry_min_tokens = Some(chosen.map(Whole));
        }
    });
}

/// A tile with a few sizes, and a field for any other. Gives the one that is chosen, and whether its switch turned.
fn sized(
    form: &mut Form,
    wrong: &mut Option<&'static str>,
    (name, tile): (&'static str, Tile),
    sizes: &[Option<u32>],
    now: Option<u32>,
) -> (Option<Option<u32>>, bool) {
    let (set, words) = (form.view.set, form.view.set.words);
    let text = |size: &Option<u32>| match size {
        Some(size) => words.short((*size).into()),
        None => words.say(ANY_SIZE).into(),
    };
    let all: Vec<_> = sizes.iter().map(|size| (*size, text(size))).collect();
    let unit = set.line(words.say(TOKENS), Theme::text(Face::Text, TEXT_META, set.theme.muted), 80.0);
    let field = if now.is_some() { 128.0 + unit.size().x } else { 0.0 };
    let chips = form.chips_in(form.in_tile(), &all, field);
    let is_wrong = now.is_some() && *wrong == Some(name);
    let (place, turned) = form.tile(tile, chips.tall + if is_wrong { 26.0 } else { 0.0 });
    let mut chosen = form.chips((place, &chips), name, &all, Some(now));
    if chosen.is_some() {
        form.forget(name);
        wrong.take_if(|field| *field == name);
    }
    let Some(now) = now else { return (chosen, turned) };
    let field = Rect::from_min_size(place.min + chips.after.min.to_vec2(), vec2(120.0, chips.after.height()));
    form.read(field.right_center() + vec2(8.0, -unit.size().y / 2.0), unit, set.theme.muted);
    if let Some(written) = form.write(field, name, &now.to_string(), Field::default()) {
        let size = written.trim().parse::<u32>().ok().filter(|size| (1_000..=10_000_000).contains(size));
        match size {
            Some(size) => (chosen, *wrong) = (Some(Some(size)), None),
            None => {
                form.put_back(name, written);
                *wrong = Some(name);
            }
        }
    }
    if is_wrong {
        let said = set.line(words.say(RANGE), Theme::text(Face::Text, TEXT_META, set.theme.danger), place.width());
        form.read(place.left_top() + vec2(0.0, chips.tall + 6.0), said, set.theme.danger);
    }
    (chosen, turned)
}

/// The shortest life of a cache that is worth it. One that was set elsewhere has a choice of its own.
pub fn life(form: &mut Form, name: &'static str) {
    let words = form.view.set.words;
    change(form, |form, policy, hand| {
        let Some(rule) = policy.auto_compact.as_mut().filter(|rule| minds_caches(rule, hand.kind)) else { return };
        let now = rule.cache_expiry_min_cache_seconds.as_ref().map(|least| least.as_ref().map(|least| least.0));
        let now = now.unwrap_or(Some(LEAST_SECONDS));
        let mut lives = LIVES.to_vec();
        lives.extend((!LIVES.contains(&now)).then_some(now));
        lives.sort_unstable();
        let all: Vec<_> = lives.into_iter().map(|life| (life, lasts(words, life))).collect();
        let chips = form.chips_in(form.in_tile(), &all, 0.0);
        let tile = Tile { sign: icon::CLOCK_FADING, name, says: "", on: None };
        let place = form.tile(tile, chips.tall).0;
        if let Some(chosen) = form.chips((place, &chips), name, &all, Some(now)) {
            rule.cache_expiry_min_cache_seconds = Some(chosen.map(Whole));
        }
    });
}

pub fn summary(form: &mut Form, name: &'static str) {
    change(form, |form, policy, _| {
        let now = policy.compaction_summary.as_deref().unwrap_or_default();
        if let Some(text) = form.prose(name, "", now, form.view.set.words.say(NATIVE)) {
            policy.compaction_summary = Some(text.trim().to_string()).filter(|text| !text.is_empty());
        }
    });
}

pub fn behind(form: &mut Form, name: &'static str) {
    change(form, |form, policy, _| {
        if form.switch(name, form.view.set.words.say(BEHIND), policy.background_compaction) {
            policy.background_compaction ^= true;
        }
    });
}
