//! Whom a child works for: a conversation here, or one of another machine that hears of it later.

use super::{far, far::Guest};
use crate::{
    error::Result,
    goals, letters,
    store::{Db, Tx},
    turns,
};
use api::{
    ThreadId,
    letters::{Address, Letter, LetterStatus, Origin},
    threads::Thread,
};

pub enum Parent {
    Here(Box<Thread>),
    Elsewhere(Box<Guest>),
}

impl Parent {
    pub fn of(db: &Db, child: &Thread) -> Result<Option<Self>> {
        Ok(match child.parent_thread_id {
            Some(parent) => db.find::<Thread>(parent)?.map(|parent| Self::Here(Box::new(parent))),
            None => far::guest(db, child.id)?.map(|guest| Self::Elsewhere(Box::new(guest))),
        })
    }

    pub fn id(&self) -> ThreadId {
        match self {
            Self::Here(parent) => parent.id,
            Self::Elsewhere(guest) => guest.parent,
        }
    }

    /// What `child` writes to it.
    pub fn letter(&self, tx: &Tx, id: String, origin: Origin, child: &Thread, text: String) -> Result<Letter> {
        match self {
            Self::Here(parent) => letters::of_team(tx, id, origin, child, parent, text),
            Self::Elsewhere(guest) => Ok(Letter {
                to: Address { core_id: guest.machine.clone(), thread_id: guest.parent.into() },
                to_title: guest.title.clone(),
                to_project: Some(guest.project.clone()),
                to_machine: guest.name.clone(),
                status: LetterStatus::Queued,
                ..letters::of_team(tx, id, origin, child, child, text)?
            }),
        }
    }

    /// Has it read what waits for it, unless that still has something to wait for.
    pub fn reads(&self, tx: &mut Tx) -> Result<()> {
        match self {
            Self::Here(parent) if letters::waits(tx, parent.id)? => turns::read_letters(tx, parent.id),
            _ => Ok(()),
        }
    }

    /// Something of `child` changed.
    pub fn sees(&self, tx: &mut Tx, child: ThreadId) -> Result<()> {
        match self {
            Self::Here(parent) => {
                super::changed(tx, parent.id);
                Ok(())
            }
            Self::Elsewhere(_) => far::stir(tx, child),
        }
    }

    /// The same, when that can be what it waited for.
    pub fn hears(&self, tx: &mut Tx, child: ThreadId) -> Result<()> {
        self.sees(tx, child)?;
        if let Self::Here(parent) = self {
            super::count(tx, parent.id)?;
            goals::look(tx, parent.id)?;
        }
        Ok(())
    }
}
