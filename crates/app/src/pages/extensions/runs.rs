//! What an extension runs, in its dialog: its program and its gateway, whether they start with Boite, and the logins it
//! keeps.

use super::{Acts, told};
use crate::{
    app::Order,
    facts::{Facts, Mark},
    form::Form,
    limits,
    pages::accounts::masked,
    popover::tag,
    sheet::{Look, press},
    texts::{ACTIVE, OPEN_IT, REFRESH, RESTART, STOP, Text},
    theme::{Face, TEXT_META, Theme, icon},
    tip,
};
use api::plugins::{
    AccountAction, AccountParams, Accounts, AccountsParams, App, AppStatus, Autostart, AutostartParams, ChangeAccount,
    Control, ControlParams, Gateway, GatewayStatus, Plugin, Pool, PoolAccount,
};
use egui::{Color32, Rect, pos2};
use std::collections::HashSet;

const START: Text = Text("Start", "Lancer");
const WITH_BOITE: Text = Text("Start with Boite", "Démarrer avec Boite");
const KEEPS: Text = Text(
    "Its sign-ins and database live in {}, and stay there when it is uninstalled.",
    "Ses connexions et sa base sont dans {}, et y restent si on la désinstalle.",
);
pub const POOLS: Text = Text("Account pools", "Pools de comptes");
const POOLS_ABOUT: Text = Text(
    "CLI logins, separate from the Boite accounts connected in Providers.",
    "Des logins CLI, distincts des comptes Boite connectés dans Fournisseurs.",
);
const EMPTY: Text = Text("No saved account in this pool.", "Aucun compte enregistré dans ce pool.");
const KEEP: Text = Text("Save current CLI login", "Enregistrer le login CLI actuel");
const USE: Text = Text("Use this account", "Utiliser ce compte");
const USE_ABOUT: Text = Text(
    "This changes the provider's default CLI login for future turns, including outside Boite. Isolated Boite accounts keep their own login.",
    "Cela change le login CLI par défaut du fournisseur pour les tours suivants, y compris hors de Boite. Les comptes Boite isolés gardent le leur.",
);
const FORGET: Text = Text("Forget account", "Oublier le compte");
const FORGET_ABOUT: Text =
    Text("Removes this login from the plugin's pool.", "Retire ce login du pool de l'extension.");

/// The logins as the core said them last, while others are asked for.
#[derive(Default)]
pub struct Logins {
    shown: Option<Mark>,
    asked: Option<Mark>,
    /// A change of them that goes on.
    change: Option<Mark>,
    /// Those whose address is said.
    said: HashSet<String>,
}

impl Logins {
    pub fn ask(&mut self, orders: &mut Vec<Order>, id: &str, refresh: bool) {
        let mark = Mark::next();
        self.asked = Some(mark);
        orders.push(Order::learn_to::<Accounts>(mark, AccountsParams { id: id.into(), refresh }));
    }

    fn settle(&mut self, facts: &Facts, orders: &mut Vec<Order>, id: &str) {
        if self.change.is_some_and(|mark| facts.to::<ChangeAccount>(mark).is_some()) {
            self.change = None;
            self.ask(orders, id, false);
        }
        if let Some(asked) = self.asked.filter(|mark| facts.to::<Accounts>(*mark).is_some()) {
            (self.shown, self.asked) = (Some(asked), None);
        }
    }
}

/// Whether what goes at the end of a line has one of its own under it, as on a phone. It goes by the page and not by the
/// names, so that nothing moves as a button asks once more.
fn is_narrow(form: &Form) -> bool {
    form.wide() < 400.0
}

/// A line that says how something runs, with its buttons.
fn state(
    form: &mut Form,
    (what, about): (Text, String),
    (said, ink): (String, Color32),
    (is_live, may): (bool, bool),
) -> Option<Control> {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let place = form.room(52.0);
    let (middle, mut asked) = (place.center().y, None);
    let acts_at = if is_narrow(form) { form.more(40.0) } else { place };
    let mut right = acts_at.right();
    let acts: &[_] = match is_live {
        true => &[(icon::SQUARE, STOP, Control::Stop), (icon::AGAIN, RESTART, Control::Restart)],
        false => &[(icon::PLAY, START, Control::Start)],
    };
    form.part("acts", may, |form| {
        for (sign, name, control) in acts {
            let look = if is_live { Look::Bare } else { Look::Outline };
            if form.end(&mut right, acts_at.center().y, (Some(*sign), set.words.say(*name)), look).clicked() {
                asked = Some(*control);
            }
        }
    });
    form.ui.painter().circle_filled(pos2(place.left() + 3.0, middle), 3.0, ink);
    let ends = if acts_at == place { right - 8.0 } else { place.right() } - tip::ROOM;
    let line = format!("{} · {said}", set.words.say(what));
    let line = set.line(line, Theme::text(Face::Medium, TEXT_META, theme.foreground), ends - place.left() - 12.0);
    let (at, wide) = (pos2(place.left() + 12.0, middle - line.size().y / 2.0), line.size().x);
    form.read(at, line, theme.foreground);
    if !about.is_empty() {
        tip::show(form.ui, set, pos2(at.x + wide, middle), set.words.say(what), &[("", &about)]);
    }
    asked
}

