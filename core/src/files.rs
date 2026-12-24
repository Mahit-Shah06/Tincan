use crate::wire::{self, LONGEST};
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use iroh::endpoint::{RecvStream, SendStream};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{Read, Write},
    path::{Component, Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};
use tokio::sync::mpsc;

const PIECE: usize = 1024 * 1024;
const AHEAD: usize = 4;

#[derive(Clone, Debug)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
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
        items.push(Item { path: path.into(), name, size: about.len() });
    } else if about.is_dir() {
        let mut inside = fs::read_dir(path)?.collect::<Result<Vec<_>, _>>()?;
        inside.sort_by_key(fs::DirEntry::file_name);
        for entry in inside {
            collect(&entry.path(), format!("{name}/{}", entry.file_name().to_string_lossy()), items)?;
        }
    }
    Ok(())
}

pub async fn send(mut stream: SendStream, id: u64, items: Arc<Vec<Item>>, done: Arc<AtomicU64>) -> Result<()> {
    let (tx, mut rx) = mpsc::channel::<Bytes>(AHEAD);
    let reading = tokio::task::spawn_blocking(move || {
        let mut outlet = Outlet { piece: Vec::with_capacity(PIECE), tx };
        outlet.write_all(&[wire::FILES])?;
        outlet.write_all(&id.to_be_bytes())?;
        for item in items.iter() {
            outlet.write_all(&wire::frame(&Header { name: item.name.clone(), size: item.size })?)?;
            let mut file = File::open(&item.path).with_context(|| format!("{} could not be opened", item.name))?;
            outlet.fill(&mut file, item.size).with_context(|| format!("{} changed while it was sent", item.name))?;
        }
        outlet.pass_on()
    });
    while let Some(piece) = rx.recv().await {
        let length = piece.len() as u64;
        stream.write_chunk(piece).await?;
        done.fetch_add(length, Ordering::Relaxed);
    }
    reading.await??;
    stream.finish()?;
    stream.stopped().await?;
    Ok(())
}

struct Outlet {
    piece: Vec<u8>,
    tx: mpsc::Sender<Bytes>,
}

impl Outlet {
    fn write_all(&mut self, mut bytes: &[u8]) -> Result<()> {
        while !bytes.is_empty() {
            let length = bytes.len().min(PIECE - self.piece.len());
            self.piece.extend_from_slice(&bytes[..length]);
            bytes = &bytes[length..];
            self.pass_on_if_full()?;
        }
        Ok(())
    }

    fn fill(&mut self, file: &mut File, mut left: u64) -> Result<()> {
        while left > 0 {
            let room = (PIECE - self.piece.len()) as u64;
            let read = file.take(room.min(left)).read_to_end(&mut self.piece)? as u64;
            ensure!(read > 0, "it is shorter than it was");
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

pub async fn receive(mut stream: RecvStream, into: PathBuf, most: u64, done: Arc<AtomicU64>) -> Result<Vec<PathBuf>> {
    let (tx, rx) = mpsc::channel::<Vec<u8>>(AHEAD);
    let writing = tokio::task::spawn_blocking(move || keep(Inlet { rx, piece: Vec::new(), at: 0 }, &into, most));
    let mut piece = vec![0; PIECE];
    let mut length = 0;
    loop {
        let read = stream.read(&mut piece[length..]).await?;
        length += read.unwrap_or(0);
        done.fetch_add(read.unwrap_or(0) as u64, Ordering::Relaxed);
        if length == PIECE || read.is_none() {
            piece.truncate(length);
            if tx.send(std::mem::replace(&mut piece, vec![0; PIECE])).await.is_err() {
                break;
            }
            length = 0;
        }
        if read.is_none() {
            break;
        }
    }
    drop(tx);
    writing.await?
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

fn keep(mut inlet: Inlet, into: &Path, most: u64) -> Result<Vec<PathBuf>> {
    fs::create_dir_all(into).with_context(|| format!("{} could not be made", into.display()))?;
    let mut places = HashMap::new();
    let mut kept = Vec::new();
    let mut left = most;
    while inlet.more() {
        let header = inlet.header()?;
        left = left.checked_sub(header.size).context("More arrived than was offered.")?;
        let mut parts = safe_parts(&header.name)?.into_iter();
        let first = parts.next().context("A file had no name.")?;
        let top = places.entry(first).or_insert_with_key(|first| {
            let top = unused(into, first);
            kept.push(top.clone());
            top
        });
        let path = parts.fold(top.clone(), |path, part| path.join(part));
        let folder = path.parent().unwrap_or(into);
        fs::create_dir_all(folder)?;
        let part = unused(folder, &format!("{}.part", path.file_name().unwrap_or_default().to_string_lossy()));
        if let Err(error) = write_to(&part, &mut inlet, header.size) {
            fs::remove_file(&part).ok();
            return Err(error);
        }
        fs::rename(&part, &path)?;
    }
    ensure!(left == 0, "The connection ended before everything had arrived.");
    Ok(kept)
}

fn write_to(path: &Path, inlet: &mut Inlet, mut left: u64) -> Result<()> {
    let mut file = File::create(path).with_context(|| format!("{} could not be written", path.display()))?;
    while left > 0 {
        let bytes = inlet.take(left.min(PIECE as u64) as usize)?;
        file.write_all(bytes)?;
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
        let part: String =
            part.chars().map(|c| if c.is_control() || r#"<>:"|?*"#.contains(c) { '_' } else { c }).collect();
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
        assert_eq!(safe_parts("con.txt/COM1/com10").unwrap(), ["_con.txt", "_COM1", "com10"]);
    }
}
