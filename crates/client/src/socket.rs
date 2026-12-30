//! A socket that the browser holds, for a page.

use anyhow::{Context, Result, anyhow};
use js_sys::{ArrayBuffer, Uint8Array};
use std::{cell::RefCell, rc::Rc};
use tokio::sync::{
    mpsc::{UnboundedReceiver, unbounded_channel},
    oneshot,
};
use wasm_bindgen::{JsCast, JsValue, closure::Closure};
use web_sys::{BinaryType, CloseEvent, Event, MessageEvent, WebSocket};

/// What the other side says.
pub enum Said {
    Text(String),
    Bytes(Vec<u8>),
}

/// Closed once it is let go.
pub struct Socket {
    socket: WebSocket,
    said: UnboundedReceiver<Said>,
    /// What the browser calls for as long as the socket is held.
    _hears: Closure<dyn FnMut(MessageEvent)>,
    _opens: Closure<dyn FnMut(Event)>,
    _ends: Closure<dyn FnMut(CloseEvent)>,
}

impl Socket {
    /// `url` begins like that of a page: a socket is as encrypted as what it names.
    pub async fn open(url: &str) -> Result<Self> {
        let rest = url.strip_prefix("http").with_context(|| format!("{url} is not an http address"))?;
        let socket = WebSocket::new(&format!("ws{rest}")).map_err(|error| told(&error))?;
        socket.set_binary_type(BinaryType::Arraybuffer);

        // Whoever listens hears the end once both of these are gone.
        let (tell, said) = unbounded_channel();
        let tell = Rc::new(RefCell::new(Some(tell)));
        let (opened, is_open) = oneshot::channel();
        let opened = Rc::new(RefCell::new(Some(opened)));

        let (tells, begins) = (tell.clone(), opened.clone());
        let hears = Closure::<dyn FnMut(_)>::new(move |message: MessageEvent| {
            let data = message.data();
            let said = data
                .as_string()
                .map(Said::Text)
                .or_else(|| data.dyn_ref::<ArrayBuffer>().map(|bytes| Said::Bytes(Uint8Array::new(bytes).to_vec())));
            if let (Some(said), Some(tell)) = (said, tells.borrow().as_ref()) {
                let _ = tell.send(said);
            }
        });
        let opens = Closure::<dyn FnMut(_)>::new(move |_: Event| {
            if let Some(opened) = begins.borrow_mut().take() {
                let _ = opened.send(());
            }
        });
        let ends = Closure::<dyn FnMut(_)>::new(move |_: CloseEvent| {
            opened.borrow_mut().take();
            tell.borrow_mut().take();
        });
        socket.set_onmessage(Some(hears.as_ref().unchecked_ref()));
        socket.set_onopen(Some(opens.as_ref().unchecked_ref()));
        socket.set_onclose(Some(ends.as_ref().unchecked_ref()));

        let socket = Self { socket, said, _hears: hears, _opens: opens, _ends: ends };
        is_open.await.with_context(|| format!("no core answers at {url}"))?;
        Ok(socket)
    }

    /// `None` once it is closed.
    pub async fn next(&mut self) -> Option<Said> {
        self.said.recv().await
    }

    pub fn say(&self, text: &str) -> Result<()> {
        self.socket.send_with_str(text).map_err(|error| told(&error))
    }
}

impl Drop for Socket {
    fn drop(&mut self) {
        // What it calls goes with it.
        self.socket.set_onmessage(None);
        self.socket.set_onopen(None);
        self.socket.set_onclose(None);
        let _ = self.socket.close();
    }
}

fn told(error: &JsValue) -> anyhow::Error {
    anyhow!("{error:?}")
}
