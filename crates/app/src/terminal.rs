//! The terminal of the window: the shells beside a conversation, in a drawer under it, and the one where an account
//! signs in. A shell belongs to the core, and goes on without the window.

mod colours;
mod deck;
mod drawer;
mod glyphs;
mod keys;
mod lines;
mod lists;
mod live;
mod marks;
mod pointer;
mod shell;
mod tabs;
mod view;

pub use deck::Decks;
pub use drawer::{Drawer, Wish};
pub use shell::Shells;
pub use view::{catch, held};

use crate::{
    app::{Order, View},
    texts::Text,
    theme::{RADIUS_MD, Theme},
};
use api::{AccountId, terminals::TerminalId};
use egui::{Rect, StrokeKind, Ui};

/// The shell where an account signs in with the menu of its own agent, in this place. It opens when it is first drawn,
/// and has the keyboard. Says whether it still runs: once it does not, the sign-in is over.
#[allow(dead_code, reason = "the page of the accounts, which comes from another branch, calls it")]
pub fn sign_in(ui: &mut Ui, view: &View, account: AccountId, place: Rect, orders: &mut Vec<Order>) -> bool {
    let (id, theme) = (TerminalId::SignIn(account), view.set.theme);
    let begins = view.store.shells.get(id).is_none();
    ui.painter().rect(place, RADIUS_MD, colours::ground(theme), Theme::hairline(theme.border), StrokeKind::Inside);
    let name = view.set.words.say(Text("Sign in", "Se connecter"));
    let runs = view::show(ui, view, id, name, place.shrink(1.0), orders);
    if begins {
        view::focus(ui.ctx(), id);
    }
    if !runs {
        view.store.shells.forget(id);
    }
    runs
}
