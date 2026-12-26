//! What becomes of the files and the folders that are held over the window.

use crate::{
    app::Order,
    sheet::Setter,
    store::News,
    texts::Text,
    theme::{Face, RADIUS_LG, TEXT_BODY, TEXT_META, Theme, icon},
};
use api::projects;
use egui::{
    Align, Area, Color32, Context, Id, Order as Layer, Rect, Shape, Stroke, Vec2, WidgetInfo, accesskit::Role,
    text::LayoutJob, vec2,
};
use std::path::PathBuf;

const ATTACH: Text = Text("Drop to attach", "Déposez pour joindre");
const TO_MESSAGE: Text =
    Text("The files go to the message you are writing.", "Les fichiers vont dans le message en cours.");
const PROJECT: Text = Text("Drop to add a project", "Déposez pour ajouter un projet");
const TO_PROJECTS: Text = Text(
    "Each folder becomes a project. Files go to the message.",
    "Chaque dossier devient un projet. Les fichiers vont dans le message.",
);
const NOWHERE: Text = Text(
    "Open a conversation to attach the dropped files.",
    "Ouvrez une conversation pour joindre les fichiers déposés.",
);
const WIDE: f32 = 420.0;

/// Says it over the window, for as long as something is held there.
pub fn show(set: &Setter) {
    let held = set.ctx.input(|input| {
        let held = &input.raw.hovered_files;
        let has_folder = held.iter().any(|one| one.path.as_ref().is_some_and(|path| path.is_dir()));
        (!held.is_empty()).then_some(has_folder)
    });
    let Some(has_folder) = held else { return };
    let (theme, words, all) = (set.theme, set.words, set.ctx.content_rect());
    let (sign, title, body) =
        if has_folder { (icon::FOLDER_PLUS, PROJECT, TO_PROJECTS) } else { (icon::PAPERCLIP, ATTACH, TO_MESSAGE) };
    let area = Area::new(Id::unique("dropping")).order(Layer::Tooltip).fixed_pos(all.min).interactable(false);
    area.show(set.ctx, |ui| {
        let wide = WIDE.min(all.width() - 48.0);
        let sign = set.icon(sign, 28.0, theme.foreground);
        let name = set.line(words.say(title), Theme::text(Face::Title, TEXT_BODY + 2.0, theme.foreground), wide);
        let about = Theme::text(Face::Text, TEXT_META, theme.muted);
        let mut about = LayoutJob::single_section(words.say(body).into(), about);
        (about.wrap.max_width, about.halign) = (wide - 48.0, Align::Center);
        let about = set.job(about);
        let tall = 72.0 + sign.size().y + 12.0 + name.size().y + 6.0 + about.size().y;
        let place = Rect::from_center_size(all.center(), vec2(wide, tall));
        let told = ui.allocate_rect(place, egui::Sense::hover());
        told.widget_info(|| WidgetInfo::labeled(Role::Label, true, words.say(title)));
        let paint = ui.painter();
        paint.rect_filled(all, 0, Color32::from_black_alpha(if theme.dark { 120 } else { 60 }));
        paint.rect_filled(place, RADIUS_LG, theme.background);
        let round = [place.left_top(), place.right_top(), place.right_bottom(), place.left_bottom(), place.left_top()];
        paint.extend(Shape::dashed_line(&round, Stroke::new(1.5, theme.edge), 6.0, 4.0));
        let mut top = place.top() + 36.0;
        for (galley, ink, gap) in
            [(sign, theme.foreground, 12.0), (name, theme.foreground, 6.0), (about, theme.muted, 0.0)]
        {
            let size: Vec2 = galley.size();
            // Where its own middle is, for the one that has it at zero.
            paint.galley(egui::pos2(place.center().x - galley.rect.center().x, top), galley, ink);
            top += size.y + gap;
        }
    });
}

/// Makes a project of each folder that was dropped. The box takes the files, when there is one.
pub fn take(ctx: &Context, has_box: bool, orders: &mut Vec<Order>) {
    let (folders, files): (Vec<_>, Vec<_>) = ctx.input(|input| {
        input.raw.dropped_files.iter().map(|file| PathBuf::from(file.path())).partition(|path| path.is_dir())
    });
    orders.extend(folders.into_iter().map(|path| {
        let path = path.display().to_string();
        Order::ask::<projects::Add>(projects::AddParams { path, name: None }, News::Begun)
    }));
    if !files.is_empty() && !has_box {
        orders.push(Order::Say(NOWHERE));
    }
}
