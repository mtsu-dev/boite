//! One account of an agent: who it is, how it stands, and all that can be done with it.

use super::{Hand, setup, signing};
use crate::{
    app::{Order, late},
    facts::Mark,
    form::{Field, Form, Sent},
    menu,
    pages::asks,
    sheet::{Look, press, spinner},
    store::News,
    texts::{CANCEL, CONNECTED, PERSONAL, REMOVE, RENAME, SAVE, SIGN_IN_AGAIN, Text},
    theme::{Face, RADIUS_LG, TEXT_META, TEXT_TITLE, Theme, icon},
};
use api::{
    AccountId,
    accounts::{self, Account, AccountStatus, CheckParams, Named, RenameParams, Threads},
    providers::Provider,
};
use egui::{Rect, Vec2, pos2, vec2};

const NAME: Text = Text("Account name", "Nom du compte");
const CHECK: Text = Text("Check connection", "Vérifier la connexion");
const FIRST: Text = Text("Show its limits first", "Afficher ses limites en premier");
pub const REVEAL: Text = Text("Reveal email", "Afficher le mail");
const LINKED: Text = Text("CLI linked", "CLI liée");
const OWN: Text = Text("Your command-line login", "Votre connexion en ligne de commande");
const OURS: Text = Text("Boite account", "Compte Boite");
const OPTIONS: Text = Text("Account options for {}", "Options du compte {}");
const LEAVE: Text = Text("Remove {}?", "Supprimer {}\u{a0}?");
const KEEP: Text = Text("Keep", "Garder");
const SIGNED_OUT: Text = Text(
    "This signs the account out of Boite and deletes its files.",
    "Cela déconnecte le compte de Boite et supprime ses fichiers.",
);
const LET_GO: Text = Text(
    "Boite stops using this login. It stays signed in on your computer.",
    "Boite cesse d'utiliser ce login. Il reste connecté sur votre ordinateur.",
);
const ONE_USES: Text = Text(
    "1 conversation still uses this account. Pick another account to continue it.",
    "1 conversation utilise encore ce compte. Choisissez un autre compte pour la poursuivre.",
);
const SOME_USE: Text = Text(
    "{} conversations still use this account. Pick another account in each conversation to continue.",
    "{} conversations utilisent encore ce compte. Choisissez un autre compte dans chaque conversation pour la poursuivre.",
);
const LINE: f32 = 60.0;
const FACE: f32 = 40.0;

const fn status(status: AccountStatus) -> Text {
    match status {
        AccountStatus::Unknown => Text("unknown", "inconnu"),
        AccountStatus::Ok => CONNECTED,
        AccountStatus::Unauthenticated => Text("not signed in", "non connecté"),
        AccountStatus::Error => Text("error", "erreur"),
    }
}

/// What a person asked from the menu of an account.
enum Wish {
    Rename,
    Check,
    SignIn,
    First,
    Remove,
}

pub fn show(form: &mut Form, hand: &mut Hand, agent: &Provider, account: &Account) {
    let account_id = account.id;
    form.part(account_id, true, |form| {
        if hand.renames == Some(account_id) {
            rename(form, &mut hand.renames, account);
        } else if let Some(wish) = line(form, hand, agent, account) {
            grant(form, hand, (agent, account), wish);
        }
        if let Some((_, count)) = hand.removes.filter(|(account, _)| *account == account_id) {
            remove(form, hand, account, count);
        }
    });
}

fn grant(form: &mut Form, hand: &mut Hand, (agent, account): (&Provider, &Account), wish: Wish) {
    let account_id = account.id;
    match wish {
        Wish::Rename => {
            hand.renames = Some(account_id);
            begin_rename(form);
        }
        Wish::Check => form.orders.push(Order::tell::<accounts::Check>(CheckParams { account_id, refresh: true })),
        Wish::SignIn => form.orders.extend(signing::enter(hand, agent, account)),
        Wish::First => form.orders.push(Order::Set("quotaOrder", super::order(form.view.store, account))),
        Wish::Remove => {
            let count = Mark::next();
            hand.removes = Some((account_id, count));
            form.orders.push(Order::learn_to::<Threads>(count, Named { account_id }));
        }
    }
}

/// Whether it is the command line that the person has for their work.
pub fn is_work(agent: &Provider, account: &Account) -> bool {
    agent.id == "antigravity" && account.isolation_dir.is_none()
}

