use crate::{
    disk::Disk,
    files::Item,
    hub::{Flow, Place, Transfer, TransferKey},
    wire::{LONGEST_TEXT, Room, plain},
};
use anyhow::{Context, Result};
use iroh::{EndpointId, SecretKey, Signature};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

pub const MOST_NAMES: usize = 100;
pub const LONGEST_FILE_NAME: usize = 200;
const MOST_MARKS: usize = 5000;
const PAGE: usize = 100;
const MOST_FOUND: usize = 100;
const LONGEST_QUOTE: usize = 200;

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Body {
    Text(String),
    Files(Bundle),
    Reply { to: u64, text: String },
    Edit { of: u64, text: String },
    Erase { of: u64 },
    React { of: u64, with: Reaction, on: bool },
}

impl Body {
    pub fn about(&self) -> Option<u64> {
        match self {
            Self::Edit { of, .. } | Self::Erase { of } | Self::React { of, .. } => Some(*of),
            Self::Text(_) | Self::Files(_) | Self::Reply { .. } => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Reaction {
    Heart,
    Yes,
    Laugh,
    Party,
    Fire,
    Sad,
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
            Body::Text(text) | Body::Reply { text, .. } | Body::Edit { text, .. } => {
                !text.is_empty() && text.len() <= LONGEST_TEXT
            }
            Body::Erase { .. } | Body::React { .. } => true,
            Body::Files(bundle) => {
                (1..=MOST_NAMES).contains(&bundle.names.len())
                    && bundle.names.iter().all(|name| plain(name, LONGEST_FILE_NAME) == *name)
            }
        };
        let sealed = match (room, &self.seal) {
            (Room::Direct, _) => self.from == by && !matches!(self.body, Body::Files(_)),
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
    pub answers: Option<u64>,
    pub quoted: Option<(EndpointId, String)>,
    pub edited: bool,
    pub reactions: Vec<(Reaction, Vec<EndpointId>)>,
}

pub type Stamp = (u64, u64);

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

    pub fn id(&self) -> u64 {
        match self {
            Self::Said(said) => said.mark,
            Self::Files(transfer) => transfer.key.id,
        }
    }

    fn has(&self, sought: &str) -> bool {
        let has = |text: &str| text.to_lowercase().contains(sought);
        match self {
            Self::Said(said) => has(&said.text),
            Self::Files(transfer) => transfer.names.iter().any(|name| has(name)),
        }
    }
}

impl Kept {
    pub fn transfer(&self, place: Place, mark: u64, me: EndpointId) -> Option<Transfer> {
        let Body::Files(bundle) = &self.letter.body else { return None };
        let from = self.letter.from;
        Some(Transfer {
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
        })
    }
}

#[derive(Serialize, Deserialize)]
enum Line {
    Letter(Kept),
    File(Transfer),
    Erased(u64),
}

#[derive(Default)]
struct Talk {
    letters: HashMap<u64, Kept>,
    files: HashMap<TransferKey, Transfer>,
    about: HashMap<u64, Vec<u64>>,
    erased: HashSet<u64>,
}

impl Talk {
    fn read(&mut self, room: Room, text: &[u8]) -> bool {
        let lines: Vec<_> = text.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()).collect();
        for line in &lines {
            match serde_json::from_slice(line) {
                Ok(Line::Letter(kept)) => self.insert(kept.letter.mark(room), kept),
                Ok(Line::File(transfer)) => drop(self.files.insert(transfer.key, transfer)),
                Ok(Line::Erased(mark)) => drop(self.erased.insert(mark)),
                Err(error) => log::warn!("a line of a conversation is damaged: {error}"),
            }
        }
        let kept = self.letters.len() + self.files.len() + self.erased.len();
        lines.len() == kept && text.last().is_none_or(|byte| *byte == b'\n')
    }

    fn insert(&mut self, mark: u64, kept: Kept) {
        let about = kept.letter.body.about();
        if self.letters.insert(mark, kept).is_none()
            && let Some(of) = about
        {
            self.about.entry(of).or_default().push(mark);
        }
    }

    fn letters_about(&self, mark: u64) -> impl Iterator<Item = &Letter> {
        let mut letters: Vec<_> = self.about.get(&mark).into_iter().flatten().collect();
        letters.sort_unstable();
        let mut letters: Vec<_> = letters.into_iter().filter_map(|mark| self.letters.get(mark)).collect();
        letters.sort_by_key(|kept| kept.letter.at);
        letters.into_iter().map(|kept| &kept.letter)
    }

    fn erase(&mut self, mark: u64) {
        self.letters.remove(&mark);
        self.erased.insert(mark);
        for about in self.about.remove(&mark).unwrap_or_default() {
            if self.letters.get(&about).is_some_and(|kept| !matches!(kept.letter.body, Body::Erase { .. })) {
                self.letters.remove(&about);
                self.erased.insert(about);
            }
        }
    }

    fn said(&self, place: Place, me: EndpointId, mark: u64) -> Option<Said> {
        let kept = self.letters.get(&mark)?;
        let from = kept.letter.from;
        let (mut text, answers) = match &kept.letter.body {
            Body::Text(text) => (text, None),
            Body::Reply { to, text } => (text, Some(*to)),
            _ => return None,
        };
        let mut edited = false;
        let mut reactions: BTreeMap<Reaction, Vec<EndpointId>> = BTreeMap::new();
        for letter in self.letters_about(mark) {
            match &letter.body {
                Body::Edit { text: newer, .. } if letter.from == from => (text, edited) = (newer, true),
                Body::React { with, on, .. } => {
                    let people = reactions.entry(*with).or_default();
                    people.retain(|id| *id != letter.from);
                    if *on {
                        people.push(letter.from);
                    }
                }
                _ => {}
            }
        }
        reactions.retain(|_, people| !people.is_empty());
        let (at, arrived, text) = (kept.at, kept.arrived, text.clone());
        let quoted = answers.and_then(|mark| self.quoted(place, me, mark));
        let reactions = reactions.into_iter().collect();
        Some(Said { place, mark, from, text, at, arrived, answers, quoted, edited, reactions })
    }

    fn quoted(&self, place: Place, me: EndpointId, mark: u64) -> Option<(EndpointId, String)> {
        if let Some(transfer) = self.transfer(place, me, mark) {
            let from = if transfer.mine { me } else { transfer.key.peer };
            return Some((from, transfer.title().chars().take(LONGEST_QUOTE).collect()));
        }
        let letter = &self.letters.get(&mark)?.letter;
        let (Body::Text(first) | Body::Reply { text: first, .. }) = &letter.body else { return None };
        let newer = self.letters_about(mark).filter(|edit| edit.from == letter.from);
        let newer = newer.filter_map(|edit| if let Body::Edit { text, .. } = &edit.body { Some(text) } else { None });
        Some((letter.from, newer.last().unwrap_or(first).chars().take(LONGEST_QUOTE).collect()))
    }

    fn stamps(&self) -> Vec<Stamp> {
        let letters = self.letters.iter().filter(|(_, kept)| kept.letter.body.about().is_none());
        let letters = letters.map(|(mark, kept)| (kept.at, *mark));
        let mut stamps: Vec<_> = letters.chain(self.files.values().map(|file| (file.at, file.key.id))).collect();
        stamps.sort_unstable();
        stamps
    }

    fn transfer(&self, place: Place, me: EndpointId, id: u64) -> Option<Transfer> {
        let kept = self.letters.get(&id).and_then(|kept| kept.transfer(place, id, me));
        kept.or_else(|| self.files.values().find(|file| file.key.id == id).cloned())
    }

    fn shown(&self, place: Place, me: EndpointId, id: u64) -> Option<Shown> {
        self.said(place, me, id).map(Shown::Said).or_else(|| self.transfer(place, me, id).map(Shown::Files))
    }

    fn write(&self) -> Vec<u8> {
        let letters = self.letters.values().cloned().map(Line::Letter);
        let files = self.files.values().cloned().map(Line::File);
        let mut text = Vec::new();
        for line in letters.chain(files).chain(self.erased.iter().copied().map(Line::Erased)) {
            line.write(&mut text);
        }
        text
    }
}

impl Line {
    fn write(&self, text: &mut Vec<u8>) {
        serde_json::to_writer(&mut *text, self).expect("a line of a conversation can be written down");
        text.push(b'\n');
    }
}

pub struct Talks {
    folder: PathBuf,
    disk: Disk,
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
    pub fn read(home: &Path, disk: Disk) -> Result<Self> {
        let folder = home.join("talks");
        fs::create_dir_all(&folder).with_context(|| format!("{} could not be made", folder.display()))?;
        let mut talks = HashMap::new();
        for entry in fs::read_dir(&folder)? {
            let path = entry?.path();
            let Some(place) = place(&path) else { continue };
            let mut talk = Talk::default();
            let is_tidy = talk.read(room(place), &fs::read(&path)?);
            if !is_tidy {
                disk.replace(path, talk.write());
            }
            talks.insert(place, talk);
        }
        Ok(Self { folder, disk, talks })
    }

