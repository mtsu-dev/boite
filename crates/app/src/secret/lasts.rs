//! How long an agent may use a key: what a person chooses on the card that asks for it, and where they paste one.

use crate::{
    form::CONTROL,
    sheet::{Look, Setter, press},
    texts::Text,
    theme::{Face, RADIUS_MD, RADIUS_SM, TEXT_META, Theme},
};
use api::secrets::Lifetime;
use egui::{Pos2, Rect, Role, Sense, StrokeKind, Ui, WidgetInfo, pos2, vec2};

const LASTS: Text = Text("How long the agent may use it", "Combien de temps l'agent peut s'en servir");
/// How long a value is lent for until the person says otherwise.
pub const USUAL: Lifetime = Lifetime::Hour;
const ALL: [Lifetime; 4] = [Lifetime::Once, Lifetime::Turn, Lifetime::Hour, Lifetime::Conversation];

const fn name(one: Lifetime) -> Text {
    match one {
        Lifetime::Once => Text("Once", "Une fois"),
        Lifetime::Turn => Text("This turn", "Ce tour"),
        Lifetime::Hour => Text("1 hour", "1 heure"),
        Lifetime::Conversation => Text("Conversation", "Conversation"),
    }
}

pub const fn about(one: Lifetime) -> Text {
    match one {
        Lifetime::Once => Text(
            "One use, within 10 minutes and this turn. Memory only.",
            "Un seul usage, dans les 10 minutes et pendant ce tour. En mémoire uniquement.",
        ),
        Lifetime::Turn => Text(
            "Any number of uses until this turn ends. Memory only.",
            "Autant d'usages que nécessaire jusqu'à la fin de ce tour. En mémoire uniquement.",
        ),
        Lifetime::Hour => Text(
            "Any number of uses for one hour. Memory only.",
            "Autant d'usages que nécessaire pendant une heure. En mémoire uniquement.",
        ),
        Lifetime::Conversation => Text(
            "Kept until you revoke it or archive the conversation. Memory only.",
            "Gardé jusqu'à ce que vous le révoquiez ou archiviez la conversation. En mémoire uniquement.",
        ),
    }
}

/// What the button that sends the key says.
pub const fn send(one: Lifetime) -> Text {
    match one {
        Lifetime::Once => Text("Send for one use", "Envoyer pour un usage"),
        Lifetime::Turn => Text("Send for this turn", "Envoyer pour ce tour"),
        Lifetime::Hour => Text("Send for 1 hour", "Envoyer pour 1 heure"),
        Lifetime::Conversation => Text("Send for the conversation", "Envoyer pour la conversation"),
    }
}

/// The four of them side by side, from there, at least this wide.
pub fn choose(ui: &Ui, set: &Setter, at: Pos2, least: f32, chosen: &mut Lifetime) {
    let theme = set.theme;
    let says = |one, ink| set.line(set.words.say(name(one)), Theme::text(Face::Medium, TEXT_META, ink), f32::INFINITY);
    let own = |one| says(one, theme.muted).size().x + 24.0;
    let more = (least - 12.0 - ALL.map(own).iter().sum::<f32>()).max(0.0) / ALL.len() as f32;
    let wide = |one| own(one) + more;
    let track = Rect::from_min_size(at, vec2(ALL.map(wide).iter().sum::<f32>() + 12.0, CONTROL));
    let group = ui.interact(track, ui.scope_id().with("lasts"), Sense::hover());
    group.widget_info(|| WidgetInfo::labeled(Role::RadioGroup, ui.is_enabled(), set.words.say(LASTS)));
    ui.painter().rect(track, RADIUS_MD, theme.frame, Theme::hairline(theme.border), StrokeKind::Inside);
    let mut left = track.left() + 3.0;
    for one in ALL {
        let (on, called) = (one == *chosen, set.words.say(name(one)));
        let place = Rect::from_min_size(pos2(left, track.top() + 3.0), vec2(wide(one), CONTROL - 6.0));
        if on {
            let edge = Theme::hairline(theme.edge);
            ui.painter().rect(place, RADIUS_SM, theme.surface_3, edge, StrokeKind::Inside);
        }
        let look = if on { Look::Drawn } else { Look::Bare };
        let pressed = press(ui, ui.scope_id().with(("lasts", called)), place, called, look, theme);
        pressed.widget_info(|| WidgetInfo::selected(Role::RadioButton, ui.is_enabled(), on, called));
        let ink = if on { theme.foreground } else { theme.muted };
        let said = says(one, ink);
        ui.painter().galley(place.center() - said.size() / 2.0, said, ink);
        if pressed.on_hover_text(set.words.say(about(one))).clicked() {
            *chosen = one;
        }
        left = place.right() + 2.0;
    }
}
