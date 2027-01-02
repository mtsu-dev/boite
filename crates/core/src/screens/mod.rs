//! On BoiteOS the programs that an agent starts have a screen of their own, which its person watches live in the Screen
//! panel, and where they take the mouse and the keyboard.
//!
//! The system says [which screens there are](heard), for which conversation. It films one only while somebody
//! [looks](view): this core opens one view of each screen, and all who watch share it. What a person types is told to
//! the system, and neither logged nor kept.

mod hand;
mod pictures;
mod view;

use crate::{
    App, boiteos,
    error::{Result, log, refuse},
    hub::ClientId,
    reel::Roll,
    router::{Ctx, Routes, in_turn},
    store::Tx,
};
use api::{
    Audience::Watchers,
    DONE, Done, ThreadId, Time,
    mobiles::Picture,
    screens::{
        Changed, Film, HandParams, Input, InputParams, List, MOST, Playing, Release, Screen, ScreenId, ScreenParams,
        Shows, Stream, StreamParams, Take, Taken,
    },
    threads::{Thread, ThreadParams},
};
use hand::Hand;
use parking_lot::Mutex;
use serde::Deserialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::time::sleep;
use view::View;

/// How long a failure is told before the next request tries again.
const SULKS: Duration = Duration::from_secs(15);
/// What the system says of a hand may be from before it was taken.
const SETTLES: Duration = Duration::from_secs(2);
/// How long the programs are still there after the system stops answering, as it does for a moment when it starts again.
/// It is called again 1, 3, 7 and 15 seconds after.
const AWAY: Duration = Duration::from_secs(17);

#[derive(Default)]
pub struct Screens(Mutex<All>);

#[derive(Default)]
struct All {
    /// As the system says them.
    there: Vec<There>,
    /// Those that somebody watches, or did a moment ago.
    views: HashMap<ScreenId, Arc<View>>,
    /// Since when it does not answer.
    lost: Option<Instant>,
}

/// A screen that is there, for a conversation of this core or of another.
struct There {
    thread: ThreadId,
    screen: Screen,
    /// Somebody has its mouse and its keyboard.
    is_held: bool,
}

/// The same, as the system writes it.
#[derive(Deserialize)]
struct Written {
    id: ScreenId,
    boite_thread: Option<String>,
    title: String,
    width: u32,
    height: u32,
    since_ms: i64,
    held: bool,
}

pub fn routes(routes: &mut Routes) {
    routes.call::<List, _>(list);
    routes.call::<Stream, _>(stream);
    routes.call::<Take, _>(take);
    routes.call::<Input, _>(|ctx, asked| in_turn(input(ctx, asked)));
    routes.call::<Release, _>(|ctx, asked| in_turn(release(ctx, asked)));
}

pub fn start(app: &'static App) {
    let Some(socket) = boiteos::socket() else { return };
    boiteos::watch(socket, "screen", move |news| {
        let there = match news {
            boiteos::News::Open(_) => return,
            boiteos::News::Said(mut said) => match said.get_mut("screens").map(Value::take) {
                Some(Value::Array(all)) => all.into_iter().filter_map(written).collect(),
                _ => return,
            },
            boiteos::News::Lost => return lost(app),
        };
        change(app, |tx| heard(tx, there));
    });
}

fn change(app: &'static App, does: impl FnOnce(&mut Tx)) {
    let done = app.write(|tx| {
        does(tx);
        Ok(())
    });
    if let Err(error) = done {
        log!("the screens of the programs: {error:?}");
    }
}

/// The system says nothing any more, which is no end of its programs: whoever watches one is told why it does not show.
fn lost(app: &'static App) {
    let since = Instant::now();
    {
        let mut all = app.screens.0.lock();
        all.views.values().for_each(|view| view.film.end(Some(boiteos::SILENT.into())));
        if all.lost.is_some() || all.there.is_empty() {
            return;
        }
        all.lost = Some(since);
    }
    host::task::spawn(async move {
        sleep(AWAY).await;
        change(app, |tx| {
            let is_lost = tx.app.screens.0.lock().lost == Some(since);
            if is_lost {
                heard(tx, vec![]);
            }
        });
    });
}

/// One that is for no conversation is nobody's here.
fn written(said: Value) -> Option<There> {
    let said = serde_json::from_value::<Written>(said).inspect_err(|error| log!("a screen makes no sense: {error}"));
    let Written { id, boite_thread, title, width, height, since_ms, held } = said.ok()?;
    let screen = Screen { id, title, width, height, since: Time(since_ms), hand: None };
    Some(There { thread: boite_thread?.parse().ok()?, screen, is_held: held })
}

