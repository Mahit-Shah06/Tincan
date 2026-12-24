use crate::wire::{self, LONGEST};
use anyhow::{Context, Result, anyhow, bail, ensure};
use bytes::Bytes;
use iroh::endpoint::{Connection, RecvStream, SendStream, VarInt};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Seek, SeekFrom, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::SystemTime,
};
use tokio::{sync::mpsc, task::JoinHandle};

const PIECE: usize = 1024 * 1024;
const AHEAD: usize = 4;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    changed: Option<SystemTime>,
}

impl Item {
    pub fn top(&self) -> PathBuf {
        self.path.ancestors().nth(Path::new(&self.name).components().count() - 1).unwrap_or(&self.path).into()
    }
}

#[derive(Serialize, Deserialize)]
struct Header {
    name: String,
    size: u64,
}

pub fn gather(paths: &[PathBuf]) -> Result<Vec<Item>> {
    let mut items = Vec::new();
    for path in paths {
        let path = path.canonicalize().with_context(|| format!("{} could not be read", path.display()))?;
        let name = path.file_name().context("A whole drive cannot be sent.")?.to_string_lossy().into_owned();
        collect(&path, name, &mut items)?;
    }
    Ok(items)
}

fn collect(path: &Path, name: String, items: &mut Vec<Item>) -> Result<()> {
    let about = fs::symlink_metadata(path)?;
    if about.is_file() {
        items.push(Item { path: path.into(), name, size: about.len(), changed: about.modified().ok() });
    } else if about.is_dir() {
        let mut inside = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
        inside.sort_by_key(fs::DirEntry::file_name);
        for entry in inside {
            collect(&entry.path(), format!("{name}/{}", entry.file_name().to_string_lossy()), items)?;
        }
    }
    Ok(())
}

fn note(hasher: &mut blake3::Hasher, name: &str, size: u64) {
    hasher.update(&(name.len() as u64).to_le_bytes()).update(name.as_bytes()).update(&size.to_le_bytes());
}

pub fn digest(items: &[Item]) -> Result<[u8; 32]> {
    let mut hasher = blake3::Hasher::new();
    for item in items {
        note(&mut hasher, &item.name, item.size);
        let file = File::open(&item.path).with_context(|| format!("{} could not be opened", item.name))?;
        let read = std::io::copy(&mut file.take(item.size), &mut hasher)?;
        ensure!(read == item.size, "{} changed while it was read", item.name);
    }
    Ok(*hasher.finalize().as_bytes())
}

pub enum End {
    Whole,
    Cut,
}

struct Outgoing {
    stream: SendStream,
    whole: bool,
}

impl Drop for Outgoing {
    fn drop(&mut self) {
        if !self.whole {
            self.stream.reset(VarInt::from_u32(0)).ok();
        }
    }
}

pub async fn send(conn: Connection, id: u64, items: Arc<Vec<Item>>, from: u64, done: Arc<AtomicU64>) -> Result<End> {
    let Ok(stream) = conn.open_uni().await else { return Ok(End::Cut) };
    let mut outgoing = Outgoing { stream, whole: false };
    let mut head = vec![wire::FILES];
    head.extend(id.to_be_bytes());
    head.extend(from.to_be_bytes());
    if outgoing.stream.write_all(&head).await.is_err() {
        return Ok(End::Cut);
    }
    let (tx, mut rx) = mpsc::channel::<Bytes>(AHEAD);
    let reading = tokio::task::spawn_blocking(move || {
        let mut outlet = Outlet { piece: Vec::with_capacity(PIECE), skip: from, tx };
        for item in items.iter() {
            outlet.write_all(&wire::frame(&Header { name: item.name.clone(), size: item.size })?)?;
            outlet.file(item)?;
        }
        outlet.pass_on()
    });
    while let Some(piece) = rx.recv().await {
        let length = piece.len() as u64;
        if outgoing.stream.write_chunk(piece).await.is_err() {
            return Ok(End::Cut);
        }
        done.fetch_add(length, Ordering::Relaxed);
    }
    reading.await??;
    outgoing.stream.finish()?;
    outgoing.whole = true;
    match outgoing.stream.stopped().await {
        Ok(None) => Ok(End::Whole),
        _ => Ok(End::Cut),
    }
}

struct Outlet {
    piece: Vec<u8>,
    skip: u64,
    tx: mpsc::Sender<Bytes>,
}

impl Outlet {
    fn skipped(&mut self, length: u64) -> u64 {
        let skipped = self.skip.min(length);
        self.skip -= skipped;
        skipped
    }

    fn write_all(&mut self, bytes: &[u8]) -> Result<()> {
        let mut bytes = &bytes[self.skipped(bytes.len() as u64) as usize..];
        while !bytes.is_empty() {
            let length = bytes.len().min(PIECE - self.piece.len());
            self.piece.extend_from_slice(&bytes[..length]);
            bytes = &bytes[length..];
            self.pass_on_if_full()?;
        }
        Ok(())
    }

