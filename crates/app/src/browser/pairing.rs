//! What a page shows that no machine lets in: the way into the group of one, by the code that it draws or by its link.

use super::{camera, pasting};
use crate::{
    app::{HOME, View},
    desk::away::Away,
    form::button,
    logo,
    sheet::{Look, Setter, press},
    texts::{CLOSE, CONNECT, LINK_FROM, Text},
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use egui::{
    Align2, Color32, Frame, Id, Key, Margin, Rect, Role, ScrollArea, Sense, Shape, StrokeKind, TextEdit, TextFormat,
    Ui, UiBuilder, WidgetInfo, pos2, vec2,
};
use serde_json::json;
use std::{
    cell::{Cell, RefCell},
    rc::Rc,
};

const TITLE: Text = Text("Your Boite, on your phone", "Votre Boite, sur votre téléphone");
const HOW: Text = Text(
    "On any of your machines, open Settings, Machines and updates, Add a device, then scan its QR code here.",
    "Sur l'une de vos machines, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, puis scannez son QR code ici.",
);
/// The same where no camera reads the code.
const HOW_PASTED: Text = Text(
    "On any of your machines, open Settings, Machines and updates, Add a device, copy its link, then paste it here.",
    "Sur l'une de vos machines, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil, copiez son lien, puis collez-le ici.",
);
const ONCE: Text = Text(
    "The QR code works once and expires within minutes. This phone then reaches every machine of the group.",
    "Le QR code ne sert qu'une fois et expire en quelques minutes. Ce téléphone atteint ensuite toutes les machines du groupe.",
);
const SCAN: Text = Text("Scan the code", "Scanner le code");
const PASTE: Text = Text("Paste the link", "Coller le lien");
const NO_LINK: Text = Text(
    "This is not a link that adds a device. Copy it from Add a device on one of your machines.",
    "Ce n'est pas un lien qui ajoute un appareil. Copiez celui d'Ajouter un appareil sur l'une de vos machines.",
);
const SILENT: Text = Text(
    "This machine does not answer. Check that Boite runs there, and that this phone is on the same network or Tailscale.",
    "Cette machine ne répond pas. Vérifiez que Boite y est lancé, et que ce téléphone est sur le même réseau ou Tailscale.",
);
const REFUSED: Text = Text(
    "This link was used already or is too old, or the machine removed this phone. Make a new link there.",
    "Ce lien a déjà servi ou est trop ancien, ou la machine a retiré ce téléphone. Créez-y un nouveau lien.",
);
const APART: Text = Text(
    "The versions of Boite on this machine and on this phone are too far apart. Update the older one.",
    "Les versions de Boite sur cette machine et sur ce téléphone sont trop éloignées. Mettez à jour la plus ancienne.",
);
const HINT: Text = Text(
    "On any of your machines, open Settings, Machines and updates, Add a device and point the camera at its QR code.",
    "Sur l'une de vos machines, ouvrez Réglages, Machines et mises à jour, Ajouter un appareil et visez son QR code avec la caméra.",
);
const STARTS: Text = Text("Starting the camera", "Démarrage de la caméra");
const SHUT: Text = Text("Close the camera", "Fermer la caméra");
/// Why the camera shows nothing, by the names that the page gives.
const TROUBLES: [(&str, Text); 4] = [
    (
        "insecure",
        Text(
            "The camera needs an HTTPS address. Open Boite through its HTTPS address, or paste the link.",
            "La caméra demande une adresse HTTPS. Ouvrez Boite par son adresse HTTPS, ou collez le lien.",
        ),
    ),
    (
        "denied",
        Text(
            "Camera access was refused. Allow it for this site in the browser settings, or paste the link.",
            "L'accès à la caméra a été refusé. Autorisez-le pour ce site dans les réglages du navigateur, ou collez le lien.",
        ),
    ),
    (
        "missing",
        Text(
            "No camera was found on this device. Paste the link instead.",
            "Aucune caméra trouvée sur cet appareil. Collez le lien à la place.",
        ),
    ),
    (
        "failed",
        Text(
            "The camera could not start. Paste the link instead.",
            "La caméra n'a pas pu démarrer. Collez le lien à la place.",
        ),
    ),
];

const WIDE: f32 = 440.0;
const FINGER: f32 = 44.0;
/// The bar over it, on a phone, and what is around its buttons.
const HEAD: f32 = 60.0;
const PAD: f32 = 18.0;

#[derive(Default)]
struct Pairs {
    /// The field where a link is written, once it is asked for.
    link: Option<String>,
    is_wrong: bool,
}

thread_local!(static PAIRS: Rc<RefCell<Pairs>> = Rc::default());
// Whether the person asked for it, as the machine may have another address now.
thread_local!(static ASKED: Cell<bool> = const { Cell::new(false) });

/// Shows it until the machine answers, or until the person leaves it.
pub fn asks(shows: bool) {
    ASKED.set(shows);
}

/// Whether there is something behind it to go back to.
pub fn may_leave() -> bool {
    #[cfg(target_os = "android")]
    if super::page::has_before() {
        return true;
    }
    ASKED.get() && super::token().is_some()
}

/// The person goes back there.
pub fn leaves() {
    #[cfg(target_os = "android")]
    super::page::goes_back();
    asks(false);
}

/// Whether the machine that this page is of does not let it in.
pub fn is_due(view: &View) -> bool {
    // A phone that was given a link waits for its machine here: it may be the wrong one.
    let waits = cfg!(target_os = "android") && super::token().is_none();
    let Some(own) = view.machines.store(HOME) else { return false };
    if own.connected {
        asks(false);
    }
    !own.connected && (waits || ASKED.get() || own.away == Away::Refused)
}

/// Why the machine of the link that was given does not let this phone in.
pub fn trouble(view: &View) -> Option<Text> {
    let own = view.machines.store(HOME).filter(|_| cfg!(target_os = "android") && !super::origin().is_empty())?;
    match (&own.away, super::page::grant()) {
        (Away::Off, given) if given.is_some() || ASKED.get() => Some(SILENT),
        (Away::Apart, _) => Some(APART),
        // Until the next link is tried.
        (Away::Refused, None) => Some(REFUSED),
        _ => None,
    }
}

pub fn show(ui: &mut Ui, set: &Setter, trouble: Option<Text>) {
    let (theme, words) = (set.theme, set.words);
    let all = ui.max_rect();
    // Under the bars of a phone too.
    ui.painter().rect_filled(ui.ctx().viewport_rect(), 0, theme.background);
    let wide = (all.width() - 44.0).min(WIDE);
    let pairs = PAIRS.with(Rc::clone);
    let known = Id::unique("pairing tall");
    let tall = ui.data(|data| data.get_temp::<f32>(known)).unwrap_or(all.height());
    let is_phone = crate::phone::is_one(all.size());
    if is_phone {
        head(ui, set, all);
    }
    let below = all.with_min_y(all.top() + if is_phone { HEAD } else { 0.0 });
    let ui = &mut ui.new_child(UiBuilder::new().max_rect(below));
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.add_space(if is_phone { 38.0 } else { ((all.height() - tall) / 2.0).max(16.0) });
        let left = all.center().x - wide / 2.0;
        let from = ui.cursor().top();
        let lay = |ui: &mut Ui, tall: f32| {
            let line = ui.allocate_response(vec2(ui.available_width(), tall), Sense::hover()).rect;
            Rect::from_min_size(pos2(left, line.top()), vec2(wide, tall))
        };
        let says = |ui: &mut Ui, said: &str, look: TextFormat, (inset, role): (f32, Role)| {
            let ink = look.color;
            let said = set.text(said, look, wide - inset);
            let place = lay(ui, said.size().y);
            let held = ui.interact(place, ui.next_auto_id().with(place.top().to_bits()), Sense::hover());
            held.widget_info(|| WidgetInfo::labeled(role, true, said.text()));
            ui.painter().galley(place.min + vec2(inset, 0.0), said.clone(), ink);
            place
        };
        let sign = lay(ui, 56.0).with_max_x(left + 56.0);
        ui.painter().rect(sign, RADIUS_LG, theme.surface_2, Theme::hairline(theme.edge), StrokeKind::Inside);
        let mark = set.icon(icon::MONITOR, 28.0, theme.foreground);
        ui.painter().galley(sign.center() - mark.size() / 2.0, mark, theme.foreground);
        ui.add_space(22.0);
        let title = TextFormat { line_height: Some(31.0), ..Theme::text(Face::Title, 26.0, theme.foreground) };
        says(ui, words.say(TITLE), title, (0.0, Role::Heading));
        ui.add_space(12.0);
        let quiet = |size| TextFormat { line_height: Some(size * 1.6), ..Theme::text(Face::Text, size, theme.muted) };
        let how = if camera::SEES { HOW } else { HOW_PASTED };
        says(ui, words.say(how), quiet(13.0), (0.0, Role::Label));
        ui.add_space(26.0);
        let (card, top) = (ui.painter().add(Shape::Noop), ui.cursor().top());
        ui.add_space(PAD);
        let does = |ui: &mut Ui, (sign, name): (char, Text), look: Look| {
            let place = lay(ui, FINGER).shrink2(vec2(PAD, 0.0));
            let name = words.say(name);
            let pressed = press(ui, Id::unique(("pairing", name)), place, name, look, theme);
            let ink = if look == Look::Primary { theme.accent_ink } else { theme.foreground };
            let said = set.line(name, Theme::text(Face::Medium, TEXT_BODY, ink), wide - 40.0);
            let mark = set.icon(sign, 15.0, ink);
            let start = place.center().x - (said.size().x + 23.0) / 2.0;
            ui.painter().galley(pos2(start, place.center().y - mark.size().y / 2.0), mark, ink);
            ui.painter().galley(pos2(start + 23.0, place.center().y - said.size().y / 2.0), said, ink);
            (pressed.clicked(), place)
        };
        if camera::SEES {
            if does(ui, (icon::SCAN, SCAN), Look::Primary).0 {
                scans(ui.ctx().clone(), &looks(theme, words), pairs.clone());
            }
            ui.add_space(8.0);
        }
        let look = if camera::SEES { Look::Outline } else { Look::Primary };
        let (asked, place) = does(ui, (icon::PASTE, PASTE), look);
        if asked {
            pastes(ui.ctx().clone(), pairs.clone());
        }
        if let Some(given) = pasting::on(ui.ctx(), place, words.say(PASTE)) {
            pairs.borrow_mut().takes(ui.ctx(), &given);
        }
        if may_leave() {
            ui.add_space(8.0);
            if does(ui, (icon::CLOSE, CLOSE), Look::Outline).0 {
                leaves();
            }
        }
        // What the browser gives comes without waking the window.
        ui.ctx().request_repaint_after_secs(0.2);
        let mut pairs = pairs.borrow_mut();
        let Pairs { link: field, is_wrong } = &mut *pairs;
        let mut went = false;
        if let Some(link) = field {
            ui.add_space(16.0);
            let place = lay(ui, FINGER).shrink2(vec2(PAD, 0.0));
            ui.painter().rect(place, RADIUS_LG, theme.background, Theme::hairline(theme.edge), StrokeKind::Inside);
            let id = Id::unique("pairing link");
            let edit = TextEdit::singleline(link)
                .id(id)
                .password(true)
                .hint_text(egui::RichText::new(words.say(LINK_FROM)).color(theme.suggestion))
                .font(Theme::text(Face::Text, 16.0, theme.foreground).font_id)
                .text_color(theme.foreground)
                .frame(Frame::NONE.inner_margin(Margin::symmetric(12, 8)))
                .min_size(place.size())
                .desired_width(place.width())
                .align(Align2::LEFT_CENTER);
            let written = ui.place(place, edit);
            *is_wrong &= !written.changed();
            let entered = written.lost_focus() && ui.input(|input| input.key_pressed(Key::Enter));
            ui.add_space(8.0);
            let place = lay(ui, FINGER).shrink2(vec2(PAD, 0.0));
            let goes = ui.add_enabled_ui(!link.trim().is_empty(), |ui| {
                button(ui, set, place, (words.say(LINK_FROM), words.say(CONNECT)), Look::Primary)
            });
            if entered || goes.inner {
                went = pairs_with(link);
                *is_wrong = !went;
            }
        }
        if went {
            *field = None;
        }
        if let Some(trouble) = is_wrong.then_some(NO_LINK).or(trouble) {
            ui.add_space(12.0);
            let look = TextFormat { color: theme.danger, ..quiet(TEXT_META) };
            says(ui, words.say(trouble), look, (PAD, Role::Label));
        }
        ui.add_space(PAD);
        let card_place = Rect::from_x_y_ranges(left..=left + wide, top..=ui.cursor().top());
        ui.painter().set(card, Shape::rect_filled(card_place, RADIUS_LG, theme.surface_2));
        ui.add_space(18.0);
        let said = says(ui, words.say(ONCE), quiet(13.0), (24.0, Role::Label));
        let shield = set.icon(icon::SHIELD_CHECK, 16.0, theme.muted);
        ui.painter().galley(said.min + vec2(0.0, 2.0), shield, theme.muted);
        ui.add_space(26.0);
        let host = super::host();
        // Without its port, if it has one.
        let is_port = |port: &str| port.bytes().all(|letter| letter.is_ascii_digit());
        let host = host.rsplit_once(':').filter(|(_, port)| is_port(port)).map_or(&*host, |(name, _)| name);
        let host = set.line(host, Theme::text(Face::Text, 13.0, theme.muted), wide - 20.0);
        // An app that was given no machine yet has none to name.
        if !host.text().is_empty() {
            let screen = set.icon(icon::MONITOR, 14.0, theme.muted);
            let place = lay(ui, host.size().y + 16.0);
            let start = place.center_top() - vec2((host.size().x + 20.0) / 2.0, 0.0);
            ui.painter().galley(start + vec2(0.0, (host.size().y - screen.size().y) / 2.0), screen, theme.muted);
            ui.painter().galley(start + vec2(20.0, 0.0), host, theme.muted);
        }
        let now = ui.cursor().top() - from;
        if (now - tall).abs() > 0.5 {
            ui.data_mut(|data| data.insert_temp(known, now));
            ui.ctx().request_repaint();
        }
    });
}

