//! A file of a conversation that a person wants: asked of the core, fetched away from the window, then opened, shown in
//! its folder or heard.

use super::App;
use crate::{
    link, outside,
    pictures::picture_name,
    plan,
    shown::{Held, Player, Source, Step, VIEWS, Want, Which, fetched, film},
    store::{News, Said},
};
use api::{ThreadId, artifacts, attachments, files, messages::Part, messages::PartParams};
use base64::{Engine, prelude::BASE64_STANDARD};
use egui::{ColorImage, Context};
use std::path::PathBuf;

const PAGE: &str = "text/html";

impl App {
    /// Does what a person wants of a file of the conversation in view.
    pub(super) fn have(&mut self, ctx: &Context, which: Which, want: Want) -> Option<()> {
        if let Some(player) = self.player.as_ref().filter(|player| player.of == which) {
            let heard = match want {
                Want::Play => player.turn(),
                Want::From(second) => player.to(second),
                _ => false,
            };
            if heard {
                return Some(());
            }
        }
        let open = self.store.open.as_ref()?;
        let (thread, held) = (open.thread, open.files.get(&which));
        let (part, message) = (open.part(which.0, which.1)?, which.0);
        let view = VIEWS && matches!(part, Part::Artifact(file) if want == Want::Open && file.mime_type == PAGE);
        if want == Want::Film
            && let Some(path) = film::there(&self.folder, which, kind(part).unwrap_or_default())
        {
            film::came(ctx, which, Ok(path));
            return Some(());
        }
        match held {
            // A film that is being saved is fetched for itself.
            Some(Held::Coming(_)) if want != Want::Film => return None,
            Some(Held::There(path))
                if want != Want::Keep && !view && (path.exists() || want.leaves() && outside::keeps(path)) =>
            {
                let path = path.clone();
                return self.had(ctx, thread, which, want, Step::There(path));
            }
            _ => {}
        }
        let stays = view && matches!(held, Some(Held::There(_)));
        let then = move |answer: Result<Source, api::Problem>| {
            News::Fetched(thread, which, want, answer.map(Step::Given).map_err(|problem| problem.message))
        };
        if let Some(plan) = plan::of(part) {
            let whole = Step::Given(Source::Whole(BASE64_STANDARD.encode(plan)));
            self.store.said(thread, Said::File(which, Some(Held::Coming(0))));
            if want != Want::Keep {
                return self.had(ctx, thread, which, want, whole);
            }
            let params = files::ListParams { thread_id: thread, path: String::new() };
            self.link.try_ask::<files::List>(params, move |answer| {
                let names = answer.map(|entries| Step::Taken(entries.into_iter().map(|entry| entry.name).collect()));
                News::Fetched(thread, which, want, names.map_err(|problem| problem.message))
            });
            return Some(());
        }
        let copy = artifacts::CopyParams { preview_max: None, ticket: Some(true) };
        match part {
            Part::Artifact(file) => {
                let (thread_id, artifact_id) = (thread, file.id.clone());
                let asked =
                    artifacts::ReadParams { thread_id, message_id: message, artifact_id, view, renew: None, copy };
                self.link.try_ask::<artifacts::Read>(asked, move |answer| {
                    then(answer.map(|file| if view { Source::Page(file.url) } else { Source::Address(file.url) }))
                });
            }
            Part::File(_) | Part::Image(_) => {
                let part = PartParams { thread_id: thread, message_id: message, part_index: which.1 };
                let asked = attachments::ReadParams { copy, ..part.into() };
                self.link.try_ask::<attachments::Read>(asked, move |answer| {
                    then(answer.map(|bytes| bytes.url.map_or(Source::Whole(bytes.data), Source::Address)))
                });
            }
            _ => return None,
        }
        if !stays && want != Want::Film {
            self.store.said(thread, Said::File(which, Some(Held::Coming(0))));
        }
        Some(())
    }

