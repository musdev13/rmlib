use std::time::Duration;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;

use crate::core::run::ServerAddress;

const DEFAULT_PORT: u16 = 25565;
/// For everything, from the name of the server to the end of its answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// The answer also has the icon and, on some servers, the list of mods.
const LONGEST_ANSWER: usize = 512 * 1024;
const STATUS: i32 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Players {
    pub online: u32,
    pub max: u32,
}

impl Players {
    /// Asks as the server list of the game does. `None` without an answer in five seconds;
    /// SRV records are not looked up.
    pub async fn of(server: &ServerAddress) -> Option<Self> {
        let answer = tokio::time::timeout(PATIENCE, ask(server));
        read_status(&answer.await.ok()??)
    }
}

async fn ask(server: &ServerAddress) -> Option<Vec<u8>> {
    let port = server.port.unwrap_or(DEFAULT_PORT);
    let mut stream = TcpStream::connect((server.host.as_str(), port))
        .await
        .ok()?;
    let mut hello = Vec::new();
    put_number(&mut hello, STATUS);
    // No version in particular
    put_number(&mut hello, -1);
    put_number(&mut hello, i32::try_from(server.host.len()).ok()?);
    hello.extend(server.host.as_bytes());
    hello.extend(port.to_be_bytes());
    put_number(&mut hello, 1);
    let mut out = Vec::new();
    put_number(&mut out, i32::try_from(hello.len()).ok()?);
    out.extend(hello);
    out.extend([1, 0]);
    stream.write_all(&out).await.ok()?;

    let length = length(&mut stream).await?;
    let mut packet = (&mut stream).take(length as u64);
    if number(&mut packet).await? != STATUS {
        return None;
    }
    let length = self::length(&mut packet).await?;
    let mut text = Vec::new();
    packet
        .take(length as u64)
        .read_to_end(&mut text)
        .await
        .ok()?;
    (text.len() == length).then_some(text)
}

fn read_status(answer: &[u8]) -> Option<Players> {
    let answer: Value = serde_json::from_slice(answer).ok()?;
    let count = |key: &str| u32::try_from(answer["players"][key].as_u64()?).ok();
    Some(Players {
        online: count("online")?,
        max: count("max")?,
    })
}

/// Seven bits a byte, the lowest first.
fn put_number(out: &mut Vec<u8>, number: i32) {
    let mut left = number.cast_unsigned();
    while left >= 0x80 {
        out.push((left & 0x7f) as u8 | 0x80);
        left >>= 7;
    }
    out.push(left as u8);
}

async fn number(from: &mut (impl AsyncRead + Unpin)) -> Option<i32> {
    let mut number = 0;
    for at in 0..5 {
        let byte = from.read_u8().await.ok()?;
        number |= u32::from(byte & 0x7f) << (7 * at);
        if byte & 0x80 == 0 {
            return Some(number.cast_signed());
        }
    }
    None
}

async fn length(from: &mut (impl AsyncRead + Unpin)) -> Option<usize> {
    let length = usize::try_from(number(from).await?).ok()?;
    (length <= LONGEST_ANSWER).then_some(length)
}
