//! A sign-in that runs, or that failed: what it says, the page it is done on, what it asks for, and its terminal.

use super::{Hand, setup};
use crate::{
    app::Order,
    ask::Ask,
    form::{Field, Form, Sent},
    sheet::Look,
    store::News,
    terminal,
    texts::{CANCEL, CLOSE, SEND, SIGN_IN_PAGE, Text},
};
use api::{
    accounts::{self, Account, InputParams, Login, LoginState, Named},
    providers::{Provider, SignInKind, SignsIn},
    terminals::{Close, TerminalId, TerminalParams},
};

const STARTING: Text = Text("Starting the sign-in", "Démarrage de la connexion");
const FINISH: Text = Text(
    "Finish in your browser. This row turns ready on its own.",
    "Terminez dans votre navigateur. Cette ligne passera prête toute seule.",
);
const CODE: Text = Text("Code or address the page ends on", "Code ou adresse sur laquelle la page se termine");
const PASTE: Text =
    Text("Paste the code the page gives you, if it gives one", "Collez le code donné par la page, si elle en donne un");
const ADDRESS: Text = Text(
    "On another device? Paste the localhost address the page ends on",
    "Sur un autre appareil\u{a0}? Collez l'adresse localhost sur laquelle la page se termine",
);
const WRITE: Text = Text(
    "Enter this code on the sign-in page. Boite waits for you to finish.",
    "Saisissez ce code sur la page de connexion. Boite attend la fin de la connexion.",
);
pub const IN_SHELL: Text = Text(
    "Answer its questions in the terminal, then close it once you are signed in.",
    "Répondez à ses questions dans le terminal, puis fermez-le une fois connecté.",
);
pub const IN_PI: Text = Text(
    "Type /login in pi, choose your sign-in method, then close the terminal once you are signed in.",
    "Tapez /login dans pi, choisissez votre mode de connexion, puis fermez le terminal une fois connecté.",
);
const IN_WORK: Text = Text(
    "Choose Gemini Enterprise in the terminal, then sign in with your work account in the browser.",
    "Choisissez Gemini Enterprise dans le terminal, puis connectez-vous avec votre compte pro dans le navigateur.",
);
const LEAVE: Text = Text("Close the terminal", "Fermer le terminal");
/// A menu of a dozen lines fits in it.
const SCREEN: f32 = 280.0;

/// Begins the sign-in of an account: in a terminal when its agent has a menu for that.
pub fn enter(hand: &mut Hand, agent: &Provider, account: &Account) -> Option<Order> {
    let params = begin(hand, agent, account)?;
    Some(Order::tell::<accounts::SignIn>(params))
}

/// The same for an account that was made for it, which goes away again when the sign-in cannot start.
pub fn enter_new(hand: &mut Hand, agent: &Provider, account: &Account) -> Option<Order> {
    let params = begin(hand, agent, account)?;
    let account_id = account.id;
    Some(Order::Ask(Ask::of::<accounts::SignIn>(params, move |answer| {
        answer.map_or_else(|problem| News::NotJoined(account_id, problem.message), |_| News::Done)
    })))
}

fn begin(hand: &mut Hand, agent: &Provider, account: &Account) -> Option<Named> {
    let account_id = account.id;
    hand.closed.remove(&account_id);
    if setup::takes_terminal(agent) || super::account::is_work(agent, account) {
        hand.terminals.insert(account_id);
        return None;
    }
    Some(Named { account_id })
}

/// All that runs for an agent, whether its line is open or not.
pub fn show(form: &mut Form, hand: &mut Hand, agent: &Provider) {
    let store = form.view.store;
    for account in setup::own(store, agent) {
        if hand.terminals.contains(&account.id) {
            form.part(("terminal", account.id), true, |form| shell(form, hand, agent, account));
        }
    }
    let logins = setup::own(store, agent)
        .filter_map(|account| store.logins.iter().find(|login| login.account_id == account.id))
        .filter(|login| login.state != LoginState::Done && !hand.closed.contains(&login.account_id));
    if let Some(login) = logins.min_by_key(|login| login.state != LoginState::Running) {
        form.part(("login", login.account_id), true, |form| match login.state {
            LoginState::Running => running(form, agent, login),
            _ => failed(form, hand, login),
        });
    }
}

