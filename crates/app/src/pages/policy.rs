//! What the administrator of the machine decided for everyone on it: the lock beside a setting that is theirs, the card
//! that lists all of it, and what is wrong with their file.

use crate::{
    app::View,
    form::{Form, TEXT_HEAD},
    store::Store,
    texts::{DETAILS, Text},
    theme::{Face, TEXT_META, Theme, icon},
    words::Words,
};
use api::policy::{Fault, Get, Policy, Rule};
use egui::{Rect, pos2, vec2};
use serde_json::Value;

pub const MANAGED: Text = Text("Managed by your organization", "Géré par votre organisation");
const LOCKED: Text = Text(
    "Managed by your organization. The key {} in {} sets this, and only an administrator can change it.",
    "Géré par votre organisation. La clé {} de {} fixe ce réglage, seul un administrateur peut la changer.",
);
const ABOUT: Text = Text(
    "An administrator put a policy on this machine. Each setting listed here is locked to the value shown. Everything else stays yours.",
    "Un administrateur a posé une politique sur cette machine. Chaque réglage listé ici est verrouillé sur la valeur affichée. Tout le reste reste à vous.",
);
const FILE: Text = Text("Policy file", "Fichier de politique");
const ONE: Text = Text("1 locked", "1 verrouillé");
const MANY: Text = Text("{} locked", "{} verrouillés");
const NOTHING: Text = Text("The file locks nothing.", "Le fichier ne verrouille rien.");
const CLOSED: Text = Text(
    "The file cannot be read, so every setting it can lock takes its strictest value until it is fixed.",
    "Le fichier est illisible\u{a0}: chaque réglage qu'il peut verrouiller prend sa valeur la plus stricte jusqu'à sa correction.",
);
const CLOSED_TITLE: Text =
    Text("Your organization's policy cannot be read", "La politique de votre organisation est illisible");
const ONE_FAULT: Text =
    Text("Your organization's policy has a problem", "La politique de votre organisation a un problème");
const FAULTS: Text =
    Text("Your organization's policy has {} problems", "La politique de votre organisation a {} problèmes");
const FAULTS_ABOUT: Text = Text(
    "Boite applies every valid key and keeps the strictest value for the others. Send the details to your administrator.",
    "Boite applique chaque clé valide et garde la valeur la plus stricte pour les autres. Envoyez le détail à votre administrateur.",
);
const EXPECTED: Text = Text("expected {}", "attendu {}");

/// A key and its value take this much, and the name of a family this much.
const ROW: f32 = 34.0;
const HEAD: f32 = 32.0;
/// How many of the problems are said.
const SAID: usize = 20;

/// The settings of the table that a rule may hold.
const HELD: [(&str, Rule); 6] = [
    ("autoInstallUpdates", Rule::UpdatesApp),
    ("autoUpdateHarnesses", Rule::UpdatesAgents),
    ("listenOnLan", Rule::NetworkLan),
    ("groupThreads", Rule::NetworkGroups),
    ("groupBots", Rule::NetworkGroups),
    ("groupBuilds", Rule::NetworkGroups),
];