    fn file(&mut self, item: &Item) -> Result<()> {
        let skipped = self.skipped(item.size);
        let mut left = item.size - skipped;
        if left == 0 {
            return Ok(());
        }
        let mut file = File::open(&item.path).with_context(|| format!("{} could not be opened", item.name))?;
        let about = file.metadata()?;
        let same = about.len() == item.size && about.modified().ok() == item.changed;
        ensure!(same, "{} changed while it was sent", item.name);
        file.seek(SeekFrom::Start(skipped))?;
        while left > 0 {
            let room = (PIECE - self.piece.len()) as u64;
            let read = Read::by_ref(&mut file).take(room.min(left)).read_to_end(&mut self.piece)? as u64;
            ensure!(read > 0, "{} changed while it was sent", item.name);
            left -= read;
            self.pass_on_if_full()?;
        }
        Ok(())
    }

    fn pass_on_if_full(&mut self) -> Result<()> {
        if self.piece.len() < PIECE { Ok(()) } else { self.pass_on() }
    }

    fn pass_on(&mut self) -> Result<()> {
        let piece = std::mem::replace(&mut self.piece, Vec::with_capacity(PIECE));
        self.tx.blocking_send(piece.into()).context("the other side stopped")
    }
}

#[derive(Clone)]
pub struct Intake {
    tx: mpsc::Sender<Vec<u8>>,
    pub taken: Arc<AtomicU64>,
}

#[derive(Default)]
pub struct Taken {
    pub tops: Vec<PathBuf>,
    pub items: Vec<Item>,
}

impl Taken {
    fn throw_away(&self) {
        for top in &self.tops {
            let gone = if top.is_dir() { fs::remove_dir_all(top) } else { fs::remove_file(top) };
            if let Err(error) = gone {
                log::info!("{} is left behind: {error}", top.display());
            }
        }
    }
}

pub fn intake(into: PathBuf, files: u64, bytes: u64, digest: Option<[u8; 32]>) -> (Intake, JoinHandle<Result<Taken>>) {
    let (tx, rx) = mpsc::channel(AHEAD);
    let writing = tokio::task::spawn_blocking(move || {
        let mut hasher = digest.map(|_| blake3::Hasher::new());
        let mut taken = Taken::default();
        let mut kept = keep(Inlet { rx, piece: Vec::new(), at: 0 }, &into, (files, bytes), hasher.as_mut(), &mut taken);
        if hasher.map(|hasher| *hasher.finalize().as_bytes()) != digest {
            kept = kept.and(Err(anyhow!("What arrived is not what was sent.")));
        }
        if kept.is_err() && digest.is_some() {
            taken.throw_away();
        }
        kept.map(|()| taken)
    });
    (Intake { tx, taken: Arc::default() }, writing)
}

pub async fn receive(mut stream: RecvStream, intake: Intake, done: Arc<AtomicU64>) -> End {
    let mut from = [0; 8];
    if stream.read_exact(&mut from).await.is_err() || u64::from_be_bytes(from) != intake.taken.load(Ordering::Relaxed) {
        return End::Cut;
    }
    let mut piece = vec![0; PIECE];
    let mut length = 0;
    loop {
        let Ok(read) = stream.read(&mut piece[length..]).await else { return End::Cut };
        length += read.unwrap_or(0);
        done.fetch_add(read.unwrap_or(0) as u64, Ordering::Relaxed);
        if length == PIECE || read.is_none() {
            let Ok(room) = intake.tx.reserve().await else { return End::Whole };
            piece.truncate(length);
            room.send(std::mem::replace(&mut piece, vec![0; PIECE]));
            intake.taken.fetch_add(length as u64, Ordering::Relaxed);
            length = 0;
        }
        if read.is_none() {
            return End::Whole;
        }
    }
}

struct Inlet {
    rx: mpsc::Receiver<Vec<u8>>,
    piece: Vec<u8>,
    at: usize,
}

impl Inlet {
    fn more(&mut self) -> bool {
        while self.at == self.piece.len() {
            let Some(piece) = self.rx.blocking_recv() else { return false };
            (self.piece, self.at) = (piece, 0);
        }
        true
    }

    fn take(&mut self, most: usize) -> Result<&[u8]> {
        ensure!(self.more(), "The connection ended before everything had arrived.");
        let from = self.at;
        self.at = self.piece.len().min(from.saturating_add(most));
        Ok(&self.piece[from..self.at])
    }

    fn exactly(&mut self, length: usize) -> Result<Vec<u8>> {
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            let part = self.take(length - bytes.len())?;
            bytes.extend_from_slice(part);
        }
        Ok(bytes)
    }

    fn header(&mut self) -> Result<Header> {
        let length = self.exactly(4)?;
        let length = u32::from_be_bytes(length.as_slice().try_into()?) as usize;
        ensure!(length <= LONGEST, "A file name was too long.");
        Ok(postcard::from_bytes(&self.exactly(length)?)?)
    }
}

