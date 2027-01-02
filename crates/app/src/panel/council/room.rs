//! What was said in a council, as a conversation reads: a line between the rounds, each answer whole with its score,
//! whom it answers, then the table of scores.

use super::at;
use crate::{
    app::View,
    markdown::{self, Tier},
    panel::page::{END, INSET, Rows},
    sheet::{Setter, Sheet, Sign, meta},
    texts::{Text, YOU},
    theme::{Face, RADIUS_BUBBLE, RADIUS_MD, TEXT_BODY, TEXT_META, Theme, icon},
    words::Words,
};
use api::council::{AUTHOR, Council, OWNER, Post, SYSTEM};
use egui::{
    Align, Align2, Color32, Rect, pos2,
    text::{LayoutJob, TextWrapping},
    vec2,
};
use std::{
    collections::{HashMap, HashSet},
    rc::Rc,
};

pub const ROUND: Text = Text("Round {}", "Tour {}");
const DIVIDER: Text = Text("Round {} · each reviews alone", "Tour {} · chacun relit seul");
const NEXT_ROUND: Text = Text("For the next round", "Pour le prochain tour");
const TO_ONE: Text = Text("To {} only", "À {} uniquement");
const REPLY_TO: Text = Text("In reply to {}", "En réponse à {}");
const CONVERSATION: Text = Text("The conversation", "La conversation");
/// Who wrote the last post of a debate from before there were councils.
const SUMMARY: &str = "summary";
const SUMMED_UP: Text = Text("Summary", "Résumé");
const REVIEW: Text = Text("Council review", "Revue du conseil");
const ROUNDS: Text = Text("Rounds: {}", "Tours\u{a0}: {}");
const DELEGATE: Text = Text("Delegate", "Délégué");
const NO_SCORE: Text = Text("no score", "pas de note");
/// How much of the words that a post answers stands over it.
const EXCERPT: usize = 140;

/// The texts of the posts, kept as they were laid out: for a width, with these colours, in this language.
pub type Bodies = HashMap<String, ((u32, u64, usize), Rc<Sheet>)>;

fn score(words: &Words, score: Option<&Option<f64>>) -> String {
    score.copied().flatten().map_or_else(|| words.say(NO_SCORE).into(), |score| format!("{score}/10"))
}

/// The answer whole, and what is worth knowing over it.
pub fn lay(rows: &mut Rows, view: &View, (council, posts): (&Council, &[Post]), bodies: &mut Bodies) {
    let words = rows.set.words;
    let mut round = None;
    for post in posts {
        if round.replace(post.round) != Some(post.round) {
            let name = match post.round {
                next if next > council.round => words.say(NEXT_ROUND).to_string(),
                old if council.legacy => words.fill(ROUND, old),
                now => words.fill(DIVIDER, now),
            };
            divider(rows, &name);
        }
        if post.author == SYSTEM {
            let text = words.kept(&post.text);
            let mut said =
                LayoutJob::single_section(text.clone(), Theme::text(Face::Text, TEXT_META, rows.set.theme.subtle));
            said.wrap = TextWrapping::wrap_at_width(rows.wide - 2.0 * INSET);
            said.halign = Align::Center;
            let (mut sheet, said) = (Sheet::default(), rows.set.job(said));
            sheet.told(
                Rect::from_min_size(pos2(INSET, 4.0), vec2(rows.wide - 2.0 * INSET, said.size().y)),
                &*text,
                false,
            );
            sheet.mark(Align2::LEFT_TOP, pos2(rows.wide / 2.0, 4.0), said);
            sheet.size.y += 8.0;
            rows.named(&post.id, sheet);
        } else {
            one(rows, view, (council, posts, post), bodies);
        }
    }
    if council.rounds_done > 0 && !council.legacy {
        let width = rows.wide - 2.0 * END - 24.0;
        let said = prose(rows.set, &table(words, council), width);
        let mut sheet = Sheet::default();
        let card = Rect::from_min_size(pos2(END, 14.0), vec2(width + 24.0, said.size.y + 24.0));
        sheet.fill(card, RADIUS_MD, Color32::TRANSPARENT, rows.set.theme.border);
        sheet.place(&said, card.min.to_vec2() + vec2(12.0, 12.0));
        sheet.size.y += 8.0;
        rows.named("table", sheet);
    }
}

fn divider(rows: &mut Rows, name: &str) {
    let (mut sheet, theme) = (Sheet::default(), rows.set.theme);
    let said = meta(rows.set, name, theme.muted);
    let half = said.size().x / 2.0 + 8.0;
    let (middle, y) = (rows.wide / 2.0, 20.0);
    for (from, to) in [(END, middle - half), (middle + half, rows.wide - END)] {
        sheet.fill(
            Rect::from_min_max(pos2(from, y), pos2(to.max(from), y + 1.0)),
            0,
            theme.border,
            Color32::TRANSPARENT,
        );
    }
    sheet.told(Rect::from_center_size(pos2(middle, y), said.size()), name, false);
    sheet.mark(Align2::CENTER_CENTER, pos2(middle, y), said);
    sheet.size.y = 36.0;
    rows.named(name, sheet);
}

fn name<'a>(words: &Words, council: &'a Council, author: &'a str) -> &'a str {
    match author {
        OWNER => words.say(YOU),
        AUTHOR => words.say(CONVERSATION),
        SUMMARY => words.say(SUMMED_UP),
        id => council.members.iter().find(|member| member.id == id).map_or(id, |member| &member.name),
    }
}

