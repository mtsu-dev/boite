//! A browser that is spoken to over a pipe.

use super::{Group, checked, group::HANDED, instance};
use crate::os::Driven;
use std::{
    fs,
    future::Future as _,
    io,
    os::windows::io::AsRawHandle,
    pin::pin,
    sync::PoisonError,
    task::{self, Poll, Waker},
};
use tokio::{net::windows::named_pipe::NamedPipeServer, process::Command};
use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};

/// Starts a browser, which is told the numbers of the two handles it inherits.
pub fn drive(mut command: Command) -> io::Result<Driven> {
    // Held by somebody else, its end of the pipe would stay open after it, and nobody would see that it is gone.
    let _alone = HANDED.write().unwrap_or_else(PoisonError::into_inner);
    let ((to, orders), (from, answers)) = (inherited()?, inherited()?);
    let (reads, writes) = (orders.as_raw_handle() as usize, answers.as_raw_handle() as usize);
    command.arg(format!("--remote-debugging-io-pipes={reads},{writes}"));
    let (child, group) = Group::start(&mut command, None)?;
    // Before anybody else starts one.
    drop((orders, answers));
    Ok(Driven { child, pipe: Some((Box::new(to), Box::new(from))), is_closing: false, group })
}

/// A runtime that is over does not close the pipe that it read, so the browser would go on. It waits for the thread that
/// reads the errors of that browser, so it would never be gone.
impl Drop for Driven {
    fn drop(&mut self) {
        if !self.is_closing {
            self.end();
        }
    }
}

/// A pipe of which a child has the other end.
fn inherited() -> io::Result<(NamedPipeServer, fs::File)> {
    let name = format!(r"\\.\pipe\boite-browser-{:016x}", getrandom::u64().map_err(io::Error::other)?);
    let ours = instance(&name, true)?;
    let theirs = fs::File::options().read(true).write(true).open(&name)?;
    // SAFETY: the handle is open.
    checked(unsafe { SetHandleInformation(theirs.as_raw_handle(), HANDLE_FLAG_INHERIT, HANDLE_FLAG_INHERIT) })?;
    // The other end is there already. Until ours asks, it neither reads nor writes.
    let met = pin!(ours.connect()).poll(&mut task::Context::from_waker(Waker::noop()));
    match met {
        Poll::Ready(met) => met.map(|()| (ours, theirs)),
        Poll::Pending => Err(io::ErrorKind::NotConnected.into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{process::Stdio, thread, time::Duration};
    use tokio::{io::AsyncReadExt, runtime::Handle, time::timeout};

    /// A program that stays, and reads what it is started with.
    fn stays() -> Command {
        let mut command = Command::new("cmd");
        command.args(["/d", "/c", "pause"]).stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
        command.kill_on_drop(true);
        command
    }

    /// A browser that goes on for so many seconds, and whether it still runs `within` a time of nobody driving it.
    async fn outlives(seconds: u8, is_closing: bool, within: Duration) -> bool {
        let mut command = Command::new("cmd");
        // It takes the words of a browser for a remark.
        command.args(["/d", "/c", &format!("ping -n {} 127.0.0.1 >nul & rem", seconds + 1)]);
        command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut browser = drive(command).unwrap();
        browser.is_closing = is_closing;
        let mut errors = browser.child.stderr.take().unwrap();
        drop(browser);
        timeout(within, errors.read_to_end(&mut vec![])).await.is_err()
    }

    #[tokio::test]
    async fn a_browser_that_nobody_ended_ends_with_who_drives_it() {
        assert!(!outlives(30, false, Duration::from_secs(10)).await, "it still runs");
    }

    #[tokio::test]
    async fn a_browser_that_closes_has_the_time_to() {
        assert!(outlives(4, true, Duration::from_secs(1)).await, "it was cut");
    }

    #[tokio::test]
    async fn no_other_program_holds_the_pipe_of_a_browser() {
        for round in 0..20 {
            let here = Handle::current();
            let others = thread::spawn(move || {
                let _here = here.enter();
                (0..12).map(|_| Group::spawn(&mut stays(), None).unwrap()).collect::<Vec<_>>()
            });
            let mut browsers = (0..8).map(|_| drive(stays()).unwrap()).collect::<Vec<_>>();
            let others = others.join().unwrap();
            for browser in &mut browsers {
                let (_to, mut from) = browser.pipe.take().unwrap();
                browser.end();
                let ended = timeout(Duration::from_secs(5), from.read_u8()).await;
                assert!(ended.is_ok(), "round {round}: somebody else holds what a browser that ended wrote to");
            }
            others.iter().for_each(|(_, group)| group.end());
        }
    }
}
