//! `boite builds`: which machines of the group take the builds of this one, and the way there for the fleet.

use crate::{
    boite::{Boite, Said},
    reach::{self, at},
};
use anyhow::{Context as _, Result, bail};
use api::{builds::List, threads::AboutParams};
use boite_core::{
    builds::{
        NEAR,
        wire::{AWAY, Fault, Reader, Sink, Source, Writer, carry},
    },
    web::become_stream,
};
use hyper::{
    Request,
    header::{AUTHORIZATION, CONNECTION, UPGRADE},
};
use std::{
    io,
    path::Path,
    pin::Pin,
    process::ExitCode,
    task::{Context, Poll, ready},
    time::Duration,
};
use tokio::{
    fs::File,
    io::{AsyncWrite, split, stdin},
};

/// How long the core of this machine has to answer.
const ANSWERS: Duration = Duration::from_secs(10);

pub async fn list(boite: Boite) -> Result<Said> {
    boite.no_more_than(0)?;
    let builds = boite.call::<List>(AboutParams { thread_id: boite.agent }).await?;
    let own = match (builds.fleet, builds.lends) {
        (false, _) => "This machine has no fleet: it neither lends itself nor uses another.",
        (_, true) => "This machine lends itself to the builds of the others, and uses theirs.",
        _ => "This machine takes no part, so its builds stay here (Settings, Machines and updates).",
    };
    let others = builds.machines.iter().map(|machine| match &machine.why {
        None => format!("{} {}: lends itself", machine.core_id, machine.name),
        Some(why) => format!("{} {}: no, {why}", machine.core_id, machine.name),
    });
    let mut lines = vec![own.to_string()];
    lines.extend(others);
    if builds.machines.is_empty() {
        lines.push("No other machine is in its group.".into());
    }
    Said::new(lines, &builds)
}

/// The words after `boite builds link`: the machine, and where the core of this one keeps its data. The rest is what the
/// fleet adds for a shell, which says nothing here.
fn read(words: &[String]) -> Result<(&str, Option<&Path>)> {
    let machine = words.first().filter(|word| !word.is_empty() && !word.starts_with('-'));
    let machine = machine.context("boite builds link needs a machine (boite builds lists them)")?;
    let folder = match words.iter().position(|word| word == "--data-dir") {
        Some(at) => Some(Path::new(words.get(at + 1).context("--data-dir needs a folder")?)),
        None => None,
    };
    Ok((machine, folder))
}

/// `boite builds link <machine>`: joins what this program reads and writes to the fleet there. Its last word on the error
/// stream is why that ended.
pub fn link(words: &[String]) -> ExitCode {
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build();
    let done = match runtime {
        Ok(runtime) => {
            let done = runtime.block_on(go(words));
            // A read of the standard input goes on until something comes.
            runtime.shutdown_background();
            done
        }
        Err(error) => Err(Fault::away(error.to_string())),
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(Fault { code, why }) => {
            eprintln!("{}", why.replace('\n', " "));
            ExitCode::from(code)
        }
    }
}

async fn go(words: &[String]) -> Result<(), Fault> {
    let stream = open(words).await.map_err(|error| Fault::new(AWAY, format!("{error:#}")))?;
    let (from, to) = split(stream);
    let (mut from, mut to) = (Source::Frames(Reader::new(from, None)), Sink::Frames(Writer::new(to, None)));
    let output = host::take_output().map_err(|error| Fault::away(error.to_string()))?;
    let (mut input, mut output) = (Source::Bytes(stdin()), Sink::Bytes(Output(Some(File::from_std(output)))));
    let (said, heard) = (carry(&mut input, &mut to), carry(&mut from, &mut output));
    tokio::pin!(said, heard);
    // Why it ended is in what comes, whichever of the two finds out first.
    tokio::select! {
        done = &mut heard => {
            done?;
            said.await
        }
        done = &mut said => match done {
            Ok(()) => heard.await,
            Err(fault) => heard.await.and(Err(fault)),
        }
    }
}

/// What this program writes. Its end is told at once, and not only with that of the program, which may still read.
struct Output(Option<File>);

impl AsyncWrite for Output {
    fn poll_write(mut self: Pin<&mut Self>, cx: &mut Context<'_>, bytes: &[u8]) -> Poll<io::Result<usize>> {
        match &mut self.0 {
            Some(file) => Pin::new(file).poll_write(cx, bytes),
            None => Poll::Ready(Err(io::ErrorKind::BrokenPipe.into())),
        }
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        self.0.as_mut().map_or(Poll::Ready(Ok(())), |file| Pin::new(file).poll_flush(cx))
    }

    fn poll_shutdown(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let gone = ready!(self.as_mut().poll_flush(cx));
        self.0 = None;
        Poll::Ready(gone)
    }
}

async fn open(words: &[String]) -> Result<boite_core::web::Stream> {
    let (machine, folder) = read(words)?;
    if reach::is_agent() {
        bail!("boite builds link is the owner's: the fleet runs it, and fleet run is what an agent types");
    }
    let (url, token) = at(&client::folder::data(folder, false)?, "")?;
    let machine: String = machine.bytes().fold(String::new(), |mut path, byte| {
        if byte.is_ascii_alphanumeric() {
            path.push(byte.into())
        } else {
            path += &format!("%{byte:02X}")
        }
        path
    });
    let request = Request::get(format!("{url}{NEAR}{machine}"))
        .header(AUTHORIZATION, format!("Bearer {token}"))
        .header(CONNECTION, "Upgrade")
        .header(UPGRADE, "boite-builds")
        .body(vec![])?;
    become_stream(request, ANSWERS).await.context("the Boite of this machine does not answer")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_fleet_adds_says_nothing() {
        let words = |typed: &[&str]| typed.iter().map(ToString::to_string).collect::<Vec<_>>();
        let typed = words(&["core_1", "--data-dir", "/data", "fleet link"]);
        assert_eq!(read(&typed).unwrap(), ("core_1", Some(Path::new("/data"))));
        assert_eq!(read(&words(&["m3", "fleet link"])).unwrap(), ("m3", None));
        assert!(read(&[]).is_err() && read(&words(&["--data-dir", "/data"])).is_err());
        assert!(read(&words(&["core_1", "--data-dir"])).is_err());
    }
}