fn line(form: &mut Form, hand: &mut Hand, agent: &Provider, account: &Account) -> Option<Wish> {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let is_work = is_work(agent, account);
    let is_personal = agent.id == "antigravity" && !is_work && account.label == agent.name;
    let name = if is_personal { words.say(PERSONAL) } else { words.account(&account.label) };
    let rect = form.more(LINE);
    let face = Rect::from_center_size(rect.left_center() + vec2(FACE / 2.0, 0.0), Vec2::splat(FACE));
    let mark = match () {
        () if is_work => icon::BUILDING,
        () if account.isolation_dir.is_none() => icon::TERMINAL,
        () => icon::PERSON,
    };
    form.ui.painter().rect_filled(face, RADIUS_LG, if is_work { theme.accent_soft } else { theme.surface_3 });
    let mark = set.icon(mark, 20.0, theme.foreground);
    form.ui.painter().galley(face.center() - mark.size() / 2.0, mark, theme.foreground);

    let mut right = rect.right();
    let wish = options(form, (agent, account, name), pos2(right - 14.0, rect.center().y), hand);
    right -= 40.0;
    let may = can_sign_in(hand, agent, account);
    let mut asks = false;
    if account.status == AccountStatus::Ok {
        let said = words.say(if is_work { LINKED } else { CONNECTED });
        form.end_words(&mut right, rect.center().y, (Some(icon::CHECK), said), theme.success);
    } else if may {
        asks = form.end(&mut right, rect.center().y, (None, words.say(super::SIGN_IN)), Look::Outline).clicked();
    } else {
        form.end_words(&mut right, rect.center().y, (None, words.say(status(account.status))), theme.muted);
    }

    let left = rect.left() + FACE + 12.0;
    let title = set.line(name, Theme::text(Face::Title, TEXT_TITLE, theme.foreground), right - left);
    form.read(pos2(left, rect.center().y - title.size().y), title, theme.foreground);
    let below = pos2(left, rect.center().y + 1.0);
    if let Some(identity) = &account.identity {
        private(form, hand, account.id, (below, right - left), identity);
    } else {
        let said = match () {
            () if account.isolation_dir.is_none() => OWN,
            () if agent.id == "antigravity" && !is_personal => PERSONAL,
            () => OURS,
        };
        let said = set.line(words.say(said), Theme::text(Face::Text, TEXT_META, theme.muted), right - left);
        form.read(below, said, theme.muted);
    }
    asks.then_some(Wish::SignIn).or(wish)
}

fn can_sign_in(hand: &Hand, agent: &Provider, account: &Account) -> bool {
    let own = account.isolation_dir.is_none();
    let has_way = agent.login != Default::default() && (!own || setup::takes_terminal(agent));
    agent.enabled && agent.available && (is_work(agent, account) || has_way) && !hand.terminals.contains(&account.id)
}

/// Who it is signed in as, which a person beside the screen has no need to read: it shows once it is pressed.
fn private(form: &mut Form, hand: &mut Hand, account: AccountId, (at, wide): (egui::Pos2, f32), identity: &str) {
    let (set, theme) = (form.view.set, form.view.set.theme);
    let shown = hand.reveals.contains(&account);
    let text = if shown { identity.into() } else { masked(identity) };
    let said = set.line(text, Theme::text(Face::Text, TEXT_META, theme.muted), wide);
    let place = Rect::from_min_size(at, said.size());
    let name = set.words.say(REVEAL);
    let id = form.ui.scope_id().with("identity");
    let pressed =
        press(form.ui, id, place, if shown { identity } else { name }, Look::Drawn, theme).on_hover_text(name);
    form.ui.painter().galley(at, said, theme.muted);
    if pressed.clicked() && !hand.reveals.remove(&account) {
        hand.reveals.insert(account);
    }
}

/// An address without what tells whose it is.
pub fn masked(identity: &str) -> String {
    let hide = |letter: char| if letter.is_alphanumeric() { '\u{2022}' } else { letter };
    identity.char_indices().map(|(at, letter)| if at == 0 { letter } else { hide(letter) }).collect()
}

