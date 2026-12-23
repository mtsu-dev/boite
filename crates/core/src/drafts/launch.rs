//! A draft whose first prompt was sent becomes a conversation, with no client there.

use super::{
    find, key_of,
    queue::{choice, head, hold, leave},
    save,
};
use crate::{
    App,
    attachments::in_background,
    error::{Error, Result, log, refuse},
    projects,
    router::Ctx,
    store::Tx,
    threads,
};
use api::{
    ThreadId,
    composer::{Input, Key, Record, Value},
    projects::Project,
    threads::{CreateParams, NewWorktree},
};

/// Makes a conversation of a draft whose first prompt was sent, once this is true.
pub fn launch(tx: &mut Tx, key: Key, sent: String) {
    tx.then(move |app| launch_now(app, key, sent));
}

fn launch_now(app: &'static App, key: Key, sent: String) {
    tokio::spawn(async move {
        let Err(error) = open(app, &key, &sent).await else { return };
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
    let record = app.read(|view| find(view, key.clone()))?;
    let (Some(first), Some(value)) = (head(record.value.as_ref()), &record.value) else { return Ok(()) };
    let Some(choice) = choice(first).or(value.choice.as_ref().and_then(Option::as_ref)).cloned() else {
        refuse!("Choose an agent for this prompt, then send it again.");
    };
    // Nobody hears the answer: there is no such client.
    let ctx = Ctx { app, caller: crate::Caller::Core, client: 0 };
    let project = match value.draft.as_ref().and_then(|draft| draft.project_id) {
        Some(project) => app.read(|view| view.get::<Project>(project))?,
        None => in_background(move || projects::drafts(ctx)).await?,
    };
    if project.archived == Some(true) {
        refuse!("{} is archived. Bring it back first.", project.name);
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
        subscribe: false,
        incognito: false,
        context: None,
    };
    threads::create(ctx, asked, None, |tx, thread| hand_over(tx, key.clone(), sent, thread)).await.map(drop)
}

/// The prompts of a draft go to its conversation, and leave from there. The rest of it stays a draft.
fn hand_over(tx: &mut Tx, draft: Key, sent: &str, thread: ThreadId) -> Result<()> {
    let mut draft = find(tx, draft)?;
    let Some(value) = draft.value.as_mut().filter(|value| head(Some(value)).is_some_and(|first| first.id == sent))
    else {
        refuse!("This draft was sent, or taken back, in the meantime.");
    };
    let queued = std::mem::take(&mut value.input.queued);
    let input = Input { queued, ..Input::default() };
    let moved = Value { input, draft: None, choice: value.choice.clone(), more: Default::default() };
    if value.input.text.is_empty() && value.input.attachments.is_empty() {
        draft.value = None;
    }
    let mut record = find(tx, key_of(thread))?;
    record.value = Some(moved);
    save(tx, &mut record)?;
    save(tx, &mut draft)?;
    leave(tx, thread)
}

/// Goes on with the drafts that were sent just before the last core stopped.
pub fn start(app: &'static App) -> Result<()> {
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