/// What it is a page of.
fn head(ui: &Ui, set: &Setter, all: Rect) {
    let center = all.top() + HEAD / 2.0;
    logo::show(ui, set, "boite", "Boite", pos2(all.left() + 27.0, center), 30.0);
    let name = set.line("Boite", Theme::text(Face::Title, 20.0, set.theme.foreground), all.width());
    ui.painter().galley(pos2(all.left() + 52.0, center - name.size().y / 2.0), name, set.theme.foreground);
    ui.painter().hline(all.x_range(), all.top() + HEAD, Theme::hairline(set.theme.border));
}

fn pairs_with(link: &str) -> bool {
    camera::pairs(link.trim())
}

/// What the camera is shown with: it is of the browser, which knows neither the words nor the colours of the window.
fn looks(theme: &Theme, words: &Words) -> String {
    let ink = |color: Color32| {
        let [r, g, b, a] = color.to_srgba_unmultiplied();
        format!("rgb({r} {g} {b} / {})", f32::from(a) / 255.0)
    };
    let troubles: serde_json::Map<_, _> =
        TROUBLES.into_iter().map(|(name, said)| (name.into(), words.say(said).into())).collect();
    json!({
        "title": words.say(SCAN), "hint": words.say(HINT), "starts": words.say(STARTS), "shut": words.say(SHUT),
        "paste": words.say(PASTE), "troubles": troubles, "ground": ink(theme.background), "ink": ink(theme.foreground),
        "muted": ink(theme.muted), "surface": ink(theme.surface_2), "edge": ink(theme.background.blend(theme.border)),
        "scrim": ink(theme.scrim()), "accent": ink(theme.accent), "accentInk": ink(theme.accent_ink),
    })
    .to_string()
}

fn scans(ctx: egui::Context, looks: &str, pairs: Rc<RefCell<Pairs>>) {
    camera::scan(looks, move |went| {
        match went.as_deref() {
            Some("paste") => {
                pairs.borrow_mut().link.get_or_insert_default();
                ctx.memory_mut(|memory| memory.request_focus(Id::unique("pairing link")));
            }
            Some(link) => pairs.borrow_mut().is_wrong = !pairs_with(link),
            None => {}
        }
        ctx.request_repaint();
    });
}

impl Pairs {
    /// Goes to the machine of the link that was copied, or else leaves a field to write it in.
    fn takes(&mut self, ctx: &egui::Context, given: &str) {
        if !given.is_empty() && pairs_with(given) {
            (self.link, self.is_wrong) = (None, false);
            return;
        }
        self.is_wrong = !given.is_empty();
        self.link.get_or_insert_default();
        ctx.memory_mut(|memory| memory.request_focus(Id::unique("pairing link")));
    }
}

/// Takes the link that was copied, or else leaves a field to write it in.
fn pastes(ctx: egui::Context, pairs: Rc<RefCell<Pairs>>) {
    camera::copied(move |given| {
        pairs.borrow_mut().takes(&ctx, &given);
        ctx.request_repaint();
    });
}
