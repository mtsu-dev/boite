//! The ways to have an agent answer: its sign-in, its terminal, or the login that the machine already has, side by side.

use super::{
    Hand,
    art::{self, Art},
    setup::{self, Step},
    signing,
};
use crate::{
    app::Order,
    form::{Field, Form},
    logo,
    sheet::{Look, press},
    store::{Change, News},
    texts::{CHECK_AGAIN, INSTALL, INSTALL_IT, PERSONAL, Text},
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::{
    Empty,
    accounts::{Account, Add, AddParams},
    installs::{self, InstallState},
    providers::{self, Provider, SignInKind, SignsIn},
};
use egui::{Galley, Rect, StrokeKind, pos2, vec2};
use std::sync::Arc;

const GUIDE: Text = Text("Install guide", "Instructions d'installation");
const BY_ITSELF: Text = Text(
    "{} installs with its own installer. Run it, then check again here.",
    "{} s'installe avec son propre installateur. Lancez-le, puis vérifiez à nouveau ici.",
);
const ELSEWHERE: Text = Text(
    "{} signs in from its own window. Sign in there, then check again.",
    "{} se connecte depuis sa propre fenêtre. Connectez-vous là-bas, puis vérifiez à nouveau.",
);
pub const REINSTALL: Text = Text("Reinstall", "Réinstaller");
const MEND: Text = Text("Repair {}", "Réparer {}");
const SIZE: Text = Text("Download size: {}.", "Taille du téléchargement\u{a0}: {}.");
const GOOGLE: Text = Text("Sign in with Google", "Se connecter avec Google");
const INSTALL_FIRST: Text = Text("Install and sign in", "Installer et se connecter");
const FIRST: Text = Text("Boite will install the agent first ({}).", "Boite installe d'abord l'agent ({}).");
pub const SHELL: Text = Text("Open terminal", "Ouvrir le terminal");
const HERE: Text = Text("Sign in here", "Connexion dans Boite");
const WITH: Text = Text("Sign in with {}", "Se connecter avec {}");
const PERSONAL_HINT: Text = Text(
    "Sign in with your personal Google account in your browser.",
    "Connectez-vous à Google dans votre navigateur avec votre compte personnel.",
);
const PERSONAL_MANUAL: Text = Text(
    "Boite can't download the personal agent on this machine. If you installed it yourself, check again.",
    "Boite ne peut pas télécharger l'agent personnel sur cette machine. Si vous l'avez installé, relancez la détection.",
);
const FREE: Text = Text(
    "You can use the free models in {} without an account.",
    "Vous pouvez utiliser les modèles gratuits de {} sans compte.",
);
const DEVICE: Text = Text(
    "Sign in to ChatGPT in your browser and enter the code Boite shows here.",
    "Connectez-vous à ChatGPT dans votre navigateur et saisissez le code affiché ici.",
);
const BROWSER: Text = Text(
    "Open the sign-in page and finish in your browser.",
    "Ouvrez la page de connexion et terminez dans votre navigateur.",
);
const LOCAL: Text = Text("Already signed in?", "Déjà connecté\u{a0}?");
const LOCAL_HINT: Text = Text(
    "Use the account and settings from the {} command line on this computer.",
    "Utilisez le compte et les réglages de {} dans le terminal de cet ordinateur.",
);
pub const USE_CLI: Text = Text("Use terminal login", "Utiliser la session du terminal");
const WORK_HINT: Text = Text(
    "Link the Antigravity CLI on this computer. Boite opens its terminal here for your work account.",
    "Liez la CLI Antigravity de cet ordinateur. Boite ouvre son terminal ici pour votre compte pro.",
);
const WORK: Text = Text("Connect my work account", "Connecter mon compte pro");
const ENTERPRISE: &str = "Gemini Enterprise";
const LINK: Text =
    Text("Already signed in? Use terminal login", "Déjà connecté\u{a0}? Utiliser la session du terminal");
const PATH: Text = Text("Full path to agy", "Chemin complet vers agy");

const NARROWEST: f32 = 268.0;
const GAP: f32 = 14.0;
const PAD: f32 = 22.0;
const BUTTON: f32 = 44.0;

/// What a person can do from one of them.
#[derive(Clone, Copy)]
enum Deed {
    Look,
    Install,
    Repair,
    SignIn,
    /// Uses the login of the machine.
    Link,
}

struct Way {
    art: Option<Art>,
    title: String,
    said: String,
    /// Its icon, or the mark of the agent.
    sign: Option<char>,
    does: Text,
    look: Look,
    deed: Deed,
}

/// Whether an account can use the login that the machine already has.
pub fn can_link(form: &Form, agent: &Provider) -> bool {
    let store = form.view.store;
    let agy = agent.id == "antigravity";
    agent.enabled
        && setup::through(store, agent).is_none()
        && (agy || (agent.available && !agent.always_isolated))
        && setup::own(store, agent).all(|account| account.isolation_dir.is_some())
}

pub fn show(form: &mut Form, hand: &mut Hand, agent: &Provider, step: Step) {
    let words = form.view.set.words;
    let agy = agent.id == "antigravity";
    if (step == Step::Manual && !agy) || step == Step::External {
        return guide(form, agent, step);
    }
    let mut ways = vec![first(form, agent, step)];
    if can_link(form, agent) {
        ways[0].look = if agy { Look::Outline } else { ways[0].look };
        ways.push(Way {
            art: Some(if agy { Art::Work } else { Art::Terminal }),
            title: if agy { ENTERPRISE.into() } else { words.say(LOCAL).into() },
            said: if agy { words.say(WORK_HINT).into() } else { words.fill(LOCAL_HINT, &agent.name) },
            sign: Some(icon::TERMINAL),
            does: if agy { WORK } else { USE_CLI },
            look: if agy { Look::Primary } else { Look::Outline },
            deed: Deed::Link,
        });
    }
    let deed = cards(form, agent, &ways);
    if agy && ways.len() > 1 {
        let hint = words.say(PATH);
        let place = form.more(52.0).shrink2(vec2(0.0, 8.0));
        // It says where the program is, to the two buttons that use it.
        form.write(place, hint, "", Field { hint, stays: true, ..Field::default() });
        let rect = form.more(44.0);
        if form.end(&mut rect.right(), rect.center().y, (None, words.say(LINK)), Look::Bare).clicked() {
            form.orders.push(link_agy(form, agent, |account| News::Store(Change::Account(account))));
        }
    }
    if let Some(deed) = deed {
        run(form, hand, agent, deed);
    }
}

/// An agent that Boite cannot bring or sign in: where that is done, and a look at whether it was.
fn guide(form: &mut Form, agent: &Provider, step: Step) {
    let words = form.view.set.words;
    let said = words.fill(if step == Step::Manual { BY_ITSELF } else { ELSEWHERE }, &agent.name);
    form.remark(&said, form.view.set.theme.muted);
    let rect = form.more(48.0);
    let mut right = rect.right();
    if step == Step::Manual
        && let Some(page) = setup::guide(&agent.id)
        && form.end(&mut right, rect.center().y, (Some(icon::OUT), words.say(GUIDE)), Look::Primary).clicked()
    {
        form.orders.push(Order::Visit(page.into()));
    }
    if form.end(&mut right, rect.center().y, (Some(icon::REFRESH), words.say(CHECK_AGAIN)), Look::Bare).clicked() {
        form.orders.push(look_again());
    }
}

fn look_again() -> Order {
    Order::tell::<providers::Reload>(Empty {})
}

fn first(form: &Form, agent: &Provider, step: Step) -> Way {
    let words = form.view.set.words;
    let agy = agent.id == "antigravity";
    let kind = match agent.login {
        SignsIn::By { kind } => Some(kind),
        SignsIn::Never(_) => None,
    };
    let is_shell = kind == Some(SignInKind::Terminal);
    let repairs = step == Step::Repair;
    let gateway = setup::through(form.view.store, agent).is_some();
    let installs = matches!(step, Step::Install | Step::Repair)
        && (agent.sign_in_optional == Some(true) || (kind.is_none() && !agy) || gateway);
    let size = match &agent.install {
        Some(InstallState::Absent { archive_bytes, .. }) if step == Step::Install => Some(words.weight(*archive_bytes)),
        _ => None,
    };
    let said = match kind {
        _ if repairs => words.say(step.name()).into(),
        _ if step == Step::Manual => words.say(PERSONAL_MANUAL).into(),
        _ if installs && agent.sign_in_optional == Some(true) => words.fill(FREE, &agent.name),
        _ if installs => words.say(step.name()).into(),
        _ if agy => words.say(PERSONAL_HINT).into(),
        Some(SignInKind::Device) => words.say(DEVICE).into(),
        Some(SignInKind::Terminal) if agent.protocol == "pi" => words.say(signing::IN_PI).into(),
        Some(SignInKind::Terminal) => words.say(setup::needs(&agent.id).unwrap_or(signing::IN_SHELL)).into(),
        _ => words.say(BROWSER).to_string(),
    };
    let said = match size {
        Some(size) => format!("{said} {}", words.fill(if installs { SIZE } else { FIRST }, size)),
        None => said,
    };
    let title = match () {
        () if installs || repairs => words.fill(if repairs { MEND } else { INSTALL_IT }, &agent.name),
        () if agy => words.say(PERSONAL).into(),
        () if is_shell => words.say(HERE).into(),
        () => words.fill(WITH, &agent.name),
    };
    let (does, deed) = match step {
        Step::Manual => (CHECK_AGAIN, Deed::Look),
        Step::Repair => (REINSTALL, Deed::Repair),
        Step::Install if installs => (INSTALL, Deed::Install),
        Step::Install => (if agy { GOOGLE } else { INSTALL_FIRST }, Deed::Install),
        _ if agy => (GOOGLE, Deed::SignIn),
        _ if is_shell => (SHELL, Deed::SignIn),
        _ => (super::SIGN_IN, Deed::SignIn),
    };
    let sign = match () {
        () if step == Step::Manual => Some(icon::REFRESH),
        () if is_shell && !installs => Some(icon::TERMINAL),
        () if agy => Some(icon::OUT),
        () => None,
    };
    let art = (!installs && !repairs).then_some(if is_shell { Art::Terminal } else { Art::Page });
    Way { art, title, said, sign, does, look: Look::Primary, deed }
}

/// Draws them as cards of one height, as many beside one another as there is room for.
fn cards(form: &mut Form, agent: &Provider, ways: &[Way]) -> Option<Deed> {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let all = form.wide();
    let across = (((all + GAP) / (NARROWEST + GAP)) as usize).clamp(1, ways.len());
    let wide = (all - GAP * (across - 1) as f32) / across as f32;
    let inside = wide - 2.0 * PAD;
    let laid: Vec<(Arc<Galley>, Arc<Galley>)> = ways
        .iter()
        .map(|way| {
            let title = set.text(&way.title, Theme::text(Face::Title, 20.0, theme.foreground), inside);
            (title, set.text(&way.said, Theme::text(Face::Text, TEXT_META, theme.muted), inside))
        })
        .collect();
    let words = |(title, said): &(Arc<Galley>, Arc<Galley>)| title.size().y + said.size().y + 10.0;
    let words = laid.iter().map(words).fold(0.0, f32::max);
    let art = if ways.iter().any(|way| way.art.is_some()) { art::TALL + 14.0 } else { 0.0 };
    let tall = PAD * 2.0 + art + words + 20.0 + BUTTON;
    let rows = ways.len().div_ceil(across) as f32;
    let room = form.more(rows * (tall + GAP));
    let mut deed = None;
    for (nth, (way, (title, said))) in ways.iter().zip(laid).enumerate() {
        let at = vec2((nth % across) as f32 * (wide + GAP), (nth / across) as f32 * (tall + GAP));
        let card = Rect::from_min_size(room.min + at, vec2(wide, tall));
        form.ui.painter().rect(card, 16, theme.card, Theme::hairline(theme.border), StrokeKind::Inside);
        let mut at = card.min + vec2(PAD, PAD);
        if let Some(art) = way.art {
            art::draw(form.ui.painter(), theme, at + vec2(-4.0, -4.0), art);
            at.y += art::TALL + 14.0;
        }
        let below = title.size().y + 10.0;
        form.read(at, title, theme.foreground);
        form.read(at + vec2(0.0, below), said, theme.muted);
        let place =
            Rect::from_min_max(pos2(card.left() + PAD, card.bottom() - PAD - BUTTON), card.max - vec2(PAD, PAD));
        if way_button(form, agent, way, place) {
            deed = Some(way.deed);
        }
    }
    deed
}

fn way_button(form: &mut Form, agent: &Provider, way: &Way, place: Rect) -> bool {
    let set = form.view.set;
    let does = set.words.say(way.does);
    let pressed = press(form.ui, form.ui.scope_id().with(("way", does)), place, does, way.look, set.theme);
    let ink = if way.look == Look::Primary { set.theme.accent_ink } else { set.theme.foreground };
    let said = set.line(does, Theme::text(Face::Medium, TEXT_BODY, ink), place.width() - 40.0);
    let left = place.center().x - (said.size().x + 26.0) / 2.0;
    let mark = pos2(left + 9.0, place.center().y);
    if let Some(sign) = way.sign {
        let sign = set.icon(sign, 17.0, ink);
        form.ui.painter().galley(mark - sign.size() / 2.0, sign, ink);
    } else {
        logo::show(form.ui, set, &agent.id, &agent.name, mark, 18.0);
    }
    form.ui.painter().galley(pos2(left + 26.0, place.center().y - said.size().y / 2.0), said, ink);
    pressed.clicked()
}

fn run(form: &mut Form, hand: &mut Hand, agent: &Provider, deed: Deed) {
    match deed {
        Deed::Look => form.orders.push(look_again()),
        Deed::Link if agent.id == "antigravity" => form.orders.push(link_agy(form, agent, News::Joined)),
        Deed::Link => form.orders.push(link(form, agent)),
        Deed::SignIn => {
            let another = hand.adds.take().is_some();
            form.orders.extend(sign_in(form, hand, agent, another));
        }
        Deed::Install => {
            hand.adds = None;
            form.orders.push(super::install(form.view.store, hand, agent));
        }
        // Files that do not run are taken away first. The install goes on from the answer: what is refused, or taken
        // away later for good, brings nothing back.
        Deed::Repair => {
            hand.adds = None;
            let id = agent.id.clone();
            let params = installs::ProviderParams { provider_id: id.clone() };
            form.orders.push(Order::ask::<installs::Uninstall>(params, move |state| News::Cleared(id.clone(), state)));
        }
    }
}

/// Signs in an account that Boite made and nobody is in, or one more.
pub fn sign_in(form: &Form, hand: &mut Hand, agent: &Provider, another: bool) -> Option<Order> {
    let store = form.view.store;
    let out = |account: &&Account| account.status != api::accounts::AccountStatus::Ok;
    let own = || setup::own(store, agent).filter(out);
    // In a terminal the person's own agent signs in, as if they had typed it.
    let theirs = || own().find(|one| setup::takes_terminal(agent) && one.isolation_dir.is_none());
    let account = (!another).then(|| theirs().or_else(|| own().find(|one| one.isolation_dir.is_some())));
    if let Some(account) = account.flatten() {
        return signing::enter(hand, agent, account);
    }
    let label = setup::next_label(store, agent);
    let params = AddParams { provider_id: agent.id.clone(), label, use_default_location: false, antigravity_cli: None };
    Some(Order::ask::<Add>(params, News::Joined))
}

/// An account on the login that the machine has.
pub fn link(form: &Form, agent: &Provider) -> Order {
    let label = setup::next_label(form.view.store, agent);
    let params = AddParams { provider_id: agent.id.clone(), label, use_default_location: true, antigravity_cli: None };
    Order::tell::<Add>(params)
}

/// An account on the command line of Antigravity, where the person said it is.
fn link_agy(form: &Form, agent: &Provider, news: fn(Account) -> News) -> Order {
    let path = form.held(form.view.set.words.say(PATH)).map(str::trim).filter(|path| !path.is_empty());
    let antigravity_cli = Some(path.unwrap_or("agy").into());
    let params = AddParams {
        provider_id: agent.id.clone(),
        label: ENTERPRISE.into(),
        use_default_location: false,
        antigravity_cli,
    };
    Order::ask::<Add>(params, news)
}