    /// Goes on with a file that the core gave, or that is here now.
    pub(super) fn had(&mut self, ctx: &Context, thread: ThreadId, which: Which, want: Want, step: Step) -> Option<()> {
        let open = self.store.open.as_ref().filter(|open| open.thread == thread);
        if want == Want::Film {
            return self.plays(ctx, open?.part(which.0, which.1)?, (thread, which), step);
        }
        let saved = open.and_then(|open| open.files.get(&which)).filter(|held| matches!(held, Held::There(_))).cloned();
        let held = match step {
            Step::Given(Source::Page(address)) => {
                self.browse(ctx, &address);
                saved
            }
            Step::Given(source) => {
                let source = source.by(&self.link);
                let (folder, name) = (self.folder.clone(), name(self.store.open.as_ref()?.part(which.0, which.1)?));
                let tell = self.link.tells();
                self.link.later(move || async move {
                    let told = |came| tell(News::Said(thread, Said::File(which, Some(Held::Coming(came)))));
                    let step = match link::address(&folder) {
                        Ok(core) => {
                            fetched(&core, &source, &name, want, &told).await.map_err(|error| error.to_string())
                        }
                        Err(problem) => Err(problem.message),
                    };
                    News::Fetched(thread, which, want, step)
                });
                return Some(());
            }
            Step::Taken(names) => {
                let text = plan::of(self.store.open.as_ref()?.part(which.0, which.1)?)?.to_string();
                let path = plan::file(&text, &names);
                let params = files::WriteParams { thread_id: thread, path: path.clone(), text, only_new: true };
                self.link.try_ask::<files::Write>(params, move |answer| {
                    let step = match answer {
                        Ok(_) => Ok(Step::There(path.into())),
                        // The list does not say all that is there, and it is of a while ago.
                        Err(problem) if files::is_taken(&problem) => Ok(Step::Taken([names, vec![path]].concat())),
                        Err(problem) => Err(problem.message),
                    };
                    News::Fetched(thread, which, want, step)
                });
                return Some(());
            }
            Step::There(path) => {
                self.reach(thread, which, want, path.clone());
                if let Some(viewer) = self.looked.as_mut().filter(|_| want == Want::Save) {
                    viewer.tell(ctx, self.words, Ok(false));
                }
                Some(Held::There(path))
            }
            Step::Sound(bytes) => {
                if self.shown.thread() == Some(thread) {
                    self.player = Some(Player::new(ctx, which, bytes, want.second()));
                }
                saved
            }
        };
        self.store.said(thread, Said::File(which, held));
        Some(())
    }

    /// Goes on with a film that the core gave, or that is here now.
    fn plays(&self, ctx: &Context, part: &Part, (thread, which): (ThreadId, Which), step: Step) -> Option<()> {
        match step {
            Step::There(path) => film::came(ctx, which, Ok(path)),
            Step::Given(source) => {
                let source = source.by(&self.link);
                let (folder, kind, ctx) =
                    (self.folder.clone(), kind(part).unwrap_or_default().to_string(), ctx.clone());
                self.link.later(move || async move {
                    let told = |came| film::comes(&ctx, which, came);
                    let came = match link::address(&folder) {
                        Ok(core) => {
                            let came = film::brought(&folder, (which, &kind), (&core, &source), &told).await;
                            came.map_err(|error| error.to_string())
                        }
                        Err(problem) => Err(problem.message),
                    };
                    News::Fetched(thread, which, Want::Film, came.map(Step::There))
                });
            }
            Step::Taken(_) | Step::Sound(_) => {}
        }
        Some(())
    }

    /// Has the core serve a page that an answer has in its text.
    pub(super) fn page(&self, html: String) {
        self.link.ask::<artifacts::Block>(artifacts::BlockParams { html }, |page| News::Page(page.url));
    }