fn trouble(form: &mut Form, error: Option<&String>, crashed: bool) {
    let theme = form.view.set.theme;
    if let Some(error) = error {
        let error = form.view.set.words.kept(error);
        form.remark(&error, if crashed { theme.danger } else { theme.muted });
    }
}

fn autostart(form: &mut Form, plugin: &Plugin, on: bool, acts: &mut Acts) {
    let name = form.view.set.words.say(WITH_BOITE);
    if form.switch(name, "", on) {
        let id = plugin.id.clone();
        acts.ask::<Autostart>(form.orders, &plugin.id, AutostartParams { id, autostart: !on });
    }
}

/// Its program and its gateway.
pub fn show(form: &mut Form, plugin: &Plugin, acts: &mut Acts) {
    let (theme, words, id) = (form.view.set.theme, form.view.set.words, plugin.id.clone());
    if let Some(app) = &plugin.app {
        form.part("app", true, |form| {
            let is_live = matches!(app.status, AppStatus::Running | AppStatus::Starting);
            let may = app.status != AppStatus::Unavailable;
            let what = (told::kind(app), String::new());
            if let Some(action) = state(form, what, told::app(words, theme, app), (is_live, may)) {
                acts.ask::<App>(form.orders, &plugin.id, ControlParams { id: id.clone(), action });
            }
            trouble(form, app.error.as_ref(), app.status == AppStatus::Crashed);
            autostart(form, plugin, app.autostart, acts);
        });
    }
    let Some(gateway) = &plugin.gateway else { return };
    form.part("gateway", true, |form| {
        let is_live = !matches!(gateway.status, GatewayStatus::Stopped | GatewayStatus::Crashed);
        let what = (told::GATEWAY, words.fill(KEEPS, &gateway.data_dir));
        if let Some(action) = state(form, what, told::gateway(words, theme, gateway), (is_live, true)) {
            acts.ask::<Gateway>(form.orders, &plugin.id, ControlParams { id: id.clone(), action });
        }
        trouble(form, gateway.error.as_ref(), gateway.status == GatewayStatus::Crashed);
        // Its page answers on that machine alone.
        if gateway.status == GatewayStatus::Running && !form.view.store.afar {
            let place = form.more(40.0);
            let opens = words.fill(OPEN_IT, &plugin.name);
            let (what, at) = ((Some(icon::OUT), &*opens), (place.top() + 16.0, place.width() - 30.0));
            if form.start_in(&mut (place.left() - 10.0), at, what, Look::Bare).clicked() {
                form.orders.push(Order::Visit(format!("http://127.0.0.1:{}/admin/", gateway.port)));
            }
        }
        if plugin.app.is_none() {
            autostart(form, plugin, gateway.autostart, acts);
        }
    });
}

/// The logins it keeps, by provider.
pub fn pools(form: &mut Form, plugin: &Plugin, logins: &mut Logins, acts: &mut Acts) {
    let (words, theme, facts) = (form.view.set.words, form.view.set.theme, &form.view.store.facts);
    logins.settle(facts, form.orders, &plugin.id);
    let place = form.room(48.0);
    let (mut right, middle) = (place.right(), place.center().y);
    form.part("again", logins.asked.is_none(), |form| {
        if form.end(&mut right, middle, (Some(icon::REFRESH), words.say(REFRESH)), Look::Bare).clicked() {
            logins.ask(form.orders, &plugin.id, true);
        }
    });
    let title = Theme::text(Face::Title, TEXT_META, theme.foreground);
    let title = form.view.set.line(words.say(POOLS), title, right - place.left() - tip::ROOM);
    let (at, wide) = (pos2(place.left(), middle - title.size().y / 2.0), title.size().x);
    form.read(at, title, theme.foreground);
    let about = [("", words.say(POOLS_ABOUT))];
    tip::show(form.ui, form.view.set, pos2(at.x + wide, middle), words.say(POOLS), &about);
    match logins.shown.and_then(|mark| facts.to::<Accounts>(mark)) {
        None => form.wait(),
        Some(Err(reason)) => form.note(reason, theme.danger),
        Some(Ok(pools)) => {
            for pool in pools {
                form.part(&pool.provider, true, |form| one(form, plugin, pool, logins, acts));
            }
        }
    }
}