    pub fn stop_all_but(&mut self, moving: impl Fn(TransferKey) -> Option<Flow>) {
        for transfer in self.talks.values_mut().flat_map(|talk| talk.files.values_mut()) {
            if !transfer.flow.is_over() {
                let stopped = || Flow::Stopped("Tincan was closed before it was done.".into());
                transfer.flow = moving(transfer.key).unwrap_or_else(stopped);
            }
        }
    }

    fn append(&self, place: Place, line: &Line) {
        let mut text = Vec::new();
        line.write(&mut text);
        self.disk.append(self.folder.join(file_name(place)), text);
    }

    pub fn keep(&mut self, place: Place, kept: Kept) {
        let mark = kept.letter.mark(room(place));
        self.append(place, &Line::Letter(kept.clone()));
        self.talks.entry(place).or_default().insert(mark, kept);
    }

    pub fn erase(&mut self, place: Place, mark: u64) {
        let talk = self.talks.entry(place).or_default();
        talk.erase(mark);
        self.disk.replace(self.folder.join(file_name(place)), talk.write());
    }

    pub fn is_erased(&self, place: Place, mark: u64, letter: &Letter) -> bool {
        let Some(talk) = self.talks.get(&place) else { return false };
        let taken_back = |other: &Letter| other.from == letter.from && matches!(other.body, Body::Erase { .. });
        talk.erased.contains(&mark)
            || (!matches!(letter.body, Body::Erase { .. })
                && letter.body.about().is_some_and(|of| talk.erased.contains(&of)))
            || talk.letters_about(mark).any(taken_back)
    }

