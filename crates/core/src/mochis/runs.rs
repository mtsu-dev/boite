//! What each run of a routine apart left for the next: `runs/<routine>/<time>.md`, in the folder of its mochi.

use super::{Mochi, called, folder, routines, words::capped};
use crate::{
    disk,
    error::{Result, refuse},
    order,
    store::{Tx, View},
};
use api::{
    RoutineId, Time,
    routines::{Checkpoint, CheckpointsParams, Noticed},
};
use jiff::{civil::DateTime, tz::TimeZone};
use std::{
    cmp::Reverse,
    fs,
    path::{Path, PathBuf},
    time::Duration,
};

pub const FOLDER: &str = "runs";
pub const LONGEST: usize = 6_000;
/// How long they stay, and how many of a routine. The last one always does.
const KEPT: Duration = Duration::from_secs(14 * 24 * 60 * 60);
const MOST: usize = 30;
/// Those of one routine that a call shows.
const SHOWN: usize = 5;
const NAME: &str = "%Y-%m-%d-%H%M%S";

struct Run {
    routine: RoutineId,
    path: PathBuf,
    at: Time,
}

/// The runs of a routine, the last one first.
fn of(brain: &Path, routine: RoutineId) -> Vec<Run> {
    let files = fs::read_dir(brain.join(FOLDER).join(routine.to_string())).into_iter().flatten().flatten();
    let mut runs: Vec<_> = files
        .filter_map(|file| {
            let (path, name) = (file.path(), file.file_name().into_string().ok()?);
            // The Boite before this one put a number after the time when two came in one second.
            let at = DateTime::strptime(NAME, name.strip_suffix(".md")?.get(..17)?).ok()?;
            Some(Run { routine, path, at: Time(at.to_zoned(TimeZone::UTC).ok()?.timestamp().as_millisecond()) })
        })
        .collect();
    order::by_key(&mut runs, |run| Reverse((run.at, run.path.clone())));
    runs
}

pub fn last(brain: &Path, routine: RoutineId) -> Result<Option<(PathBuf, String)>> {
    of(brain, routine).into_iter().next().map(|run| Ok((run.path.clone(), folder::file(&run.path)?))).transpose()
}

/// Writes one, and takes the oldest away.
pub fn write(tx: &Tx, mochi: &Mochi, routine: RoutineId, text: &str) -> Result<PathBuf> {
    let place = mochi.brain.join(FOLDER).join(routine.to_string());
    let name = |at: Time| at.iso().replace('T', "-").replace([':', 'Z'], "") + ".md";
    let free = (0..).map(|later| place.join(name(tx.now + Duration::from_secs(later)))).find(|path| !path.exists());
    let path = free.unwrap_or(place);
    disk::write_whole(&path, capped(text, LONGEST, ""))?;
    for (nth, run) in of(&mochi.brain, routine).iter().enumerate().skip(1) {
        if nth >= MOST || tx.now - run.at > KEPT {
            fs::remove_file(&run.path)?;
        }
    }
    Ok(path)
}

/// The last runs of a routine with what they say, or the last of each without.
pub fn list(view: &View, asked: CheckpointsParams) -> Result<Vec<Checkpoint>> {
    let mochi = called(view, asked.who)?;
    let names = routines::of(view, mochi.profile.id)?;
    let shown = |run: Run| {
        let text = folder::file(&run.path)?;
        let is_quiet = text.lines().any(|line| line.trim() == "Outcome: quiet");
        Ok(Checkpoint {
            routine_id: run.routine,
            routine_name: names.iter().find(|routine| routine.id == run.routine).map(|routine| routine.name.clone()),
            path: run.path.to_string_lossy().into_owned(),
            at: run.at,
            outcome: if is_quiet { Noticed::Quiet } else { Noticed::Finding },
            text: asked.routine_id.map(|_| text),
        })
    };
    let runs = match asked.routine_id {
        Some(routine) => {
            let runs = of(&mochi.brain, routine);
            if runs.is_empty() && !names.iter().any(|own| own.id == routine) {
                refuse!(
                    "agents.checkpoints.routineId: {routine} is no routine of {}; boite mochi routines lists them",
                    mochi.name()
                );
            }
            runs.into_iter().take(SHOWN).collect()
        }
        None => {
            let folders = fs::read_dir(mochi.brain.join(FOLDER)).into_iter().flatten().flatten();
            let routines = folders.filter_map(|folder| folder.file_name().to_str()?.parse().ok());
            let mut last: Vec<_> = routines.filter_map(|id| of(&mochi.brain, id).into_iter().next()).collect();
            order::by_key(&mut last, |run| Reverse(run.at));
            last
        }
    };
    runs.into_iter().map(shown).collect()
}
