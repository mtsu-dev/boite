//! Where an agent stands for a person who only wants it to work, and what its next step is.

use super::Hand;
use crate::{store::Store, texts::Text};
use api::{
    accounts::{Account, AccountStatus, LoginState, Quotas},
    installs::InstallState,
    providers::{Provider, SignInKind, SignsIn},
};
use serde_json::Value;

/// One at a time: a line never offers two next steps.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Installing,
    Install,
    /// Its files are said to be there, and nothing runs.
    Repair,
    /// Only its own installer can bring it.
    Manual,
    SigningIn,
    SignIn,
    /// It signs in from its own window only.
    External,
    /// It runs behind a gateway or not at all, and none serves it.
    Gateway,
    Ready,
}

const NOT_INSTALLED: Text = Text("Not installed", "Pas installé");
const NOT_SIGNED_IN: Text = Text("Not signed in", "Pas connecté");
pub const READY: Text = Text("Ready", "Prêt");

impl Step {
    pub const fn name(self) -> Text {
        match self {
            Self::Installing => Text("Installing", "Installation"),
            Self::Install | Self::Manual => NOT_INSTALLED,
            Self::Repair => Text("Installed files are missing", "Des fichiers installés manquent"),
            Self::SigningIn => Text("Signing in", "Connexion"),
            Self::SignIn | Self::External => NOT_SIGNED_IN,
            Self::Gateway => Text("Needs Douane", "Demande Douane"),
            Self::Ready => READY,
        }
    }

    pub fn of(store: &Store, hand: &Hand, agent: &Provider) -> Self {
        match &agent.install {
            Some(
                InstallState::Downloading { .. } | InstallState::Verifying { .. } | InstallState::Extracting { .. },
            ) => Self::Installing,
            None if !agent.available => Self::Manual,
            Some(InstallState::Installed { .. }) if !agent.available => Self::Repair,
            _ if !agent.available => Self::Install,
            _ if own(store, agent).any(|account| hand.terminals.contains(&account.id) || signs_in(store, account)) => {
                Self::SigningIn
            }
            _ if answers(store, agent) => Self::Ready,
            _ if agent.id == "dsh" => Self::Gateway,
            _ if agent.login == SignsIn::Never(false) => Self::External,
            _ => Self::SignIn,
        }
    }
}

/// Whether something pays for its work: an account, a gateway in its place, or nothing where its models are free.
pub fn answers(store: &Store, agent: &Provider) -> bool {
    let mut own = own(store, agent);
    through(store, agent).is_some() && own.clone().next().is_some()
        || own.any(|account| account.status == AccountStatus::Ok)
        || is_free(store, agent)
}

pub fn own<'a>(store: &'a Store, agent: &'a Provider) -> impl Iterator<Item = &'a Account> + Clone {
    store.accounts.iter().filter(|account| account.provider_id == agent.id)
}

fn signs_in(store: &Store, account: &Account) -> bool {
    store.logins.iter().any(|login| login.account_id == account.id && login.state == LoginState::Running)
}

/// It answers on its free models alone: a sign-in is one more thing, and no step before it.
pub fn is_free(store: &Store, agent: &Provider) -> bool {
    let mut own = own(store, agent);
    agent.sign_in_optional == Some(true)
        && own.clone().all(|account| account.status != AccountStatus::Ok)
        && own.any(|account| account.status != AccountStatus::Unauthenticated)
}

/// The name of the gateway that serves an agent in the place of its accounts, and where it is.
pub fn through(store: &Store, agent: &Provider) -> Option<(&'static str, String)> {
    let gateway = store.settings.get("subscriptionProxy")?;
    let is_douane = gateway.get("kind")? == "douane";
    let serves = match &*agent.id {
        // Its own plan is a pool apart: another model of the same maker says nothing of it.
        "muse" => {
            let quotas = store.facts.known::<Quotas>();
            is_douane
                && quotas.is_some_and(|all| all.iter().any(|one| one.gateway.is_some() && one.provider_id == "meta"))
        }
        "opencode" | "opencode-v2" => true,
        "grok" | "antigravity" | "dsh" => is_douane,
        _ => matches!(&*agent.protocol, "claude-sdk" | "codex-appserver"),
    };
    (serves && gateway.get("enabled")? == &Value::Bool(true)).then_some(())?;
    let address = gateway.get("baseUrl")?.as_str()?;
    let (scheme, rest) = address.split_once("://")?;
    let host = rest.split(['/', '?', '#']).next()?.rsplit('@').next()?;
    Some((if is_douane { "Douane" } else { "CLIProxyAPI" }, format!("{scheme}://{host}")))
}

