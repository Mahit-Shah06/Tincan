use crate::{
    files::Item,
    hub::{Flow, Place, Transfer, TransferKey},
    saved,
    wire::{LONGEST_TEXT, Room, plain},
};
use anyhow::{Context, Result};
use iroh::{EndpointId, SecretKey, Signature};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MOST_NAMES: usize = 100;
pub const LONGEST_FILE_NAME: usize = 200;
const MOST_MARKS: usize = 5000;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    Text(String),
    Files(Bundle),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Bundle {
    pub names: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    pub digest: [u8; 32],
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Letter {
    pub from: EndpointId,
    pub at: u64,
    pub body: Body,
    id: u64,
    seal: Option<Signature>,
}

impl Letter {
    pub fn new(key: &SecretKey, room: Room, id: u64, body: Body) -> Self {
        let mut letter = Self { from: key.public(), at: now(), body, id, seal: None };
        if matches!(room, Room::Group(_)) {
            letter.seal = Some(key.sign(&letter.sealed(room)));
        }
        letter
    }

    fn sealed(&self, room: Room) -> Vec<u8> {
        let all = ("tincan-letter/1", room, self.from, self.at, self.id, &self.body);
        postcard::to_stdvec(&all).expect("a letter can be written down")
    }

    pub fn mark(&self, room: Room) -> u64 {
        let hash = blake3::hash(&self.sealed(room));
        u64::from_be_bytes(*hash.as_bytes().first_chunk().expect("a hash is long enough"))
    }

    pub fn is_sound(&self, room: Room, by: EndpointId) -> bool {
        let written = match &self.body {
            Body::Text(text) => !text.is_empty() && text.len() <= LONGEST_TEXT,
            Body::Files(bundle) => {
                (1..=MOST_NAMES).contains(&bundle.names.len())
                    && bundle.names.iter().all(|name| plain(name, LONGEST_FILE_NAME) == *name)
            }
        };
        let sealed = match (room, &self.seal) {
            (Room::Direct, _) => self.from == by && matches!(self.body, Body::Text(_)),
            (Room::Group(_), Some(seal)) => self.from.verify(&self.sealed(room), seal).is_ok(),
            (Room::Group(_), None) => false,
        };
        written && sealed
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Kept {
    pub letter: Letter,
    pub at: u64,
    pub arrived: bool,
    pub items: Option<Vec<Item>>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    pub place: Place,
    pub mark: u64,
    pub from: EndpointId,
    pub text: String,
    pub at: u64,
    pub arrived: bool,
}

#[derive(Clone, Debug)]
pub enum Shown {
    Said(Said),
    Files(Transfer),
}

impl Shown {
    pub fn at(&self) -> u64 {
        match self {
            Self::Said(said) => said.at,
            Self::Files(transfer) => transfer.at,
        }
    }
}

impl Kept {
    pub fn shown(&self, place: Place, mark: u64, me: EndpointId) -> Shown {
        let from = self.letter.from;
        match &self.letter.body {
            Body::Text(text) => {
                Shown::Said(Said { place, mark, from, text: text.clone(), at: self.at, arrived: self.arrived })
            }
            Body::Files(bundle) => Shown::Files(Transfer {
                key: TransferKey { peer: from, id: mark },
                place,
                mine: from == me,
                names: bundle.names.clone(),
                files: bundle.files,
                bytes: bundle.bytes,
                at: self.at,
                flow: match &self.items {
                    Some(items) => Flow::Kept(items.first().map(Item::top).into_iter().collect()),
                    None => Flow::Offered,
                },
            }),
        }
    }
}

#[derive(Serialize, Deserialize)]
enum Line {
    Letter(Kept),
    File(Transfer),
}

#[derive(Default)]
struct Talk {
    letters: HashMap<u64, Kept>,
    files: HashMap<TransferKey, Transfer>,
}

impl Talk {
    fn read(&mut self, room: Room, text: &[u8]) -> bool {
        let lines: Vec<_> = text.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()).collect();
        for line in &lines {
            match serde_json::from_slice(line) {
                Ok(Line::Letter(kept)) => drop(self.letters.insert(kept.letter.mark(room), kept)),
                Ok(Line::File(transfer)) => drop(self.files.insert(transfer.key, transfer)),
                Err(error) => log::warn!("a line of a conversation is damaged: {error}"),
            }
        }
        lines.len() == self.letters.len() + self.files.len() && text.last().is_none_or(|byte| *byte == b'\n')
    }

    fn write(&self) -> Result<Vec<u8>> {
        let letters = self.letters.values().cloned().map(Line::Letter);
        let files = self.files.values().cloned().map(Line::File);
        let mut text = Vec::new();
        for line in letters.chain(files) {
            serde_json::to_writer(&mut text, &line)?;
            text.push(b'\n');
        }
        Ok(text)
    }
}

pub struct Talks {
    folder: PathBuf,
    talks: HashMap<Place, Talk>,
}

fn room(place: Place) -> Room {
    match place {
        Place::Peer(_) => Room::Direct,
        Place::Group(id) => Room::Group(id),
    }
}

fn file_name(place: Place) -> String {
    match place {
        Place::Peer(id) => format!("peer-{id}.jsonl"),
        Place::Group(id) => format!("group-{id}.jsonl"),
    }
}

fn place(path: &Path) -> Option<Place> {
    let (kind, id) = path.file_name()?.to_str()?.strip_suffix(".jsonl")?.split_once('-')?;
    match kind {
        "peer" => id.parse().ok().map(Place::Peer),
        "group" => id.parse().ok().map(Place::Group),
        _ => None,
    }
}

impl Talks {
    pub fn read(home: &Path) -> Result<Self> {
        let folder = home.join("talks");
        fs::create_dir_all(&folder).with_context(|| format!("{} could not be made", folder.display()))?;
        let mut talks = HashMap::new();
        for entry in fs::read_dir(&folder)? {
            let path = entry?.path();
            let Some(place) = place(&path) else { continue };
            let mut talk = Talk::default();
            let is_tidy = talk.read(room(place), &fs::read(&path)?);
            if !is_tidy {
                saved::replace(&path, &talk.write()?)?;
            }
            for transfer in talk.files.values_mut() {
                if matches!(transfer.flow, Flow::Offered | Flow::Going | Flow::Paused | Flow::Waiting) {
                    transfer.flow = Flow::Stopped("Tincan was closed before it was done.".into());
                }
            }
            talks.insert(place, talk);
        }
        Ok(Self { folder, talks })
    }

    fn append(&self, place: Place, line: &Line) -> Result<()> {
        let mut text = serde_json::to_vec(line)?;
        text.push(b'\n');
        let mut options = fs::OpenOptions::new();
        options.create(true).append(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        Ok(options.open(self.folder.join(file_name(place)))?.write_all(&text)?)
    }

    pub fn keep(&mut self, place: Place, kept: Kept) -> Result<()> {
        let written = self.append(place, &Line::Letter(kept.clone()));
        self.talks.entry(place).or_default().letters.insert(kept.letter.mark(room(place)), kept);
        written
    }

    pub fn keep_file(&mut self, transfer: &Transfer) -> Result<()> {
        let written = self.append(transfer.place, &Line::File(transfer.clone()));
        self.talks.entry(transfer.place).or_default().files.insert(transfer.key, transfer.clone());
        written
    }

    pub fn clear(&mut self, place: Place) -> Result<()> {
        self.talks.remove(&place);
        match fs::remove_file(self.folder.join(file_name(place))) {
            Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
            _ => Ok(()),
        }
    }

    pub fn get(&self, place: Place, mark: u64) -> Option<&Kept> {
        self.talks.get(&place)?.letters.get(&mark)
    }

    pub fn all(&self) -> impl Iterator<Item = (Place, u64, &Kept)> {
        self.talks.iter().flat_map(|(place, talk)| talk.letters.iter().map(|(mark, kept)| (*place, *mark, kept)))
    }

    pub fn files(&self) -> impl Iterator<Item = &Transfer> {
        self.talks.values().flat_map(|talk| talk.files.values())
    }

    pub fn waiting(&self, id: EndpointId) -> Vec<Letter> {
        let letters = self.talks.get(&Place::Peer(id)).into_iter().flat_map(|talk| talk.letters.values());
        let mut waiting: Vec<_> = letters.filter(|kept| !kept.arrived).map(|kept| kept.letter.clone()).collect();
        waiting.sort_by_key(|letter| letter.at);
        waiting
    }

    pub fn waited_for(&self) -> impl Iterator<Item = EndpointId> {
        self.talks.iter().filter_map(|(place, talk)| match place {
            Place::Peer(id) if talk.letters.values().any(|kept| !kept.arrived) => Some(*id),
            _ => None,
        })
    }

    pub fn have(&self, group: u64, mut since: u64) -> (u64, Vec<u64>) {
        let letters = self.talks.get(&Place::Group(group)).into_iter().flat_map(|talk| &talk.letters);
        let mut have: Vec<_> = letters.map(|(mark, kept)| (kept.letter.at, *mark)).collect();
        have.sort_unstable();
        if have.len() > MOST_MARKS {
            have.drain(..have.len() - MOST_MARKS);
            since = since.max(have[0].0);
        }
        (since, have.into_iter().map(|(_, mark)| mark).collect())
    }

    pub fn missing(&self, group: u64, since: u64, have: &HashSet<u64>) -> Vec<Letter> {
        let letters = self.talks.get(&Place::Group(group)).into_iter().flat_map(|talk| &talk.letters);
        let missing = letters.filter(|(mark, kept)| kept.letter.at >= since && !have.contains(mark));
        let mut missing: Vec<_> = missing.map(|(_, kept)| kept.letter.clone()).collect();
        missing.sort_by_key(|letter| letter.at);
        missing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GROUP: Room = Room::Group(7);

    fn text(key: &SecretKey, room: Room, id: u64) -> Letter {
        Letter::new(key, room, id, Body::Text(format!("letter {id}")))
    }

    #[test]
    fn a_letter_cannot_be_changed_on_its_way() {
        let (ann, ben) = (SecretKey::generate(), SecretKey::generate());
        let letter = text(&ann, GROUP, 1);
        assert!(letter.is_sound(GROUP, ben.public()));
        assert!(!letter.is_sound(Room::Group(8), ben.public()));
        let changed = Letter { body: Body::Text("something else".into()), ..letter.clone() };
        assert!(!changed.is_sound(GROUP, ben.public()));
        let moved = Letter { at: letter.at + 1, ..letter.clone() };
        assert!(!moved.is_sound(GROUP, ben.public()));
        let posed = Letter { from: ann.public(), ..text(&ben, GROUP, 1) };
        assert!(!posed.is_sound(GROUP, ben.public()));
        let direct = text(&ann, Room::Direct, 2);
        assert!(direct.is_sound(Room::Direct, ann.public()) && !direct.is_sound(Room::Direct, ben.public()));
        assert!(!direct.is_sound(GROUP, ann.public()));
    }

    #[test]
    fn conversations_stay_and_are_caught_up() {
        let home = tempfile::tempdir().unwrap();
        let key = SecretKey::generate();
        let (friend, group) = (Place::Peer(key.public()), Place::Group(7));
        let mut talks = Talks::read(home.path()).unwrap();
        let keep = |letter, arrived| Kept { letter, at: 5, arrived, items: None };
        let waits = text(&key, Room::Direct, 1);
        talks.keep(friend, keep(waits.clone(), false)).unwrap();
        for id in 0..3 {
            talks.keep(group, keep(text(&key, GROUP, id), true)).unwrap();
        }
        let path = home.path().join("talks").join(file_name(group));
        fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"Letter\":").unwrap();

        let mut talks = Talks::read(home.path()).unwrap();
        assert_eq!(talks.waiting(key.public()), vec![waits.clone()]);
        talks.keep(friend, keep(waits, true)).unwrap();
        let (since, marks) = talks.have(7, 0);
        assert_eq!((since, marks.len()), (0, 3));
        assert_eq!(talks.missing(7, 0, &marks[..2].iter().copied().collect()).len(), 1);
        assert_eq!(talks.missing(7, now() + 1000, &HashSet::new()).len(), 0);

        let mut talks = Talks::read(home.path()).unwrap();
        assert!(talks.waiting(key.public()).is_empty());
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 3);
        talks.clear(group).unwrap();
        assert!(!path.exists() && talks.have(7, 0).1.is_empty());
    }
}
