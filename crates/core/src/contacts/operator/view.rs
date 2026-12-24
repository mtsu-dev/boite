//! What the Operator reads before it acts: all that waits, who the contacts are, and where work may start.

use super::check;
use crate::{
    contacts::{elsewhere, flags, list, reach, relations, repository, requests, shown},
    error::Result,
    group,
    router::Ctx,
    store::View,
};
use api::{
    contacts::{Contact, Neighbour, See, Switchboard, Workplace},
    projects::Project,
    threads::ThreadParams,
};
use std::path::Path;

pub async fn see(Ctx { app, .. }: Ctx, ThreadParams { thread_id }: ThreadParams) -> Result<Switchboard> {
    let (projects, seen) = app.read(|view| {
        check::<See>(view, thread_id)?;
        Ok((view.rows::<Project>("WHERE NOT coalesce(data ->> 'archived', 0) ORDER BY rowid", [])?, look(view)?))
    })?;
    // Read from the files of Git, which the others do not wait for.
    let projects = projects.into_iter().map(|Project { id, name, path, .. }| Workplace {
        id: id.to_string(),
        name,
        git_remote: repository::remote(Path::new(&path)),
    });
    Ok(Switchboard { projects: projects.collect(), ..seen })
}

fn look(view: &View) -> Result<Switchboard> {
    let mut contacts = vec![];
    for known in list(view)? {
        let granted = known.grants.iter().map(|grant| reach::granted_name(view, grant)).collect::<Result<_>>()?;
        let Contact { name, core_id, trusted, link, offers, bot, .. } = shown(view.app, view, &known)?;
        contacts.push(Neighbour {
            name,
            core_id,
            trusted,
            link,
            offers: offers.into_iter().map(|offer| offer.name).collect(),
            granted,
            bot: bot.is_some(),
            held_by: None,
            held_reason: None,
        });
    }
    // Those that another machine of the group asks for this one.
    for elsewhere::Kept { held, via, .. } in elsewhere::others(view, &list(view)?)? {
        let Ok(there) = group::member(view, &via) else { continue };
        contacts.push(Neighbour {
            name: held.name,
            core_id: held.core_id,
            trusted: held.trusted,
            link: held.link,
            offers: held.offers,
            granted: vec![],
            bot: held.bot,
            held_by: Some(there.card.name),
            held_reason: held.reason,
        });
    }
    Ok(Switchboard {
        requests: requests::shown(view)?,
        relations: relations::all(view)?,
        flags: flags::shown(view)?,
        contacts,
        projects: vec![],
    })
}