pub fn takes_terminal(agent: &Provider) -> bool {
    matches!(agent.login, SignsIn::By { kind: SignInKind::Terminal })
}

/// What an agent asks of a person before it answers.
pub fn needs(agent: &str) -> Option<Text> {
    Some(match agent {
        "claude" => Text(
            "Needs a Claude plan or an Anthropic API key.",
            "Demande un abonnement Claude ou une clé d'API Anthropic.",
        ),
        "codex" => {
            Text("Needs a ChatGPT plan or an OpenAI API key.", "Demande un abonnement ChatGPT ou une clé d'API OpenAI.")
        }
        "opencode" | "opencode-v2" => Text(
            "Runs free models with no account. A sign-in or a key adds more.",
            "Fait tourner des modèles gratuits sans compte. Une connexion ou une clé en ajoute d'autres.",
        ),
        "muse" => Text("Needs a sign-in, started from Boite.", "Demande une connexion, lancée depuis Boite."),
        "antigravity" => Text("Personal Google account or Gemini Enterprise", "Google personnel ou Gemini Enterprise"),
        "grok" => Text("Needs an xAI sign-in, started from Boite.", "Demande une connexion xAI, lancée depuis Boite."),
        "hermes" => {
            Text("Needs a model and its key, entered in Boite.", "Demande un modèle et sa clé, saisis dans Boite.")
        }
        "vibe" => Text(
            "Needs a Mistral sign-in in a browser, or a Vibe key.",
            "Demande une connexion Mistral dans un navigateur, ou une clé Vibe.",
        ),
        "pi" => Text(
            "Needs a sign-in or a key, chosen with /login in Boite's terminal.",
            "Demande une connexion ou une clé, choisie avec /login dans le terminal de Boite.",
        ),
        "dsh" => {
            Text("Needs a subscription with DeepSeek in Douane.", "Demande un abonnement avec DeepSeek dans Douane.")
        }
        "echo" => Text(
            "Needs nothing: it repeats your message, to try Boite.",
            "Ne demande rien\u{a0}: il répète votre message, pour essayer Boite.",
        ),
        _ => return None,
    })
}

/// Where the installer of an agent that Boite cannot download is explained.
pub fn guide(agent: &str) -> Option<&'static str> {
    Some(match agent {
        "claude" => "https://code.claude.com/docs/en/setup",
        "codex" => "https://developers.openai.com/codex/cli",
        "dsh" => "https://www.npmjs.com/package/@deepseek-ai/dsh",
        "opencode" => "https://opencode.ai/docs/",
        "opencode-v2" => "https://opencode.ai/v2/docs/",
        "grok" => "https://grok.com/build",
        "hermes" => "https://hermes-agent.nousresearch.com/docs/getting-started/installation",
        "muse" => "https://developer.meta.com/ai/products/muse-code/",
        "pi" => "https://github.com/earendil-works/pi",
        "vibe" => "https://github.com/mistralai/mistral-vibe#installation",
        _ => return None,
    })
}

/// `Claude`, then `Claude 2`: a name that nobody has to type.
pub fn next_label(store: &Store, agent: &Provider) -> String {
    let taken = |label: &str| own(store, agent).any(|account| account.label == label);
    if !taken(&agent.name) {
        return agent.name.clone();
    }
    (2..).map(|nth| format!("{} {nth}", agent.name)).find(|label| !taken(label)).unwrap_or_default()
}