fn options(
    form: &mut Form,
    (agent, account, name): (&Provider, &Account, &str),
    center: egui::Pos2,
    hand: &Hand,
) -> Option<Wish> {
    let (set, words) = (form.view.set, form.view.set.words);
    let called = words.fill(OPTIONS, name);
    let id = form.ui.scope_id().with("options");
    let place = Rect::from_center_size(center, Vec2::splat(32.0));
    let pressed = press(form.ui, id, place, &called, Look::Bare, set.theme);
    let mark = set.icon(icon::MORE, 18.0, set.theme.muted);
    form.ui.painter().galley(center - mark.size() / 2.0, mark, set.theme.muted);
    let mut wish = None;
    let again = account.status == AccountStatus::Ok && can_sign_in(hand, agent, account);
    let many = form.view.store.accounts.len() > 1;
    menu::under(&pressed, |ui| {
        let mut offer = |sign, text, wanted| {
            if menu::item(ui, set, sign, words.say(text)) {
                wish = Some(wanted);
            }
        };
        if again && is_work(agent, account) {
            offer(icon::TERMINAL, super::methods::SHELL, Wish::SignIn);
        } else if again {
            offer(icon::REFRESH, SIGN_IN_AGAIN, Wish::SignIn);
        }
        offer(icon::PENCIL, RENAME, Wish::Rename);
        if agent.enabled {
            offer(icon::REFRESH, CHECK, Wish::Check);
        }
        if many {
            offer(icon::GAUGE, FIRST, Wish::First);
        }
        offer(icon::TRASH, REMOVE, Wish::Remove);
    });
    pressed.on_hover_text(called);
    wish
}

/// The person writes in the field at once, and finds nothing there of what they gave up before.
pub fn begin_rename(form: &mut Form) {
    let name = form.view.set.words.say(NAME);
    form.forget(name);
    form.take(name);
}

/// Its name as a field, until the core has the new one or the person gives up.
pub fn rename(form: &mut Form, renames: &mut Option<AccountId>, account: &Account) {
    let words = form.view.set.words;
    let (name, now, account_id) = (words.say(NAME), words.account(&account.label), account.id);
    let rect = form.more(LINE);
    let (mut right, middle) = (rect.right(), rect.center().y);
    let saves = form.end(&mut right, middle, (None, words.say(SAVE)), Look::Outline).clicked();
    let leaves = form.end(&mut right, middle, (None, words.say(CANCEL)), Look::Bare).clicked();
    let place = Rect::from_center_size(rect.center(), vec2(0.0, 36.0)).with_min_x(rect.left()).with_max_x(right - 8.0);
    match form.sends_at(place, name, now, Field { hint: name, ..Field::default() }, saves) {
        Sent::Goes(label) if !label.is_empty() => {
            let mark = form.entrust(name);
            let params = RenameParams { account_id, label };
            form.orders.push(Order::hands::<accounts::Rename>(mark, params, |_| News::Done));
        }
        Sent::Same | Sent::Taken => *renames = None,
        Sent::Goes(_) | Sent::Nothing => {}
    }
    if leaves || form.ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        form.forget(name);
        *renames = None;
    }
}

/// What it takes to let go of an account. It is only offered once the core said who still uses it.
fn remove(form: &mut Form, hand: &mut Hand, account: &Account, count: Mark) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let count = form.view.store.facts.to::<Threads>(count);
    let uses = match count.map(|count| count.map(|count| count.count)) {
        None | Some(Err(_) | Ok(0)) => String::new(),
        Some(Ok(1)) => format!("{} ", words.say(ONE_USES)),
        Some(Ok(some)) => format!("{} ", words.fill(SOME_USE, some)),
    };
    let body = words.say(if account.isolation_dir.is_none() { LET_GO } else { SIGNED_OUT });
    let name = words.fill(LEAVE, words.account(&account.label));
    let rect = form.told(&name, "", &format!("{uses}{body}"), 230.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    if matches!(count, Some(Ok(_)))
        && form.end(&mut right, middle, (Some(icon::TRASH), words.say(REMOVE)), Look::Outline).clicked()
    {
        form.orders.push(Order::tell::<accounts::Remove>(Named { account_id: account.id }));
        hand.removes = None;
    }
    if count.is_none() {
        spinner(form.ui, pos2(right - 16.0, middle), 6.0, theme.accent_text);
        right -= 36.0;
    }
    let keeps = form.end(&mut right, middle, (None, words.say(KEEP)), Look::Bare);
    // Escape keeps the account, and leaves the settings only after that.
    asks(form.ui.ctx());
    if form.ui.memory(|memory| memory.focused().is_none()) {
        keeps.request_focus();
    }
    late::closes(form.ui.ctx());
    if keeps.clicked() || form.ui.input(|input| input.key_pressed(egui::Key::Escape)) {
        hand.removes = None;
    }
    if let Some(Err(reason)) = count {
        form.note(reason, theme.danger);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn an_address_tells_nobody_whose_it_is() {
        assert_eq!(
            super::masked("anne@example.org"),
            "a\u{2022}\u{2022}\u{2022}@\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}\u{2022}.\u{2022}\u{2022}\u{2022}"
        );
    }
}
