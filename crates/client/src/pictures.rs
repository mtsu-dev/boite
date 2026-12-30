//! The pictures of a tab of the browser, which the core sends on a socket of their own.

#[cfg(not(target_arch = "wasm32"))]
use crate::LARGEST;
#[cfg(target_arch = "wasm32")]
use crate::socket::{self, Socket};
use anyhow::Result;
use api::browser::{Page, StreamAsked, StreamTold};
#[cfg(not(target_arch = "wasm32"))]
use futures_util::{SinkExt, StreamExt};
#[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
use tokio::net::TcpStream;
#[cfg(not(target_arch = "wasm32"))]
use yawc::{Frame, OpCode, Options, WebSocket};

#[cfg(target_os = "android")]
type TcpStream = Box<dyn crate::way::Speaks>;

#[cfg(not(target_arch = "wasm32"))]
pub struct Pictures(WebSocket<TcpStream>);
#[cfg(target_arch = "wasm32")]
pub struct Pictures(Socket);

pub enum Said {
    /// What the next pictures show, or another title for the last one.
    Page(Page),
    /// A JPEG.
    Picture(Vec<u8>),
}

impl Pictures {
    /// `path` is what the core answered to `browser.remoteStream`. It opens once.
    #[cfg(not(any(target_arch = "wasm32", target_os = "android")))]
    pub async fn open(host: &str, port: u16, path: &str) -> Result<Self> {
        let stream = TcpStream::connect((host, port)).await?;
        stream.set_nodelay(true)?;
        let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
        Ok(Self(WebSocket::handshake(format!("ws://{host}:{port}{path}").parse()?, stream, options).await?))
    }

    /// The same on a phone, from the core at `url`.
    #[cfg(target_os = "android")]
    pub async fn open(url: &str, path: &str) -> Result<Self> {
        let host = url.split_once("://").map_or(url, |(_, host)| host).trim_end_matches('/');
        let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
        let stream = crate::way::open(url).await?;
        Ok(Self(WebSocket::handshake(format!("ws://{host}{path}").parse()?, stream, options).await?))
    }

    /// The same in a page, from the core at `url`.
    #[cfg(target_arch = "wasm32")]
    pub async fn open(url: &str, path: &str) -> Result<Self> {
        Ok(Self(Socket::open(&format!("{}{path}", url.trim_end_matches('/'))).await?))
    }

    /// `None` once the core closed it.
    #[cfg(target_arch = "wasm32")]
    pub async fn next(&mut self) -> Option<Said> {
        loop {
            match self.0.next().await? {
                socket::Said::Text(text) => {
                    if let Ok(StreamTold::Page { page }) = api::json::read(text.as_bytes()) {
                        return Some(Said::Page(page));
                    }
                }
                socket::Said::Bytes(bytes) => return Some(Said::Picture(bytes)),
            }
        }
    }

    /// `None` once the core closed it.
    #[cfg(not(target_arch = "wasm32"))]
    pub async fn next(&mut self) -> Option<Said> {
        while let Some(frame) = self.0.next().await {
            match frame.opcode() {
                OpCode::Text => {
                    if let Ok(StreamTold::Page { page }) = api::json::read(frame.payload()) {
                        return Some(Said::Page(page));
                    }
                }
                OpCode::Binary => return Some(Said::Picture(frame.payload().to_vec())),
                OpCode::Close => return None,
                _ => {}
            }
        }
        None
    }

    /// Says that the last picture was taken: the core sends no other before.
    pub async fn taken(&mut self) -> Result<()> {
        self.say(StreamAsked::Ack).await
    }

    /// Has the next ones be no wider than this.
    pub async fn widen(&mut self, max_width: u32) -> Result<()> {
        self.say(StreamAsked::Size { max_width }).await
    }

    #[cfg(not(target_arch = "wasm32"))]
    async fn say(&mut self, asked: StreamAsked) -> Result<()> {
        Ok(self.0.send(Frame::text(serde_json::to_string(&asked)?)).await?)
    }

    #[cfg(target_arch = "wasm32")]
    async fn say(&mut self, asked: StreamAsked) -> Result<()> {
        self.0.say(&serde_json::to_string(&asked)?)
    }
}
