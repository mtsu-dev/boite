//! Whether the agents of this machine find the instructions and the skills of the folder outside Boite too.

use super::Hand;
use crate::{
    form::Form,
    sheet::Look,
    texts::{RETRY, Text},
    theme::icon,
};
use api::brain::{Configure, Coverage, LinkSkills, LinkSkillsParams, LinkState, Remedy, Status};
use egui::{Role, WidgetInfo};

const HARNESSES: Text = Text("Connected harnesses", "Harness reliés");
const LINKED: Text = Text("Linked", "Relié");
const EXISTING: Text = Text("Already linked", "Déjà relié");
const BLOCKED: Text = Text("Needs attention", "À vérifier");
const FAILED: Text = Text(
    "Some global instruction files could not be linked or restored. Check the errors below, then try again.",
    "Certains fichiers d'instructions globales n'ont pas pu être reliés ou restaurés. Vérifiez les erreurs ci-dessous, puis réessayez.",
);
const WINDOWS: Text = Text(
    "Windows blocked the instruction links. Developer Mode lets Boite create these links without running as administrator.\n1. On the computer that holds the brain, press Win+R and open ms-settings:developers\n2. Turn on Developer Mode and accept the Windows confirmation.\n3. Return here and select Try again.\nIf Windows requires administrator approval or the setting is managed by your organization, ask that computer's administrator.",
    "Windows a bloqué les liens vers les instructions. Le mode développeur permet à Boite de les créer sans être lancé en administrateur.\n1. Sur l'ordinateur qui héberge le cerveau, appuyez sur Win+R et ouvrez ms-settings:developers\n2. Activez le mode développeur et acceptez la confirmation de Windows.\n3. Revenez ici et cliquez sur Réessayer.\nSi Windows demande une autorisation administrateur ou si le réglage est géré par votre organisation, contactez l'administrateur de cet ordinateur.",
);
const NO_AGENTS: Text = Text(
    "This brain folder has no AGENTS.md to share. Add one at the top of the folder (a text file of at most 64 KB), or turn Global AGENTS.md off.",
    "Ce dossier de cerveau n'a pas d'AGENTS.md à partager. Ajoutez-en un à sa racine (un fichier texte de 64\u{a0}Ko au plus), ou désactivez AGENTS.md global.",
);
const SKILLS: Text = Text("Skills in each agent", "Compétences dans chaque agent");
const SKILLS_HINT: Text = Text(
    "Link puts the brain's missing skills in that agent's own skills folder, so it finds them outside Boite too. Folders already there stay as they are.",
    "Relier place les compétences manquantes du cerveau dans le dossier de compétences de l'agent, pour qu'il les trouve aussi hors de Boite. Les dossiers déjà présents restent tels quels.",
);
const LINK: Text = Text("Link", "Relier");
const MISSING: Text = Text("{} missing", "{} manquantes");

/// What keeps the instructions from an agent, and what a person can do about it.
pub fn help(form: &mut Form, mine: &mut Hand, status: &Status) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let has = |remedy| status.links.iter().any(|link| link.remedy == Some(remedy));
    // Trying again cannot help without the file.
    if has(Remedy::BrainAgentsMd) {
        return form.note(words.say(NO_AGENTS), theme.live);
    }
    if !status.links.iter().any(|link| link.state == LinkState::Blocked) {
        return;
    }
    form.note(words.say(if has(Remedy::WindowsDeveloperMode) { WINDOWS } else { FAILED }), theme.live);
    let rect = form.more(40.0);
    let mut left = rect.left();
    let again = (Some(icon::REFRESH), words.say(RETRY));
    if form.start(&mut left, rect.top() + 16.0, again, Look::Outline).clicked() && mine.sent.is_none() {
        // The core links them again whenever it is told how they are to be.
        mine.send::<Configure>(form, status.config.clone(), false);
    }
}

/// The file of instructions of each agent, under a fold that is open while one of them is blocked.
pub fn show(form: &mut Form, status: &Status) {
    let (words, theme) = (form.view.set.words, form.view.set.theme);
    let blocked = status.links.iter().filter(|link| link.state == LinkState::Blocked).count();
    if status.links.is_empty() {
        return;
    }
    let name = words.say(HARNESSES);
    if blocked > 0 {
        form.begin_open(name);
    }
    let all = status.links.len();
    if !form.unfold_as(name, &format!("{name}  {}/{all}", all - blocked)) {
        return;
    }
    for link in &status.links {
        let (said, ink) = match link.state {
            LinkState::Linked => (LINKED, theme.muted),
            LinkState::Existing => (EXISTING, theme.muted),
            LinkState::Blocked => (BLOCKED, theme.danger),
        };
        form.outcome(&link.name, &link.path, (words.say(said), ink));
        if let Some(why) = link.error.as_ref().filter(|_| link.remedy != Some(Remedy::BrainAgentsMd)) {
            form.remark(why, theme.danger);
        }
    }
}

/// How many of the skills each agent has in a folder of its own.
pub fn skills(form: &mut Form, mine: &mut Hand, status: &Status) {
    let words = form.view.set.words;
    let Some(all) = status.skills.as_ref().filter(|all| !all.is_empty()) else { return };
    let complete = all.iter().filter(|one| one.missing.is_empty()).count();
    let name = words.say(SKILLS);
    if complete < all.len() {
        form.begin_open(name);
    }
    if form.unfold_as(name, &format!("{name}  {complete}/{}", all.len())) {
        form.remark(words.say(SKILLS_HINT), form.view.set.theme.muted);
        for one in all {
            form.part(&one.name, true, |form| skills_of(form, mine, one));
        }
    }
}

fn skills_of(form: &mut Form, mine: &mut Hand, one: &Coverage) {
    let (words, theme, lacks) = (form.view.set.words, form.view.set.theme, one.missing.len());
    let rect = form.told(&one.name, "", &one.path, 160.0);
    let (mut right, middle) = (rect.right(), rect.center().y);
    if lacks > 0 {
        let pressed = form.end(&mut right, middle, (Some(icon::LINK), words.say(LINK)), Look::Outline);
        let whole = words.either(
            format!("Link the {lacks} missing skills into {}", one.name),
            format!("Relier les {lacks} compétences manquantes dans {}", one.name),
        );
        pressed.widget_info(|| WidgetInfo::labeled(Role::Button, true, &whole));
        if pressed.clicked() && mine.sent.is_none() {
            mine.send::<LinkSkills>(form, LinkSkillsParams { harness: one.harness }, false);
        }
        right -= 8.0;
    }
    let ink = if one.error.is_some() { theme.danger } else { theme.foreground };
    let sign = (lacks == 0).then_some(icon::CHECK);
    form.end_words(&mut right, middle, (sign, &format!("{}/{}", one.present, one.total)), ink);
    if lacks > 0 && form.unfold(&words.fill(MISSING, lacks)) {
        form.remark(&one.missing.join(", "), theme.muted);
    }
    if let Some(why) = &one.error {
        form.remark(why, theme.danger);
    }
}