fn one(form: &mut Form, plugin: &Plugin, pool: &Pool, logins: &mut Logins, acts: &mut Acts) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let mut change = |orders: &mut Vec<Order>, action, email: Option<&String>| {
        let (id, provider) = (plugin.id.clone(), pool.provider.clone());
        let params = AccountParams { id, provider, action, email: email.cloned() };
        logins.change = Some(acts.ask::<ChangeAccount>(orders, &plugin.id, params));
    };
    let place = form.room(48.0);
    let (mut right, middle) = (place.right(), place.center().y);
    let keep = (None, words.say(KEEP));
    let kept = if is_narrow(form) {
        let under = form.more(40.0);
        form.start(&mut { under.left() }, under.center().y, keep, Look::Outline)
    } else {
        form.end(&mut right, middle, keep, Look::Outline)
    };
    if kept.clicked() {
        change(form.orders, AccountAction::Add, None);
    }
    let name = form.view.store.provider(&pool.provider).map_or(&pool.provider, |provider| &provider.name);
    let name = set.line(name, Theme::text(Face::Medium, TEXT_META, theme.foreground), right - place.left() - 8.0);
    form.read(pos2(place.left(), middle - name.size().y / 2.0), name, theme.foreground);
    if pool.accounts.is_empty() {
        form.remark(words.say(EMPTY), theme.muted);
    }
    for account in &pool.accounts {
        form.part(&account.email, true, |form| {
            if let Some(action) = login(form, account, &mut logins.said) {
                change(form.orders, action, Some(&account.email));
            }
        });
    }
}

/// A login: whose it is, which is said once it is pressed, what can be done with it and what is left of it.
fn login(form: &mut Form, account: &PoolAccount, said: &mut HashSet<String>) -> Option<AccountAction> {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let place = form.more(34.0);
    let middle = place.top() + 14.0;
    let is_said = said.contains(&account.email);
    let whose = if is_said { account.email.clone() } else { masked(&account.email) };
    let text = set.line(whose, Theme::text(Face::Medium, TEXT_META, theme.foreground), place.width() * 0.6);
    let shown = Rect::from_min_size(pos2(place.left(), middle - text.size().y / 2.0), text.size());
    let name = if is_said { &*account.email } else { words.say(crate::pages::accounts::REVEAL) };
    if press(form.ui, form.ui.scope_id().with("whose"), shown, name, Look::Drawn, theme).clicked()
        && !said.remove(&account.email)
    {
        said.insert(account.email.clone());
    }
    form.ui.painter().galley(shown.min, text, theme.foreground);
    if account.active {
        tag(form.ui, set, pos2(shown.right() + 8.0, middle), words.say(ACTIVE), theme.success);
    }
    let (mut acts, mut action) = (form.more(36.0), None);
    let mut left = acts.left() - 10.0;
    let mut all = vec![(icon::CLOSE, FORGET, FORGET_ABOUT, AccountAction::Remove)];
    if !account.active {
        all.insert(0, (icon::CHECK, USE, USE_ABOUT, AccountAction::Switch));
    }
    for (nth, (sign, name, about, does)) in all.into_iter().enumerate() {
        if nth > 0 && is_narrow(form) {
            acts = form.more(36.0);
            left = acts.left() - 10.0;
        }
        let middle = acts.top() + 14.0;
        if form.start_sure(&mut left, middle, sign, (&account.email, words.say(name))) {
            action = Some(does);
        }
        tip::show(form.ui, set, pos2(left - 10.0, middle), words.say(name), &[("", words.say(about))]);
        left += tip::ROOM;
    }
    form.inset(|form| {
        form.ui.vertical(|ui| {
            account.windows.iter().for_each(|window| limits::whole(ui, set, window, false, limits::reads::State::Read))
        });
    });
    action
}