/// These are all the screens now.
fn heard(tx: &mut Tx, there: Vec<There>) {
    let mut all = tx.app.screens.0.lock();
    let is_back = all.lost.take().is_some();
    let mut before: HashMap<ThreadId, Vec<Screen>> = HashMap::new();
    for thread in all.there.iter().chain(&there).map(|one| one.thread) {
        before.entry(thread).or_insert_with(|| all.of(thread));
    }
    for old in all.there.iter().filter(|old| old.is_held) {
        let new = there.iter().find(|new| new.screen.id == old.screen.id);
        // The system takes back a hand that does nothing for long.
        if let (Some(There { is_held: false, .. }), Some(view)) = (new, all.views.get(&old.screen.id)) {
            view.hand.lock().take_if(|hand| hand.since.elapsed() > SETTLES);
        }
    }
    all.views.retain(|id, view| {
        let is_there = there.iter().any(|one| one.screen.id == *id);
        if !is_there {
            view.film.end(None);
        }
        // What failed while the system was away is tried again at once.
        is_there && !(is_back && view.film.ended().is_some())
    });
    all.there = there;
    // Whoever reads that the system is away is told that it is back, with the same programs or not.
    before.retain(|thread, before| is_back || all.of(*thread) != *before);
    drop(all);
    before.into_keys().for_each(|thread| tell(tx, thread));
}

impl All {
    /// The screens of a conversation, the oldest first.
    fn of(&self, thread: ThreadId) -> Vec<Screen> {
        let there = self.there.iter().filter(|one| one.thread == thread);
        let hand = |id| self.views.get(id)?.hand.lock().as_ref().map(|hand: &Hand| hand.id.clone());
        let mut all: Vec<_> = there.map(|one| Screen { hand: hand(&one.screen.id), ..one.screen.clone() }).collect();
        all.sort_by_key(|screen| screen.since);
        all
    }

    fn has(&self, thread: ThreadId, id: &ScreenId) -> bool {
        self.there.iter().any(|one| one.thread == thread && one.screen.id == *id)
    }
}

/// Says which screens a conversation has now.
fn tell(tx: &mut Tx, thread_id: ThreadId) {
    let screens = tx.app.screens.0.lock().of(thread_id);
    tx.emit(&Changed { thread_id, screens });
}

/// A screen is only shown in its own conversation, to whoever follows it.
fn check(ctx: Ctx, thread_id: ThreadId) -> Result<()> {
    if ctx.app.read(|view| view.get::<Thread>(thread_id))?.archived {
        refuse!({ "threadId": thread_id }, "the Screen panel needs an active conversation");
    }
    if ctx.caller.is_guest() && !ctx.app.hub.lock().watches(ctx.client, Watchers(thread_id)) {
        refuse!({ "threadId": thread_id }, "subscribe to the conversation before using its Screen panel");
    }
    Ok(())
}

