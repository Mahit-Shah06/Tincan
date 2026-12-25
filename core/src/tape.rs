use crate::{
    saved::Choice,
    voice::{Grade, Kind, Line, Sound},
};
use anyhow::{Context, Result, ensure};
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};

pub const MOST_BYTES: u64 = 4 * 1024 * 1024;
const MOST_PACKETS: usize = 5 * 60 * A_SECOND;
const FEWEST_PACKETS: usize = 25;
const A_SECOND: usize = 50;
const SAMPLES: u64 = 960;
const BEFORE: &str = "Voice message ";
const AFTER: &str = "s.opus";
const BROKEN: &str = "This voice message is damaged.";

type Reel = Arc<Mutex<Vec<Vec<u8>>>>;

struct Collects(Reel);

impl Line for Collects {
    fn has(&self, _: Kind, grade: Grade) -> bool {
        grade == Grade::Relayed
    }

    fn send(&self, _: Kind, _: Grade, newer: bool, mut packet: Vec<u8>) {
        let mut reel = self.0.lock().unwrap();
        if !newer && reel.len() < MOST_PACKETS {
            reel.push(packet.split_off(5));
        }
    }
}

pub struct Recorder {
    sound: Sound,
    reel: Reel,
}

impl Recorder {
    pub fn start(choice: Choice, problem: impl Fn(String) + Send + 'static) -> Result<Self> {
        let reel = Reel::default();
        let sound = Sound::open(None, Some(Arc::new(Collects(reel.clone()))), choice, problem)?;
        Ok(Self { sound, reel })
    }

    pub fn level(&self) -> f32 {
        self.sound.level()
    }

    pub fn length(&self) -> Duration {
        lasts(self.reel.lock().unwrap().len())
    }

    pub fn stop(self) -> Vec<Vec<u8>> {
        std::mem::take(&mut *self.reel.lock().unwrap())
    }
}

fn lasts(packets: usize) -> Duration {
    Duration::from_millis(packets as u64 * 1000 / A_SECOND as u64)
}

pub fn keep(folder: &Path, packets: &[Vec<u8>]) -> Result<PathBuf> {
    ensure!(packets.len() >= FEWEST_PACKETS, "That was too short to send.");
    let seconds = lasts(packets.len()).as_secs().max(1);
    let path = folder.join(format!("{BEFORE}{}m{:02}{AFTER}", seconds / 60, seconds % 60));
    fs::create_dir_all(folder).and_then(|()| fs::write(&path, write(packets))).context("It could not be kept")?;
    Ok(path)
}

pub fn length(name: &str) -> Option<Duration> {
    let (minutes, seconds) = name.strip_prefix(BEFORE)?.strip_suffix(AFTER)?.split_once('m')?;
    let (minutes, seconds) = (minutes.parse::<u8>().ok()?, seconds.parse::<u8>().ok()?);
    (minutes < 60 && seconds < 60).then(|| Duration::from_secs(u64::from(minutes) * 60 + u64::from(seconds)))
}

pub fn open(path: &Path) -> Result<Vec<Vec<u8>>> {
    let mut bytes = Vec::new();
    let file = File::open(path).context("This voice message is not on this device any more.")?;
    file.take(MOST_BYTES).read_to_end(&mut bytes).context(BROKEN)?;
    read(&bytes)
}

fn write(packets: &[Vec<u8>]) -> Vec<u8> {
    let head = [&b"OpusHead\x01\x01"[..], &312_u16.to_le_bytes(), &48_000_u32.to_le_bytes(), &[0; 3]].concat();
    let tags = [&b"OpusTags"[..], &6_u32.to_le_bytes(), b"Tincan", &[0; 4]].concat();
    let mut file = page(&[head], 0, 0, 2);
    file.extend(page(&[tags], 1, 0, 0));
    let pages = packets.chunks(A_SECOND);
    let last = pages.len().saturating_sub(1);
    let mut passed = 0;
    for (n, packets) in pages.enumerate() {
        passed += packets.len() as u64 * SAMPLES;
        file.extend(page(packets, n as u32 + 2, passed, if n == last { 4 } else { 0 }));
    }
    file
}

fn page(packets: &[Vec<u8>], number: u32, passed: u64, kind: u8) -> Vec<u8> {
    let mut lengths = Vec::new();
    for packet in packets {
        lengths.extend(std::iter::repeat_n(255, packet.len() / 255));
        lengths.push((packet.len() % 255) as u8);
    }
    let mut page =
        [&b"OggS\0"[..], &[kind], &passed.to_le_bytes(), &1_u32.to_le_bytes(), &number.to_le_bytes()].concat();
    page.extend([0; 4]);
    page.push(lengths.len() as u8);
    page.extend(lengths);
    page.extend(packets.concat());
    let sum = checksum(&page);
    page[22..26].copy_from_slice(&sum.to_le_bytes());
    page
}

fn checksum(page: &[u8]) -> u32 {
    page.iter().fold(0, |sum, byte| {
        (0..8).fold(sum ^ (u32::from(*byte) << 24), |sum, _| (sum << 1) ^ if sum >> 31 == 1 { 0x04C1_1DB7 } else { 0 })
    })
}

fn read(bytes: &[u8]) -> Result<Vec<Vec<u8>>> {
    let (mut rest, mut packets, mut open) = (bytes, Vec::new(), Vec::new());
    while !rest.is_empty() {
        let (head, after) = rest.split_at_checked(27).context(BROKEN)?;
        ensure!(head.starts_with(b"OggS"), BROKEN);
        let (lengths, mut after) = after.split_at_checked(head[26].into()).context(BROKEN)?;
        for length in lengths {
            let (piece, left) = after.split_at_checked((*length).into()).context(BROKEN)?;
            open.extend_from_slice(piece);
            if *length < 255 {
                packets.push(std::mem::take(&mut open));
            }
            after = left;
        }
        rest = after;
    }
    ensure!(packets.len() > 2 && packets[0].starts_with(b"OpusHead"), BROKEN);
    Ok(packets.split_off(2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_voice_message_is_kept_and_read_again() {
        let folder = tempfile::tempdir().unwrap();
        let packets: Vec<_> = (0..3120_usize).map(|n| vec![n as u8; 1 + n * 7 % 1000]).collect();
        let packets = &packets[..];
        let path = keep(folder.path(), packets).unwrap();
        assert_eq!(length(path.file_name().unwrap().to_str().unwrap()), Some(Duration::from_secs(62)));
        assert_eq!(open(&path).unwrap(), packets);
        assert!(keep(folder.path(), &packets[..5]).is_err());

        let whole = fs::read(&path).unwrap();
        assert_eq!(&whole[..5], b"OggS\0");
        for cut in [0, 1, 26, 40, 90, whole.len() - 1] {
            assert!(read(&whole[..cut]).is_err());
        }
        assert_eq!(checksum(b"123456789"), 0x89A1_897F);
        for name in ["Voice message 1m2s.wav", "Voice message -1m02s.opus", "Voice message 0m99s.opus", "song.opus"] {
            assert_eq!(length(name), None);
        }
    }
}
