//! What processes read and write: the disks by the thread, the network by the connection.

use super::line;
use crate::{os::Moved, server::Counts};
use rustix::{
    io::{Errno, Result, read, write},
    net::{AddressFamily, SocketFlags, SocketType, netlink::SOCK_DIAG, socket_with, sockopt},
    process::Pid,
};
use std::{
    collections::{HashMap, HashSet},
    fs,
    time::Duration,
};

/// The most that is looked at for one agent. One with more is told of in part.
const PROCESSES: usize = 512;
const THREADS: usize = 2048;
const FILES: usize = 8192;

/// A connection of the machine: a number that is never another's, and the bytes it received and sent.
type Connection = (u64, [u64; 2]);

/// What the processes of each of these families moved. A connection that two of them have open is neither's.
pub fn traffic(families: &[Vec<Pid>]) -> Vec<Moved> {
    let connections = connections();
    let held: Vec<_> = families.iter().map(|family| sockets(family)).collect();
    let is_own = |socket: &&u32| held.iter().filter(|held| held.contains(*socket)).count() == 1;
    let network = |held: &HashSet<u32>| {
        let all = connections.as_ref().ok()?;
        Some(held.iter().filter(is_own).filter_map(|socket| all.get(socket).copied()).collect())
    };
    families.iter().zip(&held).map(|(family, held)| Moved { disk: disk(family), network: network(held) }).collect()
}

/// By the thread, for a process also counts what the children it buried did.
fn disk(family: &[Pid]) -> Option<Counts> {
    let threads = family.iter().take(PROCESSES).filter_map(|pid| fs::read_dir(format!("/proc/{pid}/task")).ok());
    let count = |thread: fs::DirEntry| {
        let said = fs::read_to_string(thread.path().join("io")).ok()?;
        let bytes = |name| line(&said, name)?.parse().ok();
        Some((thread.file_name().to_str()?.parse().ok()?, [bytes("read_bytes:")?, bytes("write_bytes:")?]))
    };
    let counts: Counts = threads.flatten().flatten().take(THREADS).filter_map(count).collect();
    (!counts.is_empty()).then_some(counts)
}

/// The sockets these processes have open, by the numbers the system gives them.
fn sockets(family: &[Pid]) -> HashSet<u32> {
    let files = family.iter().take(PROCESSES).filter_map(|pid| fs::read_dir(format!("/proc/{pid}/fd")).ok());
    let socket = |file: fs::DirEntry| {
        fs::read_link(file.path()).ok()?.to_str()?.strip_prefix("socket:[")?.strip_suffix(']')?.parse().ok()
    };
    files.flatten().flatten().take(FILES).filter_map(socket).collect()
}

/// Every TCP connection of the machine by its socket, as the kernel lists them for whoever asks.
fn connections() -> Result<HashMap<u32, Connection>> {
    const DONE: u16 = 3;
    const FAILED: u16 = 2;
    let asked = socket_with(AddressFamily::NETLINK, SocketType::DGRAM, SocketFlags::CLOEXEC, Some(SOCK_DIAG))?;
    // It answers at once: this only keeps a kernel that does not from holding a thread.
    sockopt::set_socket_timeout(&asked, sockopt::Timeout::Recv, Some(Duration::from_millis(40)))?;
    let (mut found, mut answered, mut space) = (HashMap::new(), false, vec![0; 64 << 10]);
    for family in [AddressFamily::INET, AddressFamily::INET6] {
        write(&asked, &question(family.as_raw() as u8))?;
        let mut is_over = false;
        while !is_over {
            let length = read(&asked, &mut space[..])?;
            let mut rest = &space[..length];
            while let Some((kind, body, next)) = message(rest) {
                found.extend(connection(body).filter(|_| kind == ABOUT));
                // A machine without one of the two families says that it failed.
                (is_over, answered) = (is_over || matches!(kind, DONE | FAILED), answered || kind == DONE);
                rest = next;
            }
        }
    }
    if answered { Ok(found) } else { Err(Errno::OPNOTSUPP) }
}

