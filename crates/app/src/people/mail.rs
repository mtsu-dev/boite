//! A message that somebody else's agent wrote to a conversation here, outside of a shared project: no agent reads it
//! until the person hands it over.

use super::{
    request::{Asks, Said, place, says, titled, words},
    says_yes,
};
use crate::{
    app::Order,
    form::{CONTROL, Form},
    sheet::Look,
    store::News,
    texts::{REFUSE, Text},
    theme::{Face, TEXT_BODY, TEXT_META, icon},
    words::Words,
};
use api::contacts::{DecideMail, DecideMailParams, HeldLetter};

pub const MESSAGES_TIP: Text = Text(
    "Sent outside a shared project: no agent reads it until you deliver it. A trusted contact's messages reach your agents directly.",
    "Envoyé hors d'un projet partagé\u{a0}: aucun agent ne le lit avant que vous le transmettiez. Les messages d'un contact de confiance vont directement à vos agents.",
);
const WRITES: Text = Text("{contact} writes to {thread}", "{contact} écrit à {thread}");
const TIMES: Text = Text("Sent {} times", "Envoyé {} fois");
const FROM: Text = Text("Sent from: {}", "Envoyé depuis\u{a0}: {}");
const UNTIL: Text = Text("Waits until {}", "Attend jusqu'à {}");
const DELIVER: Text = Text("Deliver", "Transmettre");
const DELIVER_TIP: Text = Text("The agent of {} reads it as written.", "L'agent de {} le lit tel quel.");
const REFUSE_TIP: Text = Text("The sender reads that you refused it.", "L'expéditeur lit que vous l'avez refusé.");

/// Who writes, and to which conversation.
pub fn who(words: &Words, letter: &HeldLetter) -> String {
    words.blanks(WRITES, &[("contact", &letter.contact), ("thread", &letter.thread)])
}

/// `same` are all those that say the same, itself among them: one answer is for all of them.
pub fn show(form: &mut Form, letter: &HeldLetter, same: &[&str], hand: &mut Asks) {
    let (theme, tongue) = (form.view.set.theme, form.view.set.words);
    let who = match same.len() {
        ..2 => who(tongue, letter),
        times => format!("{}   {}", who(tongue, letter), tongue.fill(TIMES, times)),
    };
    let from = tongue.fill(FROM, &letter.from);
    let until = tongue.fill(UNTIL, tongue.moment(letter.expires_at));
    let mut all = vec![
        Said(Some(icon::MAIL), titled(form, &who, theme.live), theme.live),
        Said(None, words(form, &letter.text, (Face::Text, TEXT_BODY, theme.foreground)), theme.foreground),
        Said(None, words(form, &format!("{from}   {until}"), (Face::Text, TEXT_META, theme.muted)), theme.muted),
    ];
    all.extend(place(form));
    says(form, all, letter.created_at);
    let may = !hand.is_sent(form, &letter.id);
    form.part(("mail", &letter.id), may, |form| {
        let rect = form.more(CONTROL + 14.0);
        let (mut left, middle) = (rect.left(), rect.top() + 18.0);
        let refuses = form.start(&mut left, middle, (None, tongue.say(REFUSE)), Look::Outline);
        let refuses = refuses.on_hover_text(tongue.say(REFUSE_TIP));
        let delivers = form.start(&mut left, middle, (None, tongue.say(DELIVER)), Look::Primary);
        let delivers = delivers.on_hover_text(tongue.fill(DELIVER_TIP, &letter.thread));
        let yes = says_yes(form, &letter.id, &delivers);
        // A refusal cannot be taken back either.
        if yes || says_yes(form, &format!("no {}", letter.id), &refuses) {
            let mark = hand.sends(&letter.id);
            for id in same {
                let params = DecideMailParams { id: (*id).into(), accept: yes };
                form.orders.push(Order::hands::<DecideMail>(mark, params, |_| News::Done));
            }
        }
    });
}
