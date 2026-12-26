//! The few questions a core answers before anybody is connected to it.

use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};

/// The status of the answer and what it says, or nothing when none came in time.
pub async fn ask(address: &str, line: &str, token: &str, within: Duration) -> Option<(u16, String)> {
    let request = format!(
        "{line} HTTP/1.1\r\nHost: {address}\r\nAuthorization: Bearer {token}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
    );
    let answer = async {
        let mut stream = TcpStream::connect(address).await.ok()?;
        stream.write_all(request.as_bytes()).await.ok()?;
        let mut said = Vec::new();
        // Far more than a core has to say here.
        stream.take(64 << 10).read_to_end(&mut said).await.ok()?;
        let said = String::from_utf8_lossy(&said);
        let (head, body) = said.split_once("\r\n\r\n")?;
        Some((head.split(' ').nth(1)?.parse().ok()?, body.to_string()))
    };
    timeout(within, answer).await.ok().flatten()
}
