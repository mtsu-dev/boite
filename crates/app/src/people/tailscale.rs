//! How the links between people travel, and how good the agents that write to them have to be.

use crate::{
    app::Order,
    form::{Field, Form},
    pages::policy,
    sheet::Look,
    store::News,
    texts::{CLEAR, SETTINGS, Text},
    theme::icon,
};
use api::{
    contacts::{Configure, KeyParams, Reachable, Settings, SettingsParams, State, TailscaleKey},
    policy::Rule,
};

const TAILSCALE: Text = Text("Tailscale", "Tailscale");
const TIP: Text = Text(
    "Tailscale carries the link between owners, each on their own tailnet. With an API key, invitations share this machine themselves and the policy is read.",
    "Tailscale porte le lien entre propriétaires, chacun sur son propre tailnet. Avec une clé d'API, les invitations partagent cette machine elles-mêmes et la politique est lue.",
);
const CONFIGURE: Text = Text("Configure", "Configurer");
const NO_TAILNET: Text = Text("Not on a tailnet", "Pas sur un tailnet");
const KEY: Text = Text("API key", "Clé d'API");
const STORED: Text = Text("Stored", "Enregistrée");
const MISSING: Text = Text("None", "Aucune");
const KEY_TIP: Text = Text(
    "Kept by the core and never shown again. It creates and accepts machine shares and reads the policy.",
    "Gardée par le cœur et jamais réaffichée. Elle crée et accepte les partages de machine et lit la politique.",
);
const POLICY: Text = Text("Policy", "Politique");
const POLICY_IS: Text = Text("Policy: {}", "Politique\u{a0}: {}");
const COPY_LINES: Text = Text("Copy the lines", "Copier les lignes");
pub const CONSOLE: Text = Text("Tailscale admin console", "Console d'administration Tailscale");
const TIER: Text = Text("Weakest model allowed", "Modèle le plus faible autorisé");
const TIER_TIP: Text = Text(
    "An agent on a weaker model cannot write to a contact or ask one, and a contact's letter from one is refused. Frontier: Opus, Fable, GPT-6 class. Mid: Sonnet, high Flash. Small: Haiku, Lite, open models. An unknown model counts as mid.",
    "Un agent sur un modèle plus faible ne peut ni écrire à un contact ni lui demander de l'aide, et la lettre d'un contact écrite par un tel modèle est refusée. Frontière\u{a0}: classe Opus, Fable, GPT-6. Moyen\u{a0}: Sonnet, Flash élevé. Petit\u{a0}: Haiku, Lite, modèles ouverts. Un modèle inconnu compte comme moyen.",
);
const TIERS: [(u8, Text); 3] =
    [(1, Text("Frontier", "Frontière")), (2, Text("Mid", "Moyen")), (3, Text("Small", "Petit"))];
const RULES: &str = "https://login.tailscale.com/admin/acls/file";
/// What a key begins with, which is said in no language.
const KEY_HINT: &str = "tskey-api-";

/// Whether others on the tailnet reach more than Boite here, and what to do about it.
fn stands(state: &State) -> (Text, Text) {
    let tailscale = &state.tailscale;
    match tailscale.policy {
        Reachable::Restricted => (
            Text("Restricted", "Restreinte"),
            Text(
                "Shared users reach only Boite's port on this machine.",
                "Les utilisateurs partagés n'atteignent que le port de Boite sur cette machine.",
            ),
        ),
        Reachable::Open => (
            Text("Open", "Ouverte"),
            Text(
                "A shared user may reach other ports of this machine. Add these lines to the tailnet policy.",
                "Un utilisateur partagé peut atteindre d'autres ports de cette machine. Ajoutez ces lignes à la politique du tailnet.",
            ),
        ),
        Reachable::Unknown => {
            let why = if tailscale.api_key {
                Text(
                    "The stored key could not read the policy. Check in the admin console that the key is valid and may read the policy file, or that this machine is on the tailnet.",
                    "La clé enregistrée n'a pas pu lire la politique. Vérifiez dans la console d'administration que la clé est valide et peut lire le fichier de politique, ou que cette machine est bien sur le tailnet.",
                )
            } else {
                Text(
                    "No API key yet: store one above and Boite reads the policy with it.",
                    "Pas encore de clé d'API\u{a0}: enregistrez-en une ci-dessus et Boite lira la politique avec.",
                )
            };
            (Text("Unknown", "Inconnue"), why)
        }
    }
}

pub fn show(form: &mut Form, state: &State) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let (is, why) = stands(state);
    form.card(words.say(SETTINGS), |form| {
        form.about(words.say(TIP));
        let name = state.tailscale.fqdn.as_deref().unwrap_or(words.say(NO_TAILNET));
        form.outcome(words.say(TAILSCALE), name, (&words.fill(POLICY_IS, words.say(is)), theme.muted));
        if form.unfold(words.say(CONFIGURE)) {
            key(form, state);
            if form.button(words.say(POLICY), words.say(why), words.say(CONSOLE), Look::Bare) {
                form.ui.ctx().open_url(egui::OpenUrl::new_tab(RULES));
            }
            if let Some(fix) = state.tailscale.policy_fix.as_ref().filter(|_| state.tailscale.policy == Reachable::Open)
            {
                form.remark(fix, theme.foreground);
                form.sign(icon::COPY);
                if form.button("", "", words.say(COPY_LINES), Look::Outline) {
                    form.orders.push(Order::Copy(fix.clone()));
                }
            }
            form.about(words.say(TIER_TIP));
            let all = TIERS.map(|(tier, name)| (tier, words.say(name).to_string()));
            if let Some(min_tier) = form.pick(words.say(TIER), "", &all, state.settings.min_tier) {
                form.orders.push(Order::tell::<Configure>(SettingsParams { settings: Settings { min_tier } }));
            }
        } else if state.tailscale.policy == Reachable::Unknown {
            form.remark(words.say(why), theme.subtle);
        }
    });
}

/// The key of the tailnet, which is never shown again.
fn key(form: &mut Form, state: &State) {
    let words = form.view.set.words;
    let has = state.tailscale.api_key;
    let locked = policy::lock(&form.view, &[Rule::NetworkContacts]);
    form.lock(locked.clone());
    form.part("key", locked.is_none(), |form| {
        form.about(words.say(KEY_TIP));
        let look = Field { hint: KEY_HINT, secret: true, ..Field::default() };
        let stored = words.say(if has { STORED } else { MISSING });
        if let Some(key) = form.sends(words.say(KEY), stored, "", look, words.say(crate::texts::SAVE)) {
            let mark = form.entrust(words.say(KEY));
            form.orders.push(Order::hands::<TailscaleKey>(mark, KeyParams { key: Some(key) }, |_| News::Done));
        }
        if has && form.sure(words.say(CLEAR), words.say(CLEAR)) {
            form.orders.push(Order::tell::<TailscaleKey>(KeyParams { key: None }));
        }
    });
}
