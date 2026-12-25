use crate::{
    screen::{self, What},
    voice::{Line, Sending},
};
use anyhow::{Context, Result};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering::Relaxed},
};

pub const CAN_OVERHEAR: bool = cfg!(windows);

#[derive(Clone, Copy)]
enum Heard {
    Only(u32),
    AllBut(u32),
}

pub struct Overheard(Arc<AtomicBool>);

impl Overheard {
    pub fn start(what: What, send: Sending, ended: impl FnOnce(Result<()>) + Send + 'static) -> Result<Self> {
        let heard = match what {
            What::Screen(_) => Heard::AllBut(std::process::id()),
            What::Window(id) | What::Game(id) => Heard::Only(screen::owner(id).context("That window is closed.")?),
        };
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        std::thread::Builder::new()
            .name("tincan-overhear".into())
            .spawn(move || ended(capture(heard, &stopped, &*send)))?;
        Ok(Self(stop))
    }
}

impl Drop for Overheard {
    fn drop(&mut self) {
        self.0.store(true, Relaxed);
    }
}

#[cfg(not(windows))]
fn capture(heard: Heard, _: &AtomicBool, _: &dyn Line) -> Result<()> {
    let (Heard::Only(program) | Heard::AllBut(program)) = heard;
    anyhow::bail!("The sound of program {program} cannot be shared on this system.")
}

#[cfg(windows)]
fn capture(heard: Heard, stop: &AtomicBool, send: &dyn Line) -> Result<()> {
    use crate::voice::{Kind, Talker};
    use std::collections::VecDeque;
    use wasapi::{AudioClient, Direction, SampleType, StreamMode, WaveFormat, initialize_mta};

    initialize_mta().ok()?;
    let (program, only) = match heard {
        Heard::Only(program) => (program, true),
        Heard::AllBut(program) => (program, false),
    };
    let format = WaveFormat::new(32, 32, SampleType::Float, 48_000, 2, None);
    let mut client = AudioClient::new_application_loopback_client(program, only)
        .context("Sharing sound needs Windows 10 from 2020 or newer.")?;
    let mode = StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 };
    client.initialize_client(&format, Direction::Capture, mode, None)?;
    let ready = client.set_get_eventhandle()?;
    let source = client.get_audiocaptureclient()?;
    let mut talker = Talker::new(Kind::Film)?;
    let mut bytes = VecDeque::new();
    client.start_stream()?;
    while !stop.load(Relaxed) {
        while source.get_next_packet_size()?.is_some_and(|frames| frames > 0) {
            source.read_from_device_to_deque(&mut bytes)?;
        }
        let whole = bytes.len() / 4 * 4;
        let sound: Vec<_> = bytes.drain(..whole).collect();
        let sound: Vec<_> = sound.as_chunks::<4>().0.iter().map(|sample| f32::from_le_bytes(*sample)).collect();
        talker.say(&sound, send);
        ready.wait_for_event(100).ok();
    }
    Ok(client.stop_stream()?)
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use std::{
        process::{Command, Stdio},
        sync::Mutex,
        time::Duration,
    };

    fn overheard(heard: Heard) -> usize {
        let packets = Mutex::new(Vec::new());
        let stop = AtomicBool::new(false);
        std::thread::scope(|scope| {
            scope.spawn(|| capture(heard, &stop, &|packet: Vec<u8>| packets.lock().unwrap().push(packet)).unwrap());
            std::thread::sleep(Duration::from_secs(3));
            stop.store(true, Relaxed);
        });
        let loud = packets.into_inner().unwrap().into_iter().filter(|packet| packet.len() > 60).count();
        println!("{loud} packets with sound");
        loud
    }

    #[test]
    #[ignore = "needs a sound card"]
    fn only_the_chosen_program_is_heard() {
        let rate = 48_000_u32;
        let tone = (0..rate * 12).flat_map(|n| (((n as f32 * 0.0576).sin() * 9000.) as i16).to_le_bytes());
        let mut wave = b"RIFF\0\0\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0".to_vec();
        wave.extend(rate.to_le_bytes());
        wave.extend((rate * 2).to_le_bytes());
        wave.extend(b"\x02\0\x10\0data");
        wave.extend((rate * 12 * 2).to_le_bytes());
        wave.extend(tone);
        let size = wave.len() as u32 - 8;
        wave[4..8].copy_from_slice(&size.to_le_bytes());
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("tone.wav");
        std::fs::write(&path, wave).unwrap();
        let play = format!("(New-Object System.Media.SoundPlayer '{}').PlaySync()", path.display());
        let run = |script: &str| {
            Command::new("powershell").args(["-NoProfile", "-Command", script]).stdout(Stdio::null()).spawn().unwrap()
        };
        let (mut player, mut silent) = (run(&play), run("Start-Sleep 60"));
        std::thread::sleep(Duration::from_secs(2));
        let everything = overheard(Heard::AllBut(silent.id()));
        let chosen = overheard(Heard::Only(player.id()));
        let others = overheard(Heard::AllBut(player.id()));
        for program in [&mut player, &mut silent] {
            program.kill().ok();
            program.wait().ok();
        }
        assert!(everything > 50 && chosen > 50 && others < 5);
    }
}
