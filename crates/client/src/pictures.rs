//! The pictures of a tab of the browser, which the core sends on a socket of their own.

use crate::LARGEST;
use anyhow::Result;
use api::browser::{Page, StreamAsked, StreamTold};
use futures_util::{SinkExt, StreamExt};
use tokio::net::TcpStream;
use yawc::{Frame, OpCode, Options, WebSocket};

pub struct Pictures(WebSocket<TcpStream>);

pub enum Said {
    /// What the next pictures show, or another title for the last one.
    Page(Page),
    /// A JPEG.
    Picture(Vec<u8>),
}

impl Pictures {
    /// `path` is what the core answered to `browser.remoteStream`. It opens once.
    pub async fn open(host: &str, port: u16, path: &str) -> Result<Self> {
        let stream = TcpStream::connect((host, port)).await?;
        stream.set_nodelay(true)?;
        let options = Options::default().with_limits(LARGEST, LARGEST).without_compression();
        Ok(Self(WebSocket::handshake(format!("ws://{host}:{port}{path}").parse()?, stream, options).await?))
    }

    /// `None` once the core closed it.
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

    async fn say(&mut self, asked: StreamAsked) -> Result<()> {
        Ok(self.0.send(Frame::text(serde_json::to_string(&asked)?)).await?)
    }
}
