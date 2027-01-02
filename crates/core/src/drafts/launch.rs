//! A draft whose first prompt was sent becomes a conversation, with no client there.

use super::{
    find, key_of, private,
    queue::{choice, hand_on, head, hold, is_put_away, leave, request},
    save,
};
use crate::{
    App,
    attachments::in_background,
    error::{Error, Result, log, refuse},
    incognito, projects, references,
    router::Ctx,
    store::Tx,
    threads, turns, worktrees,
};
use api::{
    ProjectId, ThreadId,
    composer::{Input, Key, Record, Value},
    projects::Project,
    threads::{CreateParams, NewWorktree},
};

/// Makes a conversation of a draft whose first prompt was sent, once this is true.
pub fn launch(tx: &mut Tx, key: Key, sent: String) {
    tx.then(move |app| launch_now(app, key, sent));
}

fn launch_now(app: &'static App, key: Key, sent: String) {
    host::task::spawn(async move {
        let Err(error) = open(app, &key, &sent).await else { return };
        // It ended with this core, and goes with the [next](start).
        if app.ending.borrow().is_some() {
            return;
        }
        let why = error.problem().message;
        if let Error::Internal(error) = error {
            log!("draft {}: {error:?}", key.id);
        }
        // Another prompt may be first by now, which is on its own way.
        let held = app.write(|tx| match head(find(tx, key.clone())?.value.as_ref()) {
            Some(first) if first.id == sent => hold(tx, key, &why),
            _ => Ok(()),
        });
        if let Err(error) = held {
            log!("a draft could not be held: {error:?}");
        }
    });
}

async fn open(app: &'static App, key: &Key, sent: &str) -> Result<()> {
    let record = app.write(|tx| find(tx, key.clone()))?;
    let (Some(first), Some(value)) = (head(record.value.as_ref()), &record.value) else { return Ok(()) };
    let Some(choice) = choice(first).or(value.choice.as_ref().and_then(Option::as_ref)).cloned() else {
        refuse!({ "says": "draft-agent" }, "Choose an agent for this prompt, then send it again.");
    };
    // Nobody hears the answer: there is no such client.
    let ctx = Ctx { app, caller: crate::Caller::Core, client: 0 };
    let project = match value.draft.as_ref().and_then(|draft| draft.project_id) {
        Some(project) => app.read(|view| view.get::<Project>(project))?,
        None => in_background(move || projects::drafts(ctx)).await?,
    };
    if app.write(|tx| is_put_away(tx, Some(project.id)))? {
        return Ok(());
    }
    let asked = CreateParams {
        project_id: project.id,
        provider_id: choice.provider_id,
        account_id: choice.account_id,
        title: None,
        cwd: None,
        worktree: value.draft.as_ref().filter(|draft| draft.worktree).map(|_| NewWorktree::default()),
        model: choice.model,
        effort: choice.effort,
        speed: choice.speed.flatten(),
        permission_mode: Some(choice.permission_mode),
        client_request_id: None,
        preparation_id: None,
        subscribe: false,
        first: None,
        incognito: record.private_mode.is_some(),
        context: None,
    };
    threads::create(ctx, asked, None, |tx, thread| hand_over(tx, key.clone(), sent, thread)).await.map(drop)
}

/// The prompts of a draft go to its conversation, and leave from there. The rest of it stays a draft.
fn hand_over(tx: &mut Tx, draft: Key, sent: &str, thread: ThreadId) -> Result<()> {
    let mut draft = find(tx, draft)?;
    let Some(value) = draft.value.as_mut().filter(|value| head(Some(value)).is_some_and(|first| first.id == sent))
    else {
        refuse!({ "says": "draft-gone" }, "This draft was sent, or taken back, in the meantime.");
    };
    let mut queued = std::mem::take(&mut value.input.queued);
    // The first makes the conversation, and is said alone in it.
    if let Some(first) = queued.first_mut() {
        let new = request(first.id.clone(), first.choice.clone(), tx.now);
        first.request.get_or_insert(new);
    }
    hand_on(tx, &draft.key, thread, &queued)?;
    let input = Input { queued, ..Input::default() };
    let moved = Value { input, draft: None, choice: value.choice.clone(), more: Default::default() };
    let points = !references::kept(&value.input.more).is_empty();
    if value.input.text.is_empty() && value.input.attachments.is_empty() && !points {
        draft.value = None;
    }
    let empty = find(tx, key_of(thread))?;
    if let Some(client) = private::owner(tx, &draft.key)? {
        incognito::note_for(tx, thread, client);
    }
    let mut record = private::give(tx, &draft.key, empty)?;
    record.value = Some(moved);
    save(tx, &mut record)?;
    // A client is told of it before it hears of the conversation, which shows its prompts at once.
    tx.put_first();
    save(tx, &mut draft)?;
    leave(tx, thread)
}

/// The folder of a conversation went, and may come back from its branch. What waits there goes then, or stays and says
/// why.
pub(super) fn find_folder(tx: &mut Tx, thread: ThreadId) {
    tx.then(move |app| {
        host::task::spawn(async move {
            let found = worktrees::ready(app, thread, None).await;
            let told = app.write(|tx| match &found {
                Ok(_) if turns::is_free(tx, thread)? => leave(tx, thread),
                Ok(_) => Ok(()),
                // It ended with this core, and the next one [looks again](start).
                Err(_) if app.ending.borrow().is_some() => Ok(()),
                Err(why) => hold(tx, key_of(thread), &why.problem().message),
            });
            if let Err(error) = told {
                log!("what waits in {thread}: {error:?}");
            }
        });
    });
}

/// A project is archived no more: what waited in it goes.
pub fn back(tx: &mut Tx, project: ProjectId) -> Result<()> {
    go_on(tx, Some(project))?;
    let drafts = "SELECT data FROM drafts WHERE id < 'inputs/' AND data -> 'value' -> 'draft' ->> 'projectId' = ?1";
    for draft in tx.all(drafts, [project], |row| row.get::<_, String>(0))? {
        let draft = serde_json::from_str::<Record>(&draft)?;
        if let Some(first) = head(draft.value.as_ref()) {
            launch(tx, draft.key.clone(), first.id.clone());
        }
    }
    Ok(())
}

/// Has the prompts leave that wait in a project, or in any.
fn go_on(tx: &mut Tx, project: Option<ProjectId>) -> Result<()> {
    let threads = "SELECT threads.id FROM drafts CROSS JOIN threads ON threads.id = substr(drafts.id, 8)
                   WHERE drafts.id > 'inputs/' AND (?1 IS NULL OR project = ?1) AND NOT archived
                   AND json_array_length(drafts.data, '$.value.input.queued') > 0";
    tx.all(threads, [project], |row| row.get(0))?.into_iter().try_for_each(|thread| turns::pump(tx, thread))
}

/// Goes on with the drafts that were sent just before the last core stopped, and with what waited in a conversation that
/// was free by then.
pub fn start(app: &'static App) -> Result<()> {
    app.write(|tx| go_on(tx, None))?;
    let drafts =
        app.read(|view| view.all("SELECT data FROM drafts WHERE id < 'inputs/'", [], |row| row.get::<_, String>(0)))?;
    for draft in drafts {
        let draft = serde_json::from_str::<Record>(&draft)?;
        if let Some(first) = head(draft.value.as_ref()) {
            launch_now(app, draft.key, first.id.clone());
        }
    }
    Ok(())
}