/// A question or an answer about sockets of one family, `SOCK_DIAG_BY_FAMILY`.
const ABOUT: u16 = 20;

/// Asks for every TCP socket of a family, in any state, with what the kernel counts for it.
fn question(family: u8) -> Vec<u8> {
    const ALL: u16 = 0x301;
    const TCP: u8 = 6;
    const COUNTS: u8 = 1 << 1;
    let mut asked = 72_u32.to_ne_bytes().to_vec();
    asked.extend([ABOUT.to_ne_bytes(), ALL.to_ne_bytes()].concat());
    asked.extend([0; 8]);
    asked.extend([family, TCP, COUNTS, 0]);
    // The states, then the two ends of one connection, which name none, and its number, which is any.
    asked.extend([[0xff; 4].as_slice(), &[0; 40], &[0xff; 8]].concat());
    asked
}

/// The first message of an answer: its kind, what it says, and those that follow it.
fn message(from: &[u8]) -> Option<(u16, &[u8], &[u8])> {
    let length = u32::from_ne_bytes(piece(from, 0)?) as usize;
    let next = from.get(length.next_multiple_of(4)..).unwrap_or_default();
    Some((u16::from_ne_bytes(piece(from, 4)?), from.get(16..length)?, next))
}

fn connection(said: &[u8]) -> Option<(u32, Connection)> {
    const COUNTS: u16 = 2;
    let (socket, name) = (u32::from_ne_bytes(piece(said, 68)?), u64::from_ne_bytes(piece(said, 44)?));
    let mut rest = said.get(72..)?;
    loop {
        let length = usize::from(u16::from_ne_bytes(piece(rest, 0)?));
        if u16::from_ne_bytes(piece(rest, 2)?) == COUNTS {
            let counts = rest.get(4..length)?;
            let bytes = |at| Some(u64::from_ne_bytes(piece(counts, at)?));
            return Some((socket, (name, [bytes(128)?, bytes(200)?])));
        }
        rest = rest.get(length.next_multiple_of(4).max(4)..)?;
    }
}

fn piece<const N: usize>(from: &[u8], at: usize) -> Option<[u8; N]> {
    from.get(at..at + N)?.try_into().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustix::process::getpid;
    use std::{
        io::{Read, Write},
        net::{TcpListener, TcpStream},
    };

    #[test]
    fn a_connection_counts_what_passes_through_it() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let mut sender = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let (mut receiver, _) = listener.accept().unwrap();
        let network = || traffic(&[vec![getpid()]]).remove(0).network.expect("the kernel says it");
        let before = network();
        sender.write_all(&[7; 5000]).unwrap();
        receiver.read_exact(&mut [0; 5000]).unwrap();
        let more = |way: usize| {
            let now = network();
            before.iter().filter_map(|(part, before)| now.get(part)?[way].checked_sub(before[way])).sum::<u64>()
        };
        assert!(more(0) >= 5000 && more(1) >= 5000);
        let shared = traffic(&[vec![getpid()], vec![getpid()]]);
        assert!(shared.iter().all(|moved| moved.network.as_ref().is_some_and(Counts::is_empty)), "it is nobody's own");
    }

    #[test]
    fn what_is_written_to_a_disk_counts() {
        let wrote = || traffic(&[vec![getpid()]]).remove(0).disk.unwrap().values().map(|[_, wrote]| wrote).sum::<u64>();
        // Where the programs of the tests are is a disk. The folder of what is temporary may be memory.
        let (before, file) = (wrote(), std::env::current_exe().unwrap().with_extension("written"));
        fs::write(&file, vec![7; 1 << 20]).unwrap();
        let after = wrote();
        fs::remove_file(file).unwrap();
        // Another test that deletes a small file before it is on the disk takes it back from the sum.
        assert!(after + (64 << 10) >= before + (1 << 20), "{before} {after}");
    }
}