fn keep(
    mut inlet: Inlet,
    into: &Path,
    (mut files, bytes): (u64, u64),
    mut hasher: Option<&mut blake3::Hasher>,
    taken: &mut Taken,
) -> Result<()> {
    fs::create_dir_all(into).with_context(|| format!("{} could not be made", into.display()))?;
    let mut places = HashMap::new();
    let mut left = bytes;
    while inlet.more() {
        let header = inlet.header()?;
        if let Some(hasher) = &mut hasher {
            note(hasher, &header.name, header.size);
        }
        files = files.checked_sub(1).context("More arrived than was offered.")?;
        left = left.checked_sub(header.size).context("More arrived than was offered.")?;
        let mut parts = safe_parts(&header.name)?.into_iter();
        let first = parts.next().context("A file had no name.")?;
        let top = places.entry(first).or_insert_with_key(|first| {
            let top = unused(into, first);
            taken.tops.push(top.clone());
            top
        });
        let path = parts.fold(top.clone(), |path, part| path.join(part));
        let folder = path.parent().unwrap_or(into);
        fs::create_dir_all(folder)?;
        let part = unused(folder, &format!("{}.part", path.file_name().unwrap_or_default().to_string_lossy()));
        if let Err(error) = write_to(&part, &mut inlet, header.size, hasher.as_deref_mut()) {
            fs::remove_file(&part).ok();
            return Err(error);
        }
        fs::rename(&part, &path)?;
        #[cfg(windows)]
        mark_as_foreign(&path);
        if hasher.is_some() {
            let changed = fs::metadata(&path)?.modified().ok();
            taken.items.push(Item { path, name: header.name, size: header.size, changed });
        }
    }
    ensure!(left == 0, "The connection ended before everything had arrived.");
    Ok(())
}

#[cfg(windows)]
fn mark_as_foreign(path: &Path) {
    let mut mark = path.as_os_str().to_owned();
    mark.push(":Zone.Identifier");
    if let Err(error) = fs::write(mark, "[ZoneTransfer]\r\nZoneId=3\r\n") {
        log::info!("a file is not marked as someone else's: {error}");
    }
}

fn write_to(path: &Path, inlet: &mut Inlet, mut left: u64, mut hasher: Option<&mut blake3::Hasher>) -> Result<()> {
    let mut file = File::create(path).with_context(|| format!("{} could not be written", path.display()))?;
    while left > 0 {
        let bytes = inlet.take(left.min(PIECE as u64) as usize)?;
        file.write_all(bytes)?;
        if let Some(hasher) = &mut hasher {
            hasher.update(bytes);
        }
        left -= bytes.len() as u64;
    }
    Ok(())
}

pub fn safe_parts(name: &str) -> Result<Vec<String>> {
    ensure!(!name.contains(['\\', '\0']), "A file had a name that is not allowed.");
    let mut parts = Vec::new();
    for part in Path::new(name).components() {
        let Component::Normal(part) = part else { bail!("A file wanted to be outside the folder.") };
        let part = part.to_str().context("A file name could not be read.")?;
        let part: String = part
            .chars()
            .map(|c| if c.is_control() || wire::turns_text(c) || r#"<>:"|?*"#.contains(c) { '_' } else { c })
            .collect();
        let part = part.trim_end_matches([' ', '.']);
        ensure!(!part.is_empty(), "A file had a name that is not allowed.");
        let stem = part.split('.').next().unwrap_or(part).trim_end().to_ascii_uppercase();
        let numbered = |device| stem.strip_prefix(device).is_some_and(|rest| rest.len() == 1 && rest != "0");
        let device = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL") || numbered("COM") || numbered("LPT");
        parts.push(if device { format!("_{part}") } else { part.into() });
    }
    ensure!(!parts.is_empty(), "A file had no name.");
    Ok(parts)
}

fn unused(folder: &Path, name: &str) -> PathBuf {
    let path = folder.join(name);
    if !path.exists() {
        return path;
    }
    let (stem, end) = match name.rsplit_once('.') {
        Some((stem, end)) if !stem.is_empty() => (stem, format!(".{end}")),
        _ => (name, String::new()),
    };
    (1..).map(|n| folder.join(format!("{stem} ({n}){end}"))).find(|path| !path.exists()).unwrap_or(path)
}

#[cfg(test)]
mod tests {
    use super::safe_parts;

    #[test]
    fn names_stay_inside_the_folder() {
        for bad in ["../up", "a/../../up", "/etc/passwd", "a\\..\\up", "C:\\up", "", ".", "a/ . ", "a\0b"] {
            assert!(safe_parts(bad).is_err(), "{bad:?}");
        }
        assert_eq!(safe_parts("a/b c.txt").unwrap(), ["a", "b c.txt"]);
        assert_eq!(safe_parts("a.txt:hidden").unwrap(), ["a.txt_hidden"]);
        assert_eq!(safe_parts("photo\u{202E}gpj.exe").unwrap(), ["photo_gpj.exe"]);
        assert_eq!(safe_parts("con.txt/COM1/com10").unwrap(), ["_con.txt", "_COM1", "com10"]);
    }
}
