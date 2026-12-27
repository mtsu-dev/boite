//! What the core says of itself and of the machine it is on.

use super::others::learned;
use crate::{
    app::Order,
    form::Form,
    sheet::Look,
    texts::{COPY, Text},
};
use api::resources;

pub const CORE: Text = Text("Core", "Cœur");
pub const VERSION: Text = Text("Version", "Version");
const SYSTEM: Text = Text("OS", "Système");
pub const NAME: Text = Text("Machine name", "Nom de la machine");
const PROTOCOL: Text = Text("Protocol", "Protocole");
const END: Text = Text("Endpoint", "Point de connexion");
const FOLDER: Text = Text("Data directory", "Répertoire de données");

pub fn show(form: &mut Form) {
    let words = form.view.set.words;
    if let Some(core) = &form.view.store.info {
        form.card(words.say(CORE), |form| {
            form.fact(words.say(VERSION), &core.version);
            form.fact(words.say(PROTOCOL), &core.protocol_version.to_string());
            form.fact("PID", &core.pid.to_string());
            form.fact(words.say(END), &format!("{}:{}", core.endpoint.host, core.endpoint.port));
            if form.button(words.say(FOLDER), &core.data_dir, words.say(COPY), Look::Bare) {
                form.orders.push(Order::Copy(core.data_dir.clone()));
            }
        });
    }
    learned::<resources::Machine>(form, SYSTEM, |form, machine| {
        form.fact(words.say(SYSTEM), machine.os_label.as_ref().unwrap_or(&machine.os));
        form.fact(words.say(NAME), &machine.hostname);
    });
}