fn one(rows: &mut Rows, view: &View, (council, posts, post): (&Council, &[Post], &Post), bodies: &mut Bodies) {
    let (set, width) = (rows.set, rows.wide - INSET - END);
    let (theme, words) = (set.theme, set.words);
    let member = council.members.iter().find(|member| member.id == post.author);
    let mut sheet = Sheet::default();
    let middle = 16.0;
    match member {
        Some(member) => {
            let provider = view.store.provider(&member.provider_id).map_or(&*member.name, |known| &known.name);
            sheet.sign(pos2(20.0, middle), Sign::Agent(member.provider_id.clone(), provider.into()));
        }
        None => {
            let mark = if post.author == OWNER { icon::PENCIL } else { icon::COUNCIL };
            sheet.mark(Align2::CENTER_CENTER, pos2(20.0, middle), set.icon(mark, 14.0, theme.muted));
        }
    }
    let who = name(words, council, &post.author);
    let scored = member.filter(|_| !council.legacy);
    let scored = scored.map(|member| score(words, member.scores.get((post.round as usize).wrapping_sub(1))));
    let more: Vec<_> = scored.into_iter().chain([words.clock(post.created_at)]).collect();
    let more = more.join(" · ");
    let after = meta(set, &more, theme.muted);
    let title = set.line(who, Theme::text(Face::Title, TEXT_META, theme.foreground), width - after.size().x - 8.0);
    let line = Rect::from_min_size(pos2(INSET, middle - 10.0), vec2(width, 20.0));
    sheet.told(line, format!("{who}, {more}"), false);
    let end = INSET + title.size().x + 8.0;
    sheet.mark(Align2::LEFT_CENTER, pos2(INSET, middle), title);
    sheet.mark(Align2::LEFT_CENTER, pos2(end, middle), after);
    let mut top = middle + 13.0;
    if let Some(to) = post.to.as_deref().filter(|_| post.author == OWNER) {
        let to = words.fill(TO_ONE, name(words, council, to));
        let said = set.line(&to, Theme::text(Face::Medium, TEXT_META, theme.muted), width - 16.0);
        let pill = Rect::from_min_size(pos2(INSET, top), said.size() + vec2(16.0, 4.0));
        sheet.fill(pill, RADIUS_BUBBLE, theme.active, Color32::TRANSPARENT);
        sheet.told(pill, to, false);
        sheet.mark(Align2::CENTER_CENTER, pill.center(), said);
        top = pill.bottom() + 5.0;
    }
    if let Some(asked) = post.in_reply_to.as_ref().and_then(|id| posts.iter().find(|post| post.id == *id)) {
        let excerpt: String =
            asked.text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(EXCERPT).collect();
        let to = format!("{} · {excerpt}", words.fill(REPLY_TO, name(words, council, &asked.author)));
        let said = set.line(&to, Theme::text(Face::Text, TEXT_META, theme.muted), width);
        sheet.told(Rect::from_min_size(pos2(INSET, top), said.size()), to, true);
        top += said.size().y + 4.0;
        sheet.mark(Align2::LEFT_TOP, pos2(INSET, top - said.size().y - 4.0), said);
    }
    sheet.part(body(set, council, post, width, bodies), vec2(INSET, top));
    sheet.size.y += 14.0;
    rows.named(&post.id, sheet);
}

/// What a post says, laid out once: what is said never changes.
fn body(set: &Setter, council: &Council, post: &Post, width: f32, bodies: &mut Bodies) -> Rc<Sheet> {
    let number = set.number();
    let now = (width.to_bits(), number.0, number.1);
    if let Some((_, known)) = bodies.get(&post.id).filter(|(was, _)| *was == now) {
        return known.clone();
    }
    let sheet = if post.author == OWNER { own(set, council, &post.text, width) } else { prose(set, &post.text, width) };
    bodies.entry(post.id.clone()).insert_entry((now, Rc::new(sheet))).get().1.clone()
}

/// The words of the person as they were written, those they name in bold.
fn own(set: &Setter, council: &Council, text: &str, width: f32) -> Sheet {
    let (mut job, ink) = (LayoutJob::default(), set.theme.foreground);
    let mut from = 0;
    for (at, _) in at::named(text, &council.members) {
        job.append(&text[from..at.start], 0.0, Theme::text(Face::Text, TEXT_BODY, ink));
        job.append(&text[at.clone()], 0.0, Theme::text(Face::Title, TEXT_BODY, ink));
        from = at.end;
    }
    job.append(&text[from..], 0.0, Theme::text(Face::Text, TEXT_BODY, ink));
    job.wrap = TextWrapping::wrap_at_width(width);
    let mut sheet = Sheet::default();
    sheet.text(pos2(0.0, 0.0), set.job(job));
    sheet
}

/// As in an answer, at the size of the panel.
fn prose(set: &Setter, text: &str, width: f32) -> Sheet {
    let told = markdown::Told {
        from: None,
        folds: &HashSet::new(),
        streams: false,
        begins: false,
        tier: Tier::Plan,
        files: true,
    };
    markdown::answer(set, text, width, set.theme.foreground, &mut Vec::new(), Some(&told))
}

/// The scores as `Council::table` writes them for a pull request, in the words of the person.
fn table(words: &Words, council: &Council) -> String {
    let line = |cells: Vec<String>| format!("| {} |\n", cells.join(" | "));
    let rounds = 0..council.rounds_done as usize;
    let head = rounds.clone().map(|round| words.fill(ROUND, round + 1));
    let mut table = format!("## {}\n\n{}\n\n", words.say(REVIEW), words.fill(ROUNDS, council.rounds_done));
    table += &line([words.say(DELEGATE).into()].into_iter().chain(head).collect());
    table += &line(vec!["---".into(); rounds.len() + 1]);
    for member in &council.members {
        let scores = rounds.clone().map(|round| score(words, member.scores.get(round)));
        table += &line([member.label().replace('|', "\\|")].into_iter().chain(scores).collect());
    }
    table
}
