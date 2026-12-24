use anyhow::{Context, Result};
use iroh::{EndpointAddr, EndpointId, SecretKey};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
};

pub const MOST_MEMBERS: usize = 8;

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
}

impl Group {
    pub fn has(&self, id: EndpointId) -> bool {
        self.members.iter().any(|member| member.id() == id)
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
}

impl Saved {
    pub fn read(folder: &Path) -> Result<Self> {
        match fs::read(folder.join("tincan.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).context("tincan.json is damaged"),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("reading tincan.json"),
        }
    }

    pub fn write(&self, folder: &Path) -> Result<()> {
        replace(&folder.join("tincan.json"), &serde_json::to_vec_pretty(self)?)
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

fn replace(path: &Path, bytes: &[u8]) -> Result<()> {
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