async fn list(ctx: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Shows> {
    check(ctx, thread_id)?;
    Ok(Shows { screens: ctx.app.screens.0.lock().of(thread_id) })
}

/// The view of a screen, which opens unless it is there already or just failed. There is none once the program is over.
fn watched(app: &'static App, thread: ThreadId, id: &ScreenId) -> Option<Arc<View>> {
    let mut all = app.screens.0.lock();
    if !all.has(thread, id) {
        return None;
    }
    if let Some(view) = all.views.get(id) {
        let has_sulked = |end: &crate::reel::End| end.at.elapsed() >= SULKS;
        if !view.film.reel.borrow().end.as_ref().is_some_and(has_sulked) {
            view.film.asked.now(Duration::ZERO);
            return Some(view.clone());
        }
    }
    let view = View::open(app, thread, id.clone());
    all.views.insert(id.clone(), view.clone());
    Some(view)
}

async fn stream(ctx: Ctx, asked: StreamParams) -> Result<Film> {
    check(ctx, asked.thread_id)?;
    let Some(view) = watched(ctx.app, asked.thread_id, &asked.screen_id) else {
        let (screen_id, state) = (asked.screen_id, Playing::Ended);
        return Ok(Film { screen_id, state, reason: None, picture: None, chunks: vec![] });
    };
    view.looks(ctx.client);
    let roll = if asked.pictures == Some(true) { view.pictures().await } else { view.film.clone() };
    roll.wait(asked.after.as_ref()).await;
    Ok(film(&ctx.app.screens, &roll, asked))
}

/// What the roll has for this client.
fn film(screens: &Screens, roll: &Roll, asked: StreamParams) -> Film {
    let StreamParams { thread_id, screen_id, pictures, after } = asked;
    let told = |state, reason| Film { screen_id: screen_id.clone(), state, reason, picture: None, chunks: vec![] };
    if let Some(end) = roll.ended() {
        // The film of a program can be over before the program is, and then there is another one later.
        let is_there = screens.0.lock().has(thread_id, &screen_id);
        return told(if is_there { Playing::Failed } else { Playing::Ended }, end.why.filter(|_| is_there));
    }
    let reel = roll.reel.borrow();
    // Who plays no film may have asked before there was one to make pictures of. The next question gets them.
    let is_shown = |picture: &Picture| pictures != Some(true) || picture.codec == view::JPEG;
    let Some(picture) = reel.picture().filter(is_shown) else { return told(Playing::Starting, None) };
    let chunks = reel.news(after.as_ref()).cloned().collect();
    Film { picture: Some(picture), chunks, ..told(Playing::Live, None) }
}

async fn take(ctx: Ctx, asked: ScreenParams) -> Result<Taken> {
    let (app, thread, id) = (ctx.app, asked.thread_id, asked.screen_id);
    check(ctx, thread)?;
    let view = app.screens.0.lock().views.get(&id).filter(|view| view.thread == thread && view.is_live()).cloned();
    let Some(view) = view else {
        refuse!({ "screenId": id }, "this screen shows nothing yet; its mouse and its keyboard are taken once it does");
    };
    let taken = app.write(|tx| {
        let taken = view.take(ctx.client);
        tell(tx, thread);
        Ok(taken)
    })?;
    hand::keep(app, ctx.client, view, taken.clone());
    Ok(Taken { hand: taken })
}

async fn input(ctx: Ctx, asked: InputParams) -> Result<Done> {
    let InputParams { with: HandParams { thread_id, screen_id, hand }, inputs } = asked;
    check(ctx, thread_id)?;
    if !(1..=MOST).contains(&inputs.len()) {
        refuse!("inputs must be 1 to {MOST} things that a mouse or a keyboard does");
    }
    if let Some(wrong) = inputs.iter().find_map(|act| act.check().err()) {
        refuse!("{wrong}");
    }
    let view = ctx.app.screens.0.lock().views.get(&screen_id).filter(|view| view.thread == thread_id).cloned();
    if !view.is_some_and(|view| view.act(ctx.client, &hand, &inputs)) {
        refuse!({ "screenId": screen_id }, "the mouse and the keyboard of this screen are not yours any more");
    }
    Ok(DONE)
}

async fn release(ctx: Ctx, asked: HandParams) -> Result<Done> {
    check(ctx, asked.thread_id)?;
    let view = ctx.app.screens.0.lock().views.get(&asked.screen_id).cloned();
    if let Some(view) = view.filter(|view| view.thread == asked.thread_id) {
        give_back(ctx.app, &view, ctx.client, &asked.hand)?;
    }
    Ok(DONE)
}

/// Whoever had this hand only watches now.
fn give_back(app: &'static App, view: &View, client: ClientId, hand: &str) -> Result<()> {
    app.write(|tx| {
        if view.give_back(client, hand) {
            tell(tx, view.thread);
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc::channel, thread};

    /// The end of a play comes as a list and as the end of its film, at once.
    #[test]
    fn a_client_told_of_an_end_stops_nobody_who_ends_a_film() {
        let (screens, roll) = (Arc::new(Screens::default()), Arc::new(Roll::default()));
        roll.end(None);
        let screen_id = "a:1".parse().unwrap();
        let asked = StreamParams { thread_id: ThreadId::new(), screen_id, pictures: None, after: None };
        let heard = screens.0.lock();
        let told = thread::spawn({
            let (screens, roll) = (screens.clone(), roll.clone());
            move || film(&screens, &roll, asked).state
        });
        // It waits for the screens by now.
        thread::sleep(Duration::from_millis(200));
        let (ends, ended) = channel();
        thread::spawn(move || {
            roll.end(None);
            ends.send(()).unwrap();
        });
        let ended = ended.recv_timeout(Duration::from_secs(5));
        drop(heard);
        assert!(ended.is_ok(), "both wait for ever");
        assert_eq!(told.join().unwrap(), Playing::Ended);
    }

    /// A film that is slow to start comes after nobody waits for it any more.
    #[test]
    fn a_client_that_plays_no_film_is_never_given_one() {
        let (screens, roll) = (Screens::default(), Roll::default());
        let size = api::mobiles::Size { width: 320, height: 180 };
        roll.reel.send_modify(|reel| {
            reel.screen = Some(size);
            reel.begin(size, None);
            reel.add(true, 7, &[0, 0, 0, 1, 0x67, 0x42, 0xc0, 0x1f, 0, 0, 0, 1, 0x65, 9]);
        });
        let told = |pictures| {
            let screen_id = "a:1".parse().unwrap();
            film(&screens, &roll, StreamParams { thread_id: ThreadId::new(), screen_id, pictures, after: None }).state
        };
        assert_eq!([None, Some(true)].map(told), [Playing::Live, Playing::Starting]);
    }
}