    pub fn said(&self, place: Place, me: EndpointId, mark: u64) -> Option<Said> {
        self.talks.get(&place)?.said(place, me, mark)
    }

    pub fn places(&self) -> impl Iterator<Item = Place> {
        self.talks.keys().copied()
    }

    pub fn page(
        &self,
        place: Place,
        me: EndpointId,
        before: Option<Stamp>,
        to: Option<u64>,
    ) -> (Vec<Shown>, Option<Stamp>) {
        let Some(talk) = self.talks.get(&place) else { return (Vec::new(), None) };
        let mut stamps = talk.stamps();
        if let Some(before) = before {
            stamps.truncate(stamps.partition_point(|stamp| *stamp < before));
        }
        let sought = to.and_then(|id| stamps.iter().position(|stamp| stamp.1 == id));
        let start = sought.unwrap_or(stamps.len()).min(stamps.len()).saturating_sub(PAGE);
        let shown = stamps[start..].iter().filter_map(|(_, id)| talk.shown(place, me, *id)).collect();
        (shown, (start > 0).then(|| stamps[start]))
    }

    pub fn seek(&self, place: Place, me: EndpointId, sought: &str) -> Vec<Shown> {
        let Some(talk) = self.talks.get(&place) else { return Vec::new() };
        let sought = sought.to_lowercase();
        let shown = talk.stamps().into_iter().rev().filter_map(|(_, id)| talk.shown(place, me, id));
        shown.filter(|shown| shown.has(&sought)).take(MOST_FOUND).collect()
    }

    pub fn keep_file(&mut self, transfer: &Transfer) {
        self.append(transfer.place, &Line::File(transfer.clone()));
        self.talks.entry(transfer.place).or_default().files.insert(transfer.key, transfer.clone());
    }

    pub fn clear(&mut self, place: Place) {
        self.talks.remove(&place);
        self.disk.remove(self.folder.join(file_name(place)));
    }