/// The rules by family, in the order in which they are listed.
#[rustfmt::skip]
const FAMILIES: [(Text, &[(Rule, Text)]); 5] = [
    (Text("Privacy", "Confidentialité"), &[
        (Rule::Analytics, Text("Usage analytics", "Statistiques d'usage")),
        (Rule::IssueReports, Text("Issue reports", "Signalements de bug")),
        (Rule::Dictation, Text("Dictation", "Dictée")),
        (Rule::PreviewsRemoteResources, Text("Remote resources in previews", "Ressources distantes dans les aperçus")),
        (Rule::ModelPrices, Text("Model price updates", "Mise à jour des prix des modèles")),
    ]),
    (Text("Updates", "Mises à jour"), &[
        (Rule::UpdatesApp, Text("App updates", "Mises à jour de l'app")),
        (Rule::UpdatesServer, Text("Server updates", "Mises à jour du serveur")),
        (Rule::UpdatesAgents, Text("Agent updates", "Mises à jour des agents")),
    ]),
    (Text("Providers", "Fournisseurs"), &[
        (Rule::ProvidersAllow, Text("Allowed providers", "Fournisseurs autorisés")),
        (Rule::ProvidersDeny, Text("Blocked providers", "Fournisseurs bloqués")),
        (Rule::Gateway, Text("Subscription gateway", "Passerelle d'abonnement")),
        (Rule::GatewayAllowedBaseUrls, Text("Allowed gateway addresses", "Adresses de passerelle autorisées")),
        (Rule::QuotaReads, Text("Quota reads", "Lecture des quotas")),
    ]),
    (Text("Tools", "Outils"), &[
        (Rule::PluginsInstall, Text("Plugin installs", "Installation d'extensions")),
        (Rule::PluginsRecommended, Text("Recommended plugin checks", "Vérification des extensions recommandées")),
        (Rule::Mcp, Text("Boite-managed MCP servers", "Serveurs MCP gérés par Boite")),
        (Rule::AgentBrowser, Text("Agent browser", "Navigateur des agents")),
        (Rule::AgentBrowserSearchUrl, Text("Address bar search", "Recherche de la barre d'adresse")),
        (Rule::AgentDesktop, Text("Agent desktop", "Bureau des agents")),
        (Rule::PullRequests, Text("Pull requests", "Pull requests")),
        (Rule::MailTriggers, Text("Mail triggers", "Déclencheurs Mail")),
        (Rule::MochiRemoteAccess, Text("Remote access to mochis", "Accès à distance aux mochis")),
    ]),
    (Text("Network", "Réseau"), &[
        (Rule::NetworkLan, Text("Local network access", "Accès au réseau local")),
        (Rule::NetworkTailscaleServe, Text("Tailscale HTTPS", "HTTPS Tailscale")),
        (Rule::NetworkGroups, Text("Groups", "Groupes")),
        (Rule::NetworkContacts, Text("Contacts", "Contacts")),
        (Rule::NetworkPush, Text("Push notifications", "Notifications push")),
    ]),
];

fn policy(store: &Store) -> Option<&Policy> {
    store.facts.known::<Get>().filter(|policy| policy.present)
}

/// What the file has for a rule. A family that is written as what it allows is on.
fn value(policy: &Policy, rule: Rule) -> &Value {
    let mut parts = rule.name().split('.');
    let top = parts.next().and_then(|top| policy.values.get(top)).unwrap_or(&Value::Null);
    parts.try_fold(top, |at, part| at.get(part)).unwrap_or(&Value::Null)
}

/// Why a person cannot change what the first of these rules that is there holds.
pub fn lock(view: &View, rules: &[Rule]) -> Option<String> {
    let policy = policy(view.store)?;
    let rule = rules.iter().find(|rule| policy.locked.contains(rule))?;
    Some(view.set.words.say(LOCKED).replacen("{}", rule.name(), 1).replacen("{}", &policy.file, 1))
}

/// Whether a machine keeps this for itself, whatever a person sets.
#[cfg(target_os = "android")]
pub fn is_held(store: &Store, rule: Rule) -> bool {
    policy(store).is_some_and(|policy| policy.locked.contains(&rule))
}

pub fn is_locked(view: &View, rule: Rule) -> bool {
    lock(view, &[rule]).is_some()
}

/// The same for a setting of the table.
pub fn holds(view: &View, key: &str) -> Option<String> {
    let (_, rule) = HELD.iter().find(|(held, _)| *held == key)?;
    lock(view, &[*rule])
}

