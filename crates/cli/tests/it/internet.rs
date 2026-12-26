//! The whole internet, played by one server of the test: what each address gives, and what was asked of it.

use crate::core::{Core, Folder};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
    time::sleep,
};

#[derive(Clone, Default)]
pub struct Internet {
    pages: Arc<Mutex<HashMap<String, Page>>>,
    asked: Arc<Mutex<Vec<(String, u64)>>>,
    /// What `BOITE_WEB` has to be.
    pub address: String,
}

#[derive(Clone)]
enum Page {
    Whole(Vec<u8>),
    /// The line breaks after so many bytes, once.
    Cut(Vec<u8>, usize),
    /// Nothing comes after so many bytes, for as long as this is the page.
    Stuck(Vec<u8>, usize),
    /// Nothing is answered, for as long as this is the page.
    Held,
    Moved(String),
    /// Who goes on from the middle is told to come back later, once.
    Busy(Vec<u8>),
}

impl Internet {
    pub async fn new() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let internet = Self { address: listener.local_addr().unwrap().to_string(), ..Self::default() };
        let server = internet.clone();
        host::task::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                let server = server.clone();
                host::task::spawn(async move { server.answer(stream).await });
            }
        });
        internet
    }

    /// A core that finds nothing else out there.
    pub async fn core(&self, folder: &Folder) -> Core {
        Core::start_with(folder, [("BOITE_WEB", self.address.clone())]).await
    }

    /// Addresses are written without their `https://`.
    pub fn put(&self, address: &str, body: impl Into<Vec<u8>>) {
        self.page(address, Page::Whole(body.into()));
    }

    pub fn cut(&self, address: &str, body: &[u8], after: usize) {
        self.page(address, Page::Cut(body.into(), after));
    }

    pub fn stick(&self, address: &str, body: &[u8], after: usize) {
        self.page(address, Page::Stuck(body.into(), after));
    }

    pub fn hold(&self, address: &str) {
        self.page(address, Page::Held);
    }

    pub fn busy(&self, address: &str, body: impl Into<Vec<u8>>) {
        self.page(address, Page::Busy(body.into()));
    }

    pub fn move_to(&self, address: &str, to: &str) {
        self.page(address, Page::Moved(format!("https://{to}")));
    }

    fn page(&self, address: &str, page: Page) {
        self.pages.lock().unwrap().insert(address.into(), page);
    }

    /// From which byte an address was asked, each time it was.
    pub fn asked(&self, address: &str) -> Vec<u64> {
        let asked = self.asked.lock().unwrap();
        asked.iter().filter(|(to, _)| to == address).map(|(_, from)| *from).collect()
    }

    async fn answer(&self, mut stream: TcpStream) -> Option<()> {
        let mut head = vec![];
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.ok()?);
        }
        let head = String::from_utf8(head).unwrap();
        let after = |name: &str| {
            let line = head.lines().find(|line| line.to_lowercase().starts_with(name))?;
            Some(line[name.len()..].trim().to_string())
        };
        let address = format!("{}{}", after("host:")?, head.split(' ').nth(1)?);
        let from = after("range:")
            .map_or(0, |range| range.trim_start_matches("bytes=").trim_end_matches('-').parse::<usize>().unwrap());
        self.asked.lock().unwrap().push((address.clone(), from as u64));
        // As GitHub, Meta and many firewalls do.
        if after("user-agent:").is_none() {
            stream.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n").await.ok()?;
            return None;
        }
        let is = |such: fn(&Page) -> bool| self.pages.lock().unwrap().get(&address).is_some_and(such);
        while is(|page| matches!(page, Page::Held)) {
            sleep(Duration::from_millis(20)).await;
        }
        let page = self.pages.lock().unwrap().get(&address).cloned();
        let (body, until) = match page {
            None | Some(Page::Held) => {
                stream.write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n").await.ok()?;
                return None;
            }
            Some(Page::Moved(to)) => {
                let answer = format!("HTTP/1.1 302 Found\r\nLocation: {to}\r\nContent-Length: 0\r\n\r\n");
                return stream.write_all(answer.as_bytes()).await.ok();
            }
            Some(Page::Busy(body)) if from > 0 => {
                self.put(&address, body);
                stream.write_all(b"HTTP/1.1 429 Too Many Requests\r\nContent-Length: 0\r\n\r\n").await.ok()?;
                return None;
            }
            Some(Page::Whole(body) | Page::Busy(body)) => (body.clone(), body.len()),
            Some(Page::Cut(body, after)) => {
                self.put(&address, body.clone());
                (body, after)
            }
            Some(Page::Stuck(body, after)) => (body, after),
        };
        let (status, range) = if after("range:").is_some() && from < body.len() {
            ("206 Partial Content", format!("Content-Range: bytes {from}-{}/{}\r\n", body.len() - 1, body.len()))
        } else {
            ("200 OK", String::new())
        };
        let kind = if body.starts_with(b"{") { "Content-Type: application/json\r\n" } else { "" };
        let answer = format!("HTTP/1.1 {status}\r\n{range}{kind}Content-Length: {}\r\n\r\n", body.len() - from);
        stream.write_all(answer.as_bytes()).await.ok()?;
        stream.write_all(&body[from.min(until)..until]).await.ok()?;
        stream.flush().await.ok()?;
        while is(|page| matches!(page, Page::Stuck(..))) {
            sleep(Duration::from_millis(20)).await;
        }
        Some(())
    }
}
