//! What became of a key that an agent asked for, on a line of the conversation.

use super::Wish;
use crate::{
    app::Order,
    sheet::{Look, Setter, Sheet},
    store::Store,
    texts::Text,
    theme::{Face, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::{
    messages::Part,
    secrets::{CardStatus, Lifetime, Revoke, RevokeParams, SecretHeld},
};
use egui::{Align2, Rect, pos2, vec2};

const TALL: f32 = 32.0;

/// Nothing for a part of another kind.
pub fn line(set: &Setter, store: &Store, part: &Part, width: f32) -> Option<Sheet> {
    let Part::SecretRequest { request_id, name, status, r#ref, lifetime, .. } = part else { return None };
    let (theme, middle, mut sheet) = (set.theme, TALL / 2.0, Sheet::default());
    let waits = *status == CardStatus::Pending;
    let held = store.held.iter().find(|held| Some(held.r#ref.to_string()) == *r#ref);
    let ink = if waits { theme.live } else { theme.subtle };
    if waits {
        let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(width, TALL));
        sheet.press(whole, name, Look::Bare, Order::Secret(Wish::Show(request_id.clone())));
        sheet.mark(Align2::RIGHT_CENTER, pos2(width - 10.0, middle), set.icon(icon::CHEVRON_RIGHT, 13.0, theme.muted));
    }
    sheet.mark(Align2::CENTER_CENTER, pos2(12.0, middle), set.icon(icon::KEY, 15.0, ink));
    let (said, face) = match waits {
        true => (name.clone(), Face::Mono),
        false => (became(set.words, name, *status, *lifetime, held), Face::Text),
    };
    let said = set.line(said, Theme::text(face, TEXT_BODY, theme.muted), width - 140.0);
    let right = 28.0 + said.size().x + 12.0;
    let at = pos2(28.0, middle - said.size().y / 2.0);
    // One that waits is a button, which says its name.
    if waits {
        sheet.mark(Align2::LEFT_TOP, at, said)
    } else {
        sheet.text(at, said)
    }
    if let Some(held) = held {
        let revoke = Text("Revoke", "Révoquer");
        let said = set.line(set.words.say(revoke), Theme::text(Face::Text, TEXT_META, theme.muted), f32::INFINITY);
        let place = Rect::from_min_size(pos2(right, 2.0), vec2(said.size().x + 22.0, TALL - 4.0));
        let params = RevokeParams { thread_id: held.thread_id, r#ref: held.r#ref.clone() };
        sheet.press(place, set.words.fill(ERASE, name), Look::Outline, Order::tell::<Revoke>(params));
        sheet.mark(Align2::CENTER_CENTER, place.center(), said);
    }
    sheet.size = vec2(width, TALL);
    Some(sheet)
}

pub const ERASE: Text = Text("Erase {} now", "Effacer {} maintenant");

fn became(
    words: &Words,
    name: &str,
    status: CardStatus,
    lifetime: Option<Lifetime>,
    held: Option<&SecretHeld>,
) -> String {
    let said = match (status, held.map(|held| (held.lifetime, held.expires_at))) {
        (CardStatus::Declined, _) => Text("{} declined", "{} refusé"),
        (CardStatus::Cancelled, _) => {
            Text("{}: request closed, nothing kept", "{}\u{a0}: demande close, rien n'est gardé")
        }
        (CardStatus::Saved, Some((Lifetime::Turn, _))) => Text("{} kept for this turn", "{} gardé pour ce tour"),
        (CardStatus::Saved, Some((Lifetime::Hour, Some(until)))) => {
            let said = Text("{} kept until {time}", "{} gardé jusqu'à {time}");
            return words.say(said).replace("{time}", &words.moment(until)).replace("{}", name);
        }
        (CardStatus::Saved, Some((Lifetime::Hour | Lifetime::Conversation, _))) => {
            Text("{} kept for this conversation", "{} gardé pour cette conversation")
        }
        (CardStatus::Saved, None) if !matches!(lifetime, None | Some(Lifetime::Once)) => Text("{} erased", "{} effacé"),
        (CardStatus::Saved, _) => Text("{} sent for one use", "{} envoyé pour un usage unique"),
        (CardStatus::Pending | CardStatus::TimedOut, _) => Text("{} timed out", "La demande de {} a expiré"),
    };
    words.fill(said, name)
}
