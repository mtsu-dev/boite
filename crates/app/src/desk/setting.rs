//! The two settings that ask something of the system: closing without leaving, and starting when the person signs in.

use crate::{app::Order, form::Form, pages::table::value, texts::Text};

const HIDES: Text = Text(
    "Closing the window hides Boite in the notification area; turns keep running",
    "Fermer la fenêtre range Boite dans la zone de notification ; les tours continuent",
);
const NO_TRAY: Text = Text(
    "This desktop has no notification area, so closing the window quits Boite",
    "Ce bureau n'a pas de zone de notification, donc fermer la fenêtre quitte Boite",
);
const WAITS: Text = Text(
    "Boite waits in the notification area, ready to run agents",
    "Boite attend dans la zone de notification, prêt à faire tourner des agents",
);
const OPENS: Text = Text("The window opens when you sign in", "La fenêtre s'ouvre à l'ouverture de session");

fn line(form: &mut Form, name: &str, key: &'static str, about: Text) {
    let on = value(&form.view, key).as_bool().unwrap_or_default();
    if form.switch(name, form.view.set.words.say(about), on) {
        form.orders.push(Order::Set(key, (!on).into()));
    }
}

pub fn stays(form: &mut Form, name: &str) {
    let about = if form.view.store.tray { HIDES } else { NO_TRAY };
    line(form, name, "window.stays", about);
}

pub fn login(form: &mut Form, name: &str) {
    let about = if form.view.store.tray { WAITS } else { OPENS };
    line(form, name, "window.login", about);
}
