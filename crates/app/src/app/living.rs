//! The pages that agents published, live in their answers: what becomes of one, and what it asks of the window.

use super::App;
use crate::{
    link,
    shown::{Frame, Want, Which, Word, live},
    store::{News, Said},
    web::{self, Event, Site},
};
use api::{ThreadId, artifacts, messages::Part};
use egui::Context;

impl App {
    /// Does what is wanted of a page of the conversation in view.
    pub(super) fn frame(&mut self, ctx: &Context, which: Which, word: Word) -> Option<()> {
        let open = self.store.open.as_ref()?;
        let (thread, mut frame) = (open.thread, open.frames.get(&which).cloned().unwrap_or_default());
        let before = frame.clone();
        match word {
            Word::Ask if !frame.asked => {
                let Part::Artifact(file) = open.part(which.0, which.1)? else { return None };
                let (artifact_id, copy) = (file.id.clone(), artifacts::CopyParams::default());
                let asked = artifacts::ReadParams {
                    thread_id: thread,
                    message_id: which.0,
                    artifact_id,
                    view: true,
                    renew: None,
                    copy,
                };
                self.link.try_ask::<artifacts::Read>(asked, move |answer| {
                    let served = answer.map(|file| file.url).map_err(|problem| problem.message);
                    News::Framed(thread, which, served)
                });
                frame.asked = true;
            }
            Word::Ready => self.webs.run(&live::page(which, frame.runs), &live::faces(ctx)),
            Word::Failed => frame.failed = true,
            Word::Tall(tall) => frame.tall = Some(tall),
            Word::Scroll(by) => self.timeline.push(-by),
            Word::Link(url) => self.leave(ctx, url),
            // The room it had stays while it comes again.
            Word::Replay => frame = Frame { tall: frame.tall, runs: frame.runs + 1, ..Frame::default() },
            Word::Enlarge => self.large = Some(which),
            Word::Reduce => self.large = None,
            Word::Save => self.have(ctx, which, Want::Save)?,
            Word::Ask => {}
        }
        if frame != before {
            self.store.said(thread, Said::Frame(which, frame));
        }
        Some(())
    }

    /// Takes the address where the core serves a page. Why there is none is not said: its card can be opened still.
    pub(super) fn framed(&mut self, thread: ThreadId, which: Which, served: Result<String, String>) -> Option<()> {
        let open = self.store.open.as_ref().filter(|open| open.thread == thread)?;
        let mut frame = open.frames.get(&which)?.clone();
        let Part::Artifact(file) = open.part(which.0, which.1)? else { return None };
        let title = file.view.as_ref().map_or(&*file.name, |view| &view.title);
        match served.ok().zip(link::origin(&self.folder).ok()) {
            Some((address, core)) => frame.html = Some(live::host(&core, &address, title)),
            None => frame.failed = true,
        }
        self.store.said(thread, Said::Frame(which, frame));
        Some(())
    }

    /// Hears what is around such a page, or what the system says of it.
    pub(super) fn lives(&mut self, ctx: &Context, page: &str, event: &Event) -> Option<()> {
        let failed = Event::Said(web::FAILED.into());
        let event = match event {
            Event::Broke => &failed,
            // The page of the agent is all there is in it. A canvas has several, and goes on without one.
            Event::Unframed if !page.starts_with(web::DESIGNS) => &failed,
            event => event,
        };
        let _ = self.webs.hear(page, event, &mut Site::default());
        if page.starts_with(web::APPS) {
            match event {
                Event::Said(said) => self.panel.said((&self.link, &self.store), page, said),
                _ => Self::minds(ctx, page, event),
            }
            return Some(());
        }
        let mut frames = self.store.open.as_ref()?.frames.iter();
        let which = *frames.find(|(which, frame)| live::page(**which, frame.runs) == page)?.0;
        match event {
            Event::Said(said) => return self.frame(ctx, which, serde_json::from_str(said).ok()?),
            Event::Leaves(_) if self.large.is_some() => return self.frame(ctx, which, Word::Reduce),
            _ => Self::minds(ctx, page, event),
        }
        Some(())
    }

    /// Closes the pages of a conversation that is no longer there.
    pub(super) fn tidy(&mut self) {
        let frames = self.store.open.as_ref().map(|open| &open.frames);
        let is_known = |page: &str| {
            let mut frames = frames.into_iter().flatten();
            self.panel.has_page(&self.sidebar.kept.panel, page)
                || frames.any(|(which, frame)| !frame.failed && live::page(*which, frame.runs) == page)
        };
        self.webs.leave(is_known);
    }
}
