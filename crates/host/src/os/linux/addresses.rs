//! When an address of this machine comes or goes, as the kernel says it.

use rustix::{
    fd::OwnedFd,
    io::Errno,
    net::{AddressFamily, RecvFlags, SocketFlags, SocketType, bind, netlink::SocketAddrNetlink, recv, socket_with},
};
use std::io;
use tokio::io::{Interest, unix::AsyncFd};

/// Those who hear of the addresses of version 4 and of version 6: `RTMGRP_IPV4_IFADDR`, `RTMGRP_IPV6_IFADDR`.
const GROUPS: u32 = 0x10 | 0x100;

pub struct Addresses(AsyncFd<OwnedFd>);

impl Addresses {
    pub fn open() -> io::Result<Self> {
        let flags = SocketFlags::CLOEXEC | SocketFlags::NONBLOCK;
        let told = socket_with(AddressFamily::NETLINK, SocketType::RAW, flags, None)?;
        bind(&told, &SocketAddrNetlink::new(0, GROUPS))?;
        // SAFETY: it is one open socket, and nobody else has it.
        Ok(Self(unsafe { AsyncFd::register_with_interest(told, Interest::READABLE) }?))
    }

    /// Returns once an address came, went or was renewed. Which one it was is not read.
    pub async fn next(&mut self) -> io::Result<()> {
        let hear = |told: &OwnedFd| match recv(told, &mut [0; 1], RecvFlags::empty()) {
            // More happened than the socket holds.
            Ok(_) | Err(Errno::NOBUFS) => Ok(()),
            Err(error) => Err(error.into()),
        };
        self.0.async_io(Interest::READABLE, hear).await
    }
}