/// Whether a rule is there and says no.
pub fn forbids(store: &Store, rule: Rule) -> bool {
    let is_no = |value: &Value| matches!(value, Value::Bool(false)) || value == "off";
    policy(store).is_some_and(|policy| policy.locked.contains(&rule) && is_no(value(policy, rule)))
}

/// Why the gateway at this address may not be used.
pub fn gate(view: &View, address: &str) -> Option<String> {
    if forbids(view.store, Rule::Gateway) {
        return lock(view, &[Rule::Gateway]);
    }
    let allowed = value(policy(view.store)?, Rule::GatewayAllowedBaseUrls).as_array()?;
    let address = address.trim_end_matches('/');
    let is_in =
        |allowed: &str| address.strip_prefix(allowed).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'));
    let may = allowed.iter().filter_map(Value::as_str).any(is_in);
    if may { None } else { lock(view, &[Rule::GatewayAllowedBaseUrls]) }
}

/// A value as a person reads it, and whether it is a no.
fn said(words: &Words, store: &Store, rule: Rule, value: &Value) -> (String, bool) {
    let known = |text| (words.say(text).to_string(), false);
    match value {
        Value::Array(all) if all.is_empty() => (words.say(Text("None", "Aucun")).into(), true),
        Value::Array(all) => {
            let name = |id: &str| match rule {
                Rule::ProvidersAllow | Rule::ProvidersDeny => store.provider(id).map_or(id, |agent| &agent.name).into(),
                _ => id.into(),
            };
            (all.iter().filter_map(Value::as_str).map(name).collect::<Vec<String>>().join(", "), false)
        }
        Value::Bool(true) | Value::Object(_) => known(Text("Allowed", "Oui")),
        Value::Bool(false) => (words.say(Text("Off", "Non")).into(), true),
        Value::String(text) => match &**text {
            "off" => (words.say(Text("Off", "Non")).into(), true),
            "basic" => known(Text("Basic at most", "Basiques au plus")),
            "check" => known(Text("Check only", "Vérification seule")),
            "auto" => known(Text("Automatic", "Automatique")),
            "local" => known(Text("Local engines only", "Moteurs locaux seulement")),
            text => (text.into(), false),
        },
        Value::Null | Value::Number(_) => known(Text("Locked", "Verrouillé")),
    }
}

/// Every key that is held, with its value and the file it comes from. Nothing on a machine without a policy.
pub fn show(form: &mut Form) {
    let Some(policy) = policy(form.view.store) else { return };
    let (words, theme, count) = (form.view.set.words, form.view.set.theme, policy.locked.len());
    form.about(words.say(ABOUT));
    let head = form.head(words.say(MANAGED));
    let locked = if count == 1 { words.say(ONE).into() } else { words.fill(MANY, count) };
    form.end_words(&mut (head.right() - 20.0), head.center().y, (Some(icon::LOCK), &locked), theme.muted);
    form.card("", |form| {
        if policy.failed_closed {
            form.note(words.say(CLOSED), theme.foreground);
        }
        if count == 0 {
            form.note(words.say(NOTHING), theme.muted);
        } else {
            keys(form, policy);
        }
        form.fact(words.say(FILE), &policy.file);
    });
}

/// The keys by family, in two columns of about one height.
fn keys(form: &mut Form, policy: &Policy) {
    let of =
        |all: &'static [(Rule, Text)]| all.iter().filter(|(rule, _)| policy.locked.contains(rule)).collect::<Vec<_>>();
    let families = FAMILIES.map(|(name, all)| (name, of(all)));
    let families: Vec<_> = families.into_iter().filter(|(_, held)| !held.is_empty()).collect();
    let tall = |held: usize| HEAD + ROW * held as f32 + 12.0;
    let all: f32 = families.iter().map(|(_, held)| tall(held.len())).sum();
    let mut heights = [0.0_f32; 2];
    let places: Vec<_> = families
        .iter()
        .map(|(_, held)| {
            let column =
                usize::from(heights[1] > 0.0 || heights[0] + tall(held.len()) / 2.0 > all / 2.0 && heights[0] > 0.0);
            let top = heights[column];
            heights[column] += tall(held.len());
            (column, top)
        })
        .collect();
    let room = form.room(heights[0].max(heights[1]) + 16.0);
    let wide = (room.width() - 32.0) / 2.0;
    for ((name, held), (column, top)) in families.iter().zip(places) {
        let at = room.min + vec2(column as f32 * (wide + 32.0), top + 10.0);
        family(form, policy, (*name, held), Rect::from_min_size(at, vec2(wide, tall(held.len()))));
    }
}

