use crate::{disk::Disk, hub::Place, voice::Cue, wire::plain};
use anyhow::{Context, Result};
use iroh::{EndpointAddr, EndpointId, RelayUrl, SecretKey};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

pub const MOST_MEMBERS: usize = 8;
pub const LONGEST_LINE: usize = 120;
pub const LARGEST_PHOTO: usize = 32 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Friend {
    pub name: String,
    pub addr: EndpointAddr,
}

impl Friend {
    pub fn id(&self) -> EndpointId {
        self.addr.id
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: u64,
    pub name: String,
    pub members: Vec<Friend>,
    #[serde(default)]
    pub joined: HashMap<EndpointId, u64>,
}

impl Group {
    pub fn is_called(&self, sought: &str) -> bool {
        self.name.to_lowercase().contains(sought)
    }

    pub fn has(&self, id: EndpointId) -> bool {
        self.members.iter().any(|member| member.id() == id)
    }

    pub fn joined(&self, id: EndpointId) -> u64 {
        self.joined.get(&id).copied().unwrap_or(0)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct List {
    pub name: String,
    pub members: Vec<EndpointId>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Choice {
    pub microphone: Option<String>,
    pub speaker: Option<String>,
    pub noisy: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mood {
    #[default]
    Ready,
    Away,
    Busy,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "Written")]
pub struct Shortcut {
    pub key: u16,
    pub shift: bool,
    pub control: bool,
    pub alt: bool,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Written {
    Key(u16),
    Whole { key: u16, shift: bool, control: bool, alt: bool },
}

impl From<Written> for Shortcut {
    fn from(written: Written) -> Self {
        match written {
            Written::Key(key) => Self { key, shift: false, control: false, alt: false },
            Written::Whole { key, shift, control, alt } => Self { key, shift, control, alt },
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Play {
    pub push: bool,
    pub talk: Option<u16>,
    pub mute: Option<Shortcut>,
    pub deafen: Option<Shortcut>,
    pub bare: bool,
    pub closes: bool,
    pub told: bool,
    pub chat: Option<Shortcut>,
    pub chat_at: Option<(i32, i32)>,
    pub voices_at: Option<(i32, i32)>,
}

impl Default for Play {
    fn default() -> Self {
        let tilde = Shortcut { key: 0xC0, shift: true, control: false, alt: false };
        Self {
            push: false,
            talk: None,
            mute: None,
            deafen: None,
            bare: false,
            closes: false,
            told: false,
            chat: Some(tilde),
            chat_at: None,
            voices_at: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Gone {
    pub group: u64,
    pub id: EndpointId,
    pub at: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Profile {
    pub line: String,
    pub photo: Vec<u8>,
}

impl Profile {
    pub fn is_sound(&self) -> bool {
        let photo = self.photo.is_empty() || self.photo.starts_with(&[0xFF, 0xD8, 0xFF]);
        plain(&self.line, LONGEST_LINE) == self.line && photo && self.photo.len() <= LARGEST_PHOTO
    }

    pub fn is_empty(&self) -> bool {
        self.line.is_empty() && self.photo.is_empty()
    }

    pub fn all(home: &Path) -> Vec<(EndpointId, Self)> {
        let entries = fs::read_dir(home.join("faces")).into_iter().flatten().flatten();
        let read = |entry: fs::DirEntry| {
            let id = entry.file_name().to_str()?.parse().ok()?;
            Some((id, postcard::from_bytes(&fs::read(entry.path()).ok()?).ok()?))
        };
        entries.filter_map(read).collect()
    }

    pub fn write(&self, home: &Path, id: EndpointId, disk: &Disk) {
        let written = postcard::to_stdvec(self).expect("a profile can be written down");
        disk.replace(home.join("faces").join(id.to_string()), written);
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub name: String,
    pub username: Option<String>,
    pub online: bool,
    pub greeted: bool,
    pub hidden: bool,
    pub port: u16,
    pub downloads: PathBuf,
    pub friends: Vec<Friend>,
    pub groups: Vec<Group>,
    pub usernames: HashMap<EndpointId, String>,
    pub names: HashMap<EndpointId, String>,
    pub lists: Vec<List>,
    pub asks: HashSet<EndpointId>,
    pub gone: Vec<Gone>,
    pub cleared: HashMap<u64, u64>,
    pub named: HashMap<u64, u64>,
    pub choice: Choice,
    pub volumes: HashMap<EndpointId, f32>,
    pub silent: bool,
    pub hushed: bool,
    pub unheard: HashSet<Cue>,
    pub smooth: bool,
    pub pace: Option<u32>,
    pub unpublished: bool,
    pub asks_first: bool,
    pub phones: HashSet<EndpointId>,
    pub ours: Vec<RelayUrl>,
    pub relay: Option<RelayUrl>,
    pub relays: HashMap<EndpointId, RelayUrl>,
    pub mood: Mood,
    pub nicks: HashMap<EndpointId, String>,
    pub play: Play,
    pub folded: bool,
    pub tucked: bool,
    pub quiet: HashSet<Place>,
    pub rushes: bool,
    pub plain_links: bool,
}

impl Saved {
    pub fn read(folder: &Path) -> Result<Self> {
        match fs::read(folder.join("tincan.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("tincan.json is damaged"),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("reading tincan.json"),
        }
    }

    pub fn write(&self, folder: &Path, disk: &Disk) {
        let written = serde_json::to_vec_pretty(self).expect("settings can be written down");
        disk.replace(folder.join("tincan.json"), written);
    }

    pub fn friend(&self, id: EndpointId) -> Option<&Friend> {
        self.friends.iter().find(|friend| friend.id() == id)
    }

    pub fn group(&self, id: u64) -> Option<&Group> {
        self.groups.iter().find(|group| group.id == id)
    }

    pub fn knows(&self, id: EndpointId) -> bool {
        self.friend(id).is_some() || self.groups.iter().any(|group| group.has(id))
    }

    pub fn takes(&self, id: EndpointId) -> bool {
        self.friend(id).is_some() && !self.asks.contains(&id)
    }

    pub fn went(&mut self, group: u64, id: EndpointId, at: u64) {
        self.gone.retain(|gone| (gone.group, gone.id) != (group, id));
        self.gone.push(Gone { group, id, at });
    }

    pub fn has_gone(&self, group: &Group, id: EndpointId) -> bool {
        let gone = self.gone.iter().find(|gone| (gone.group, gone.id) == (group.id, id));
        gone.is_some_and(|gone| gone.at >= group.joined(id))
    }

    pub fn known(&self) -> impl Iterator<Item = &Friend> {
        self.friends.iter().chain(self.groups.iter().flat_map(|group| &group.members))
    }

    pub fn refresh(&mut self, name: &str, addr: &EndpointAddr) {
        let known = self.friends.iter_mut().chain(self.groups.iter_mut().flat_map(|group| &mut group.members));
        for person in known.filter(|person| person.id() == addr.id) {
            person.name = name.into();
            if !addr.is_empty() {
                person.addr = addr.clone();
            }
        }
    }
}

pub fn secret(folder: &Path) -> Result<SecretKey> {
    let path = folder.join("key");
    match fs::read(&path) {
        Ok(bytes) => Ok(SecretKey::from_bytes(bytes.as_slice().try_into().context("The key file is damaged.")?)),
        Err(error) if error.kind() == ErrorKind::NotFound => {
            let key = SecretKey::generate();
            replace(&path, &key.to_bytes())?;
            Ok(key)
        }
        Err(error) => Err(error).context("reading the key"),
    }
}

pub fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
    let fresh = path.with_extension("new");
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    let mut file = options.open(&fresh)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    Ok(fs::rename(fresh, path)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_from_before_shortcuts_are_still_read() {
        let play: Play = serde_json::from_str(r#"{"mute": 77, "talk": 6}"#).unwrap();
        let mute = Shortcut { key: 77, shift: false, control: false, alt: false };
        assert_eq!((play.mute, play.talk, play.deafen), (Some(mute), Some(6), None));
        let play = Play { deafen: Some(Shortcut { control: true, ..mute }), ..play };
        assert_eq!(serde_json::from_str::<Play>(&serde_json::to_string(&play).unwrap()).unwrap(), play);
    }
}