fn shell(form: &mut Form, hand: &mut Hand, agent: &Provider, account: &Account) {
    let (words, muted) = (form.view.set.words, form.view.set.theme.muted);
    form.remark(
        words.say(match &*agent.protocol {
            _ if super::account::is_work(agent, account) => IN_WORK,
            "pi" => IN_PI,
            _ => IN_SHELL,
        }),
        muted,
    );
    let place = form.more(SCREEN);
    if !terminal::sign_in(form.ui, &form.view, account.id, place, form.orders) {
        hand.terminals.remove(&account.id);
    }
    let rect = form.more(48.0);
    let mut right = rect.right();
    if form.end(&mut right, rect.center().y, (None, words.say(LEAVE)), Look::Outline).clicked() {
        form.orders.push(Order::tell::<Close>(TerminalParams { id: TerminalId::SignIn(account.id) }));
    }
}

fn running(form: &mut Form, agent: &Provider, login: &Login) {
    let (words, muted, account_id) = (form.view.set.words, form.view.set.theme.muted, login.account_id);
    let last = login.output.trim().lines().rev().take(3).collect::<Vec<_>>();
    let said = last.into_iter().rev().collect::<Vec<_>>().join("\n");
    form.remark(if said.is_empty() { words.say(STARTING) } else { &said }, muted);
    let SignsIn::By { kind } = agent.login else { return };
    if kind == SignInKind::Device {
        form.remark(words.say(WRITE), muted);
    } else {
        let hint = words.say(if kind == SignInKind::Acp { ADDRESS } else { PASTE });
        let place = form.more(48.0);
        let field = Field { hint, secret: true, ..Field::default() };
        let mut right = place.right();
        let sends = form.end(&mut right, place.center().y, (None, words.say(SEND)), Look::Outline).clicked();
        let place = place.shrink2(egui::vec2(0.0, 6.0)).with_max_x(right - 4.0);
        if let Sent::Goes(text) = form.sends_at(place, words.say(CODE), "", field, sends) {
            let (mark, params) = (form.entrust(words.say(CODE)), InputParams { account_id, text });
            form.orders.push(Order::hands::<accounts::SignInInput>(mark, params, |_| News::Done));
        }
    }
    let rect = form.more(48.0);
    let mut right = rect.right();
    if let Some(url) = &login.url {
        let page = form.end(&mut right, rect.center().y, (None, words.say(SIGN_IN_PAGE)), Look::Primary);
        if page.on_hover_text(words.say(FINISH)).clicked() {
            form.orders.push(Order::Visit(url.clone()));
        }
    } else {
        right -= 24.0;
        crate::sheet::spinner(form.ui, egui::pos2(right, rect.center().y), 6.0, form.view.set.theme.accent_text);
        right -= 16.0;
    }
    if form.end(&mut right, rect.center().y, (None, words.say(CANCEL)), Look::Bare).clicked() {
        form.forget(words.say(CODE));
        form.orders.push(Order::tell::<accounts::CancelSignIn>(Named { account_id }));
    }
}

fn failed(form: &mut Form, hand: &mut Hand, login: &Login) {
    let (words, danger) = (form.view.set.words, form.view.set.theme.danger);
    // A code is of one sign-in only.
    form.forget(words.say(CODE));
    form.remark(&words.kept(login.output.trim()), danger);
    let rect = form.more(44.0);
    let mut right = rect.right();
    if form.end(&mut right, rect.center().y, (None, words.say(CLOSE)), Look::Bare).clicked() {
        hand.closed.insert(login.account_id);
    }
}