fn family(form: &Form, policy: &Policy, (name, held): (Text, &[&(Rule, Text)]), place: Rect) {
    let (set, theme, words) = (form.view.set, form.view.set.theme, form.view.set.words);
    let title = set.line(words.say(name), Theme::text(Face::Title, TEXT_META, theme.subtle), place.width());
    form.read(place.min + vec2(0.0, 6.0), title, theme.subtle);
    for (nth, (rule, name)) in held.iter().enumerate() {
        let row = Rect::from_min_size(place.min + vec2(0.0, HEAD + ROW * nth as f32), vec2(place.width(), ROW));
        if nth > 0 {
            form.ui.painter().hline(row.x_range(), row.top(), Theme::hairline(theme.border));
        }
        let (value, is_no) = said(words, form.view.store, *rule, value(policy, *rule));
        let ink = if is_no { theme.muted } else { theme.foreground };
        let name = set.line(words.say(*name), Theme::text(Face::Text, TEXT_META, theme.foreground), row.width() * 0.6);
        let rest = row.width() - name.size().x - 16.0;
        let value = set.line(&value, Theme::text(Face::Text, TEXT_META, ink), rest);
        form.read(pos2(row.left(), row.center().y - name.size().y / 2.0), name, theme.foreground);
        form.read(pos2(row.right() - value.size().x, row.center().y - value.size().y / 2.0), value, ink);
    }
}

/// Over every page while something is wrong with the file: how much of it, and behind it what and where.
pub fn faults(form: &mut Form) {
    let Some(policy) = policy(form.view.store).filter(|policy| !policy.problems.is_empty()) else { return };
    let (set, words, theme) = (form.view.set, form.view.set.words, form.view.set.theme);
    let count = policy.problems.len();
    let title = match (policy.failed_closed, count) {
        (true, _) => words.say(CLOSED_TITLE).into(),
        (false, 1) => words.say(ONE_FAULT).into(),
        (false, count) => words.fill(FAULTS, count),
    };
    let under = if policy.failed_closed { words.say(CLOSED) } else { "" };
    form.card("", |form| {
        form.about(words.say(FAULTS_ABOUT));
        let end = form.told(&title, "", under, 20.0);
        let ink = if policy.failed_closed { theme.danger } else { theme.muted };
        let mark = set.icon(icon::WARNING, TEXT_HEAD + 1.0, ink);
        form.ui.painter().galley(end.center() - mark.size() / 2.0, mark, ink);
        if form.unfold(words.say(DETAILS)) {
            let mut file = "";
            for Fault { file: of, field, expected, .. } in policy.problems.iter().take(SAID) {
                if file != of {
                    form.remark(&format!("{} {of}", words.say(FILE)), theme.muted);
                    file = of;
                }
                form.remark(&format!("{field}  {}", words.fill(EXPECTED, expected)), theme.foreground);
            }
            form.more(8.0);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::FAMILIES;
    use api::policy::Rule;

    #[test]
    fn every_rule_is_listed_once() {
        let mut listed: Vec<_> = FAMILIES.iter().flat_map(|(_, all)| all.iter().map(|(rule, _)| *rule)).collect();
        listed.sort();
        let mut all = Rule::ALL.to_vec();
        all.sort();
        assert_eq!(listed, all);
    }
}
