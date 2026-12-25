use crate::{
    saved::{Group, Mood, Profile},
    talks::Letter,
};
use anyhow::{Result, ensure};
use iroh::{
    EndpointAddr,
    endpoint::{RecvStream, SendStream},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

pub const ALPN: &[u8] = b"tincan/5";
pub const BEFORE: [&[u8]; 2] = [b"tincan/4", OLDEST];
pub const OLDEST: &[u8] = b"tincan/3";
pub const LONGEST: usize = 256 * 1024;
pub const LONGEST_NAME: usize = 40;
pub const LONGEST_TEXT: usize = 32 * 1024;

pub const FILES: u8 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Room {
    Direct,
    Group(u64),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Message {
    Hello { name: String, addr: EndpointAddr, quiet: bool, phone: bool },
    Accept,
    Decline,
    Stay,
    Befriend,
    Letter { room: Room, letter: Letter, late: bool },
    Arrived { mark: u64 },
    Have { group: u64, since: u64, marks: Vec<u64> },
    Want { group: u64, mark: u64 },
    Profile(Profile),
    Offer { id: u64, names: Vec<String>, files: u64, bytes: u64 },
    Answer { id: u64, yes: bool },
    Stop { id: u64 },
    Pause { id: u64 },
    Resume { id: u64, from: Option<u64> },
    Kept { id: u64 },
    Invite { group: Group },
    Left { group: u64 },
    Call { room: Room, on: bool },
    Muted(bool),
    Seen,
    Typing { room: Room },
    Mood(Mood),
    Watch { picture: bool, sound: bool },
    Named { group: u64, name: String, at: u64 },
}

pub fn turns_text(c: char) -> bool {
    matches!(c, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

pub fn plain(text: &str, most: usize) -> String {
    text.chars().filter(|c| !c.is_control() && !turns_text(*c)).take(most).collect()
}

pub fn tidy(name: &str) -> String {
    match plain(name, LONGEST_NAME).trim() {
        "" => "Someone".into(),
        name => name.into(),
    }
}

pub fn frame<T: Serialize>(value: &T) -> Result<Vec<u8>> {
    let mut bytes = postcard::to_extend(value, vec![0; 4])?;
    let length = bytes.len() - 4;
    ensure!(length <= LONGEST, "That is too long to send.");
    bytes[..4].copy_from_slice(&(length as u32).to_be_bytes());
    Ok(bytes)
}

pub async fn write<T: Serialize>(stream: &mut SendStream, value: &T) -> Result<()> {
    Ok(stream.write_all(&frame(value)?).await?)
}

pub async fn read<T: DeserializeOwned>(stream: &mut RecvStream) -> Result<T> {
    let mut length = [0; 4];
    stream.read_exact(&mut length).await?;
    let length = u32::from_be_bytes(length) as usize;
    ensure!(length <= LONGEST, "A message was too long.");
    let mut bytes = vec![0; length];
    stream.read_exact(&mut bytes).await?;
    Ok(postcard::from_bytes(&bytes)?)
}