    pub fn paths(&self, place: Place) -> Vec<PathBuf> {
        let Some(talk) = self.talks.get(&place) else { return Vec::new() };
        let posted =
            talk.letters.values().filter_map(|kept| kept.items.as_ref()).flatten().map(|item| item.path.clone());
        let sent = talk.files.values().filter_map(|transfer| match &transfer.flow {
            Flow::Kept(paths) => Some(paths.clone()),
            _ => None,
        });
        posted.chain(sent.flatten()).collect()
    }

    pub fn file(&self, key: TransferKey) -> Option<&Transfer> {
        self.talks.get(&Place::Peer(key.peer))?.files.get(&key)
    }

    pub fn get(&self, place: Place, mark: u64) -> Option<&Kept> {
        self.talks.get(&place)?.letters.get(&mark)
    }

    pub fn all(&self) -> impl Iterator<Item = (Place, u64, &Kept)> {
        self.talks.iter().flat_map(|(place, talk)| talk.letters.iter().map(|(mark, kept)| (*place, *mark, kept)))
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
        let erased = self.talks.get(&Place::Group(group)).into_iter().flat_map(|talk| &talk.erased);
        (since, have.into_iter().map(|(_, mark)| mark).chain(erased.take(MOST_MARKS).copied()).collect())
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
    use std::io::Write;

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
    fn a_message_is_changed_and_taken_back_by_its_writer_only() {
        let home = tempfile::tempdir().unwrap();
        let disk = Disk::start(|trouble| panic!("{trouble}")).unwrap();
        let (ann, ben) = (SecretKey::generate(), SecretKey::generate());
        let place = Place::Group(7);
        let mut talks = Talks::read(home.path(), disk.clone()).unwrap();
        let mut id = 1;
        let mut post = |talks: &mut Talks, key: &SecretKey, body: Body| {
            id += 1;
            let letter = Letter { at: id, ..Letter::new(key, GROUP, id, body) };
            let mark = letter.mark(GROUP);
            talks.keep(place, Kept { letter, at: 5, arrived: true, items: None });
            mark
        };
        let of = post(&mut talks, &ann, Body::Text("a tpyo".into()));
        post(&mut talks, &ann, Body::Edit { of, text: "a typo".into() });
        post(&mut talks, &ben, Body::Edit { of, text: "something else".into() });
        post(&mut talks, &ben, Body::React { of, with: Reaction::Heart, on: true });
        post(&mut talks, &ann, Body::React { of, with: Reaction::Fire, on: true });
        post(&mut talks, &ann, Body::React { of, with: Reaction::Fire, on: false });
        let said = talks.said(place, ann.public(), of).unwrap();
        assert_eq!((said.text.as_str(), said.edited), ("a typo", true));
        assert_eq!(said.reactions, vec![(Reaction::Heart, vec![ben.public()])]);

        let original = talks.get(place, of).unwrap().letter.clone();
        post(&mut talks, &ben, Body::Erase { of });
        assert!(!talks.is_erased(place, of, &original));
        post(&mut talks, &ann, Body::Erase { of });
        assert!(talks.is_erased(place, of, &original));
        talks.erase(place, of);
        disk.settle();
        let mut talks = Talks::read(home.path(), disk.clone()).unwrap();
        assert!(
            talks.said(place, ann.public(), of).is_none() && talks.page(place, ann.public(), None, None).0.is_empty()
        );
        assert!(talks.have(7, 0).1.contains(&of));
        let kept = fs::read_to_string(home.path().join("talks").join(file_name(place))).unwrap();
        assert!(!kept.contains("typo") && !kept.contains("tpyo"));
        let late = Letter::new(&ben, GROUP, 99, Body::React { of, with: Reaction::Sad, on: true });
        assert!(talks.is_erased(place, late.mark(GROUP), &late));
        talks.clear(place);
    }

    #[test]
    fn conversations_stay_and_are_caught_up() {
        let home = tempfile::tempdir().unwrap();
        let disk = Disk::start(|trouble| panic!("{trouble}")).unwrap();
        let key = SecretKey::generate();
        let (friend, group) = (Place::Peer(key.public()), Place::Group(7));
        let mut talks = Talks::read(home.path(), disk.clone()).unwrap();
        let keep = |letter, arrived| Kept { letter, at: 5, arrived, items: None };
        let waits = text(&key, Room::Direct, 1);
        talks.keep(friend, keep(waits.clone(), false));
        for id in 0..3 {
            talks.keep(group, keep(text(&key, GROUP, id), true));
        }
        disk.settle();
        let path = home.path().join("talks").join(file_name(group));
        fs::OpenOptions::new().append(true).open(&path).unwrap().write_all(b"{\"Letter\":").unwrap();

        let mut talks = Talks::read(home.path(), disk.clone()).unwrap();
        assert_eq!(talks.waiting(key.public()), vec![waits.clone()]);
        talks.keep(friend, keep(waits, true));
        let (since, marks) = talks.have(7, 0);
        assert_eq!((since, marks.len()), (0, 3));
        assert_eq!(talks.missing(7, 0, &marks[..2].iter().copied().collect()).len(), 1);
        assert_eq!(talks.missing(7, now() + 1000, &HashSet::new()).len(), 0);
        disk.settle();

        let mut talks = Talks::read(home.path(), disk.clone()).unwrap();
        assert!(talks.waiting(key.public()).is_empty());
        disk.settle();
        assert_eq!(fs::read_to_string(&path).unwrap().lines().count(), 3);
        talks.clear(group);
        disk.settle();
        assert!(!path.exists() && talks.have(7, 0).1.is_empty());
    }

    #[test]
    fn older_messages_come_in_pages_and_are_found() {
        let home = tempfile::tempdir().unwrap();
        let disk = Disk::start(|trouble| panic!("{trouble}")).unwrap();
        let key = SecretKey::generate();
        let (me, place) = (key.public(), Place::Peer(key.public()));
        let mut talks = Talks::read(home.path(), disk).unwrap();
        let mut marks = Vec::new();
        for id in 0..250 {
            let letter = Letter::new(&key, Room::Direct, id, Body::Text(format!("Letter {id}")));
            marks.push(letter.mark(Room::Direct));
            talks.keep(place, Kept { letter, at: id, arrived: true, items: None });
        }
        let (newest, before) = talks.page(place, me, None, None);
        assert_eq!((newest.len(), newest[0].at(), before), (100, 150, Some((150, marks[150]))));
        let (older, before) = talks.page(place, me, before, None);
        assert_eq!((older.len(), older[0].at()), (100, 50));
        let (oldest, before) = talks.page(place, me, before, None);
        assert_eq!((oldest.len(), before), (50, None));
        let (far, before) = talks.page(place, me, Some((150, marks[150])), Some(marks[120]));
        assert_eq!((far.len(), far[0].at(), before.is_some()), (130, 20, true));

        let found = talks.seek(place, me, "lETTer 24");
        assert_eq!(
            found.iter().map(Shown::at).collect::<Vec<_>>(),
            [249, 248, 247, 246, 245, 244, 243, 242, 241, 240, 24]
        );
        let answer = Letter::new(&key, Room::Direct, 999, Body::Reply { to: marks[3], text: "yes".into() });
        let mark = answer.mark(Room::Direct);
        talks.keep(place, Kept { letter: answer, at: 999, arrived: true, items: None });
        assert_eq!(talks.said(place, me, mark).unwrap().quoted, Some((me, "Letter 3".into())));

        let (peer, writer) = (SecretKey::generate().public(), key);
        for (id, mine, names, quoted) in [
            (7, false, vec!["a.txt".to_owned()], (peer, "a.txt")),
            (8, true, vec!["a.txt".to_owned(), "b.txt".to_owned()], (me, "a.txt and 1 more")),
        ] {
            let key = TransferKey { peer, id };
            let files = names.len() as u64;
            talks.keep_file(&Transfer { key, place, mine, names, files, bytes: 1, at: 1000, flow: Flow::Queued });
            let body = Body::Reply { to: id, text: "nice".into() };
            let answer = Letter::new(&writer, Room::Direct, 1000 + id, body);
            let mark = answer.mark(Room::Direct);
            talks.keep(place, Kept { letter: answer, at: 1000, arrived: true, items: None });
            assert_eq!(talks.said(place, me, mark).unwrap().quoted, Some((quoted.0, quoted.1.into())));
        }
    }
}