    /// Opens a page of the core in the browser of the person.
    pub(super) fn browse(&mut self, ctx: &Context, address: &str) {
        match link::origin(&self.folder) {
            Ok(core) => ctx.open_url(egui::OpenUrl::new_tab(format!("{core}{}", self.link.path(address)))),
            Err(problem) => self.store.problems.say(problem.message),
        }
    }

    /// Goes on with a picture that was asked for as it was made.
    pub(super) fn taken(&mut self, ctx: &Context, taken: Result<Option<ColorImage>, String>) {
        let copied = taken.map(|image| {
            let copies = image.is_some();
            image.into_iter().for_each(|image| ctx.copy_image(image));
            copies
        });
        match (&mut self.looked, copied) {
            (Some(viewer), copied) => viewer.tell(ctx, self.words, copied),
            (None, Err(why)) => self.store.problems.say(why),
            (None, Ok(_)) => {}
        }
    }

    /// A file that is on this machine.
    fn reach(&self, thread: ThreadId, which: Which, want: Want, path: PathBuf) {
        match want {
            Want::Open => outside::open(&self.link, self.words, path),
            Want::Show => outside::show(&self.link, self.words, path),
            Want::Send => outside::sends(&path),
            Want::Save | Want::Keep | Want::Film => {}
            Want::Play | Want::From(_) => self.link.aside(move || {
                let sound = crate::shown::read(&path).map(Step::Sound).map_err(|error| error.to_string());
                News::Fetched(thread, which, want, sound)
            }),
        }
    }
}

/// What the core says that a file is.
fn kind(part: &Part) -> Option<&str> {
    match part {
        Part::Artifact(file) => Some(&file.mime_type),
        Part::File(file) => Some(&file.mime_type),
        _ => None,
    }
}

/// What a file is saved as.
fn name(part: &Part) -> String {
    if let Some(plan) = plan::of(part) {
        return plan::file(plan, &[]);
    }
    let (name, kind) = match part {
        Part::Artifact(file) => return file.name.clone(),
        Part::File(file) => (&file.name, &*file.mime_type),
        Part::Image(image) => return picture_name(image.alt.as_deref(), &image.mime_type),
        _ => return String::new(),
    };
    let is_picture = kind.starts_with("image/");
    match name {
        Some(name) if std::path::Path::new(name).extension().is_some() => name.clone(),
        name if is_picture => picture_name(name.as_deref(), kind),
        // Many a text is known by a name without an ending.
        Some(name) if kind.starts_with("text/") || kind == "application/octet-stream" => name.clone(),
        name => {
            let ending = kind.rsplit(['/', '+']).next().unwrap_or_default();
            let ending = if ending == "plain" { "txt" } else { ending };
            format!("{}.{ending}", name.as_deref().unwrap_or("file"))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::words::Words;
    use api::MessageId;
    use std::time::Duration;

    #[test]
    fn a_film_that_comes_after_its_private_conversation_was_left_leaves_no_file() {
        let folder = std::env::temp_dir().join(format!("boite-late-film-{}", std::process::id()));
        let (ctx, thread) = (Context::default(), ThreadId::new());
        let runtime = tokio::runtime::Builder::new_current_thread().build().unwrap();
        let source = Source::Whole("V2hhdCBpdCBzaG93cw==".into());
        // No core answers there, and no conversation is open.
        let mut app = App::new(&ctx, folder.clone(), Words::of("en")).unwrap();
        for private in [true, false] {
            let which = (MessageId::new(), 0);
            film::asked(&ctx, which);
            film::leave(&ctx, private.then_some(&*folder));
            let path = runtime.block_on(film::brought(&folder, (which, "video/mp4"), ("", &source), &|_| {})).unwrap();
            app.hear(&ctx, News::Fetched(thread, which, Want::Film, Ok(Step::There(path.clone()))));
            let goes = (0..200).any(|_| {
                std::thread::sleep(Duration::from_millis(if private { 25 } else { 1 }));
                !path.exists()
            });
            assert_eq!(goes, private);
        }
        drop(app);
        let _ = std::fs::remove_dir_all(folder);
    }
}
