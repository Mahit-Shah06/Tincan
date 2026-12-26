use crate::hush::Hush;
use crate::{node::Road, saved::Choice};
use anyhow::{Context, Result, bail};
use bytes::Bytes;
use cpal::{
    BufferSize, DeviceDescription, DeviceDirection, DeviceId, ErrorKind, FromSample, Sample, SampleFormat, SizedSample,
    StreamConfig, SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use iroh::{EndpointId, endpoint::Connection};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use serde::{Deserialize, Serialize};
use sonora::{
    AudioProcessing, Config, StreamConfig as Format,
    config::{
        AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, MaxProcessingRate, NoiseSuppression, Pipeline,
    },
};
use std::{
    collections::{BTreeMap, HashMap, HashSet, VecDeque, hash_map::Entry},
    f32::consts::TAU,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

const RATE: u32 = 48_000;
pub const BLOCK: usize = 480;
const FRAME: usize = 960;
const LONGEST_FRAME: usize = 5760;
const HEAD_START: usize = 3;
const LEAST_WAIT: usize = 2;
const MOST_WAIT: usize = 12;
const WAITS_LONGER: usize = 2;
const FURTHEST_BEHIND: usize = 20;
const MOST_LOST: usize = 5;
const WATCHED: usize = 50;
const CALM: usize = 10;
const QUIET: usize = 2;
const RESTS_AFTER: usize = 2;
const PAIR: u8 = 2;
const PAUSE: Duration = Duration::from_secs(2);
const LOUDEST: f32 = 2.;
const ECHO_AFTER: usize = 50;
const CUE_RISES: f32 = 0.004;
const CUE_FADES: f32 = 18.;
const CUE_ALONE: usize = RATE as usize / 5;
const CUE_LASTS: usize = RATE as usize / 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Voice,
    Film,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Grade {
    Clear,
    Relayed,
    Weak,
}

impl Grade {
    const ALL: [Self; 3] = [Self::Clear, Self::Relayed, Self::Weak];

    fn of(road: &Road) -> Self {
        match road.struggles() {
            true => Self::Weak,
            false if road.relayed.load(Relaxed) => Self::Relayed,
            false => Self::Clear,
        }
    }
}

struct Voice {
    decoder: Decoder,
    packets: BTreeMap<u32, Vec<u8>>,
    next: Option<u32>,
    lost: usize,
    ready: VecDeque<f32>,
    level: f32,
    watched: usize,
    spare: usize,
    wait: usize,
    calm: usize,
    starved: bool,
    quiet: bool,
}

impl Voice {
    fn new() -> Result<Self> {
        Ok(Self {
            decoder: Decoder::new(RATE, Channels::Stereo)?,
            packets: BTreeMap::new(),
            next: None,
            lost: 0,
            ready: VecDeque::new(),
            level: 0.,
            watched: 0,
            spare: usize::MAX,
            wait: HEAD_START,
            calm: 0,
            starved: false,
            quiet: false,
        })
    }

    fn hear(&mut self, number: u32, sound: &[u8]) {
        if self.next.is_none_or(|next| number >= next) {
            self.packets.insert(number, sound.to_vec());
            if std::mem::take(&mut self.starved) {
                self.wait = (self.wait + WAITS_LONGER).min(MOST_WAIT);
                self.calm = 0;
            }
        }
        while self.packets.len() > FURTHEST_BEHIND {
            self.packets.pop_first();
            self.next = self.packets.keys().next().copied();
        }
    }

    fn rests(&mut self) -> bool {
        if !self.quiet || self.next.is_none_or(|next| self.packets.contains_key(&next)) {
            return false;
        }
        if self.packets.len() < self.wait {
            return true;
        }
        self.next = self.packets.keys().next().copied();
        false
    }

    fn decode(&mut self) -> Option<()> {
        if self.rests() {
            let mut hush = [0.; FRAME * 2];
            let decoded = self.decoder.decode_float(&[], &mut hush, false).unwrap_or(FRAME);
            self.ready.extend(&hush[..decoded * 2]);
            return Some(());
        }
        let mut sound = self.frame()?;
        self.watched += 1;
        self.spare = self.spare.min(self.packets.len());
        if self.watched == WATCHED {
            if self.spare >= self.wait
                && let Some(later) = self.frame()
            {
                let length = sound.len() as f32;
                for (n, (sample, later)) in sound.iter_mut().zip(later).enumerate() {
                    *sample += (later - *sample) * (n as f32 / length);
                }
            }
            (self.watched, self.spare) = (0, usize::MAX);
            self.calm += 1;
            if self.calm == CALM {
                self.wait = (self.wait - 1).max(LEAST_WAIT);
                self.calm = 0;
            }
        }
        self.ready.extend(sound);
        Some(())
    }

    fn frame(&mut self) -> Option<Vec<f32>> {
        let next = match self.next {
            Some(next) => next,
            None if self.packets.len() < self.wait => return None,
            None => *self.packets.keys().next()?,
        };
        let mut sound = vec![0.; FRAME * 2];
        let decoded = if let Some(packet) = self.packets.remove(&next) {
            self.lost = 0;
            self.quiet = packet.len() <= QUIET;
            self.decoder.decode_float(&packet, &mut sound, false)
        } else {
            self.lost += 1;
            if self.lost > MOST_LOST {
                self.lost = 0;
                self.next = None;
                self.starved = false;
                return None;
            }
            self.starved = self.packets.is_empty();
            match next.checked_add(1).and_then(|after| self.packets.get(&after)) {
                Some(after) => self.decoder.decode_float(after, &mut sound, true),
                None => self.decoder.decode_float(&[], &mut sound, false),
            }
        };
        self.next = if self.starved { Some(next) } else { next.checked_add(1) };
        sound.truncate(decoded.unwrap_or(FRAME) * 2);
        Some(sound)
    }

    fn add_to(&mut self, [left, right]: &mut Stereo, volume: f32) {
        while self.ready.len() < BLOCK * 2 && self.decode().is_some() {}
        let mut heard = [0.; BLOCK * 2];
        let ready = self.ready.len().min(BLOCK * 2);
        for (sample, ready) in heard.iter_mut().zip(self.ready.drain(..ready)) {
            *sample = ready;
        }
        self.level = follow(self.level, &heard);
        for (at, pair) in heard.as_chunks::<2>().0.iter().enumerate() {
            left[at] += pair[0] * volume;
            right[at] += pair[1] * volume;
        }
    }
}

fn follow(before: f32, block: &[f32]) -> f32 {
    let loudness = (block.iter().map(|sample| sample * sample).sum::<f32>() / block.len() as f32).sqrt();
    let level = (loudness * 6.).min(1.);
    if level > before { level } else { before * 0.85 + level * 0.15 }
}

type Stereo = [[f32; BLOCK]; 2];

struct Tape {
    decoder: Decoder,
    packets: Vec<Vec<u8>>,
    at: usize,
    ready: VecDeque<f32>,
}

impl Tape {
    fn add_to(&mut self, [left, right]: &mut Stereo) -> bool {
        while self.ready.len() < BLOCK * 2 {
            let Some(packet) = self.packets.get(self.at) else { return false };
            let mut sound = vec![0.; LONGEST_FRAME * 2];
            let decoded = self.decoder.decode_float(packet, &mut sound, false).unwrap_or(FRAME);
            self.ready.extend(&sound[..decoded * 2]);
            self.at += 1;
        }
        for (left, right) in left.iter_mut().zip(right) {
            *left += self.ready.pop_front().unwrap_or_default();
            *right += self.ready.pop_front().unwrap_or_default();
        }
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Cue {
    Sent,
    Received,
    Joined,
    Left,
    On,
    Off,
}

impl Cue {
    pub const SWITCHED: [Self; 5] = [Self::Sent, Self::Received, Self::Joined, Self::Left, Self::On];

    pub fn switch(self) -> Self {
        if self == Self::Off { Self::On } else { self }
    }

    fn notes(self) -> &'static [(f32, f32, f32)] {
        match self {
            Self::Sent => &[(0., 704., 0.16)],
            Self::Received => &[(0., 528., 0.24), (0.06, 1056., 0.2)],
            Self::Joined => &[(0., 528., 0.2), (0.1, 704., 0.2)],
            Self::Left => &[(0., 704., 0.2), (0.1, 528., 0.2)],
            Self::On => &[(0., 880., 0.2)],
            Self::Off => &[(0., 440., 0.24)],
        }
    }

    fn at(self, sample: usize) -> f32 {
        let now = sample as f32 / RATE as f32;
        let begun = self.notes().iter().filter(|(starts, ..)| now >= *starts);
        let notes = begun.map(|(starts, pitch, loud)| {
            let (since, turns) = (now - starts, TAU * pitch * (now - starts));
            let shape = (since / CUE_RISES).min(1.) * (-CUE_FADES * since).exp();
            loud * shape * (turns.sin() + 0.25 * (2. * turns).sin())
        });
        notes.sum()
    }
}

#[derive(Default)]
struct Heard {
    tape: Option<Tape>,
    cue: Option<(Cue, usize)>,
    voices: HashMap<(EndpointId, Kind), Voice>,
    volumes: HashMap<(EndpointId, Kind), f32>,
    left_out: HashSet<EndpointId>,
}

#[derive(Default)]
pub struct Mixer(Mutex<Heard>, AtomicBool);

impl Mixer {
    pub fn listen_to(&self, people: &[EndpointId]) -> Result<()> {
        let mut heard = self.0.lock().unwrap();
        heard.voices.retain(|(id, _), _| people.contains(id));
        for who in people.iter().flat_map(|id| [(*id, Kind::Voice), (*id, Kind::Film)]) {
            if let Entry::Vacant(voice) = heard.voices.entry(who) {
                voice.insert(Voice::new()?);
            }
        }
        Ok(())
    }

    pub fn set_volume(&self, id: EndpointId, kind: Kind, volume: f32) {
        self.0.lock().unwrap().volumes.insert((id, kind), volume.clamp(0., LOUDEST));
    }

    pub fn leave_out(&self, id: EndpointId, film: bool) {
        let left_out = &mut self.0.lock().unwrap().left_out;
        if film {
            left_out.insert(id)
        } else {
            left_out.remove(&id)
        };
    }

    pub fn deafen(&self, deaf: bool) {
        self.1.store(deaf, Relaxed);
    }

    pub fn hear(&self, from: EndpointId, packet: &[u8]) {
        let Some((kind, packet)) = packet.split_first() else { return };
        let Some((number, sound)) = packet.split_first_chunk() else { return };
        let number = u32::from_be_bytes(*number);
        let paired = *kind == PAIR;
        let kind = match *kind {
            0 | PAIR => Kind::Voice,
            1 => Kind::Film,
            _ => return,
        };
        let pair = paired.then(|| {
            let (length, both) = sound.split_first_chunk()?;
            both.split_at_checked(u16::from_be_bytes(*length).into())
        });
        let mut heard = self.0.lock().unwrap();
        if kind == Kind::Film && heard.left_out.contains(&from) {
            return;
        }
        let Some(voice) = heard.voices.get_mut(&(from, kind)) else { return };
        match pair {
            None => voice.hear(number, sound),
            Some(Some((first, second))) => {
                voice.hear(number, first);
                voice.hear(number.saturating_add(1), second);
            }
            Some(None) => {}
        }
    }

    pub fn levels(&self) -> Vec<(EndpointId, f32)> {
        let heard = self.0.lock().unwrap();
        let voices = heard.voices.iter().filter(|((_, kind), _)| *kind == Kind::Voice);
        voices.map(|((id, _), voice)| (*id, voice.level)).collect()
    }

    pub fn play(&self, packets: Vec<Vec<u8>>) -> Result<()> {
        let decoder = Decoder::new(RATE, Channels::Stereo)?;
        self.0.lock().unwrap().tape = Some(Tape { decoder, packets, at: 0, ready: VecDeque::new() });
        Ok(())
    }

    pub fn ring(&self, cue: Cue) {
        let mut heard = self.0.lock().unwrap();
        if heard.cue.is_none_or(|(_, at)| at >= CUE_ALONE) {
            heard.cue = Some((cue, 0));
        }
    }

    pub fn silence(&self) {
        let mut heard = self.0.lock().unwrap();
        (heard.tape, heard.cue) = (None, None);
    }

    pub fn played(&self) -> Option<f32> {
        self.0.lock().unwrap().tape.as_ref().map(|tape| tape.at as f32 / tape.packets.len() as f32)
    }

    fn mix(&self) -> Stereo {
        let mut block = [[0.; BLOCK]; 2];
        let Heard { tape, cue, voices, volumes, .. } = &mut *self.0.lock().unwrap();
        for (who, voice) in voices {
            voice.add_to(&mut block, volumes.get(who).copied().unwrap_or(1.));
        }
        if self.1.load(Relaxed) {
            block = [[0.; BLOCK]; 2];
        }
        if tape.as_mut().is_some_and(|tape| !tape.add_to(&mut block)) {
            *tape = None;
        }
        if let Some((which, at)) = cue {
            let [left, right] = &mut block;
            for (n, (left, right)) in left.iter_mut().zip(right).enumerate() {
                let sample = which.at(*at + n);
                *left += sample;
                *right += sample;
            }
            *at += BLOCK;
        }
        cue.take_if(|(_, at)| *at >= CUE_LASTS);
        block.map(|side| side.map(|sample| sample.clamp(-1., 1.)))
    }
}

pub trait Line {
    fn has(&self, kind: Kind, grade: Grade) -> bool;
    fn send(&self, kind: Kind, grade: Grade, newer: bool, packet: Vec<u8>);
}

impl<F: Fn(Vec<u8>)> Line for F {
    fn has(&self, _: Kind, grade: Grade) -> bool {
        grade == Grade::Clear
    }

    fn send(&self, _: Kind, _: Grade, newer: bool, packet: Vec<u8>) {
        if !newer {
            self(packet);
        }
    }
}

#[derive(Default)]
pub struct Listeners(Mutex<Vec<(Connection, Arc<Road>)>>);

impl Listeners {
    pub fn set(&self, people: Vec<(Connection, Arc<Road>)>) {
        *self.0.lock().unwrap() = people;
    }

    pub fn struggle(&self) -> bool {
        self.0.lock().unwrap().iter().any(|(_, road)| road.struggles())
    }
}

fn takes(road: &Road, kind: Kind, grade: Grade) -> bool {
    Grade::of(road) == grade && (kind == Kind::Voice || road.hears.load(Relaxed))
}

impl Line for Listeners {
    fn has(&self, kind: Kind, grade: Grade) -> bool {
        self.0.lock().unwrap().iter().any(|(_, road)| takes(road, kind, grade))
    }

    fn send(&self, kind: Kind, grade: Grade, newer: bool, packet: Vec<u8>) {
        let packet = Bytes::from(packet);
        for (conn, road) in self.0.lock().unwrap().iter() {
            if road.newer == newer && takes(road, kind, grade) {
                conn.send_datagram(packet.clone()).ok();
            }
        }
    }
}

fn encoder(kind: Kind, grade: Grade) -> Result<Encoder> {
    let (channels, purpose) = match kind {
        Kind::Voice => (Channels::Mono, Application::Voip),
        Kind::Film => (Channels::Stereo, Application::Audio),
    };
    let (voice, film, losses) = match grade {
        Grade::Clear => (64_000, 160_000, 5),
        Grade::Relayed => (32_000, 64_000, 10),
        Grade::Weak => (24_000, 48_000, 20),
    };
    let mut encoder = Encoder::new(RATE, channels, purpose)?;
    encoder.set_bitrate(Bitrate::Bits(if kind == Kind::Voice { voice } else { film }))?;
    if kind == Kind::Voice {
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(losses)?;
        encoder.set_dtx(true)?;
    }
    Ok(encoder)
}

fn packet(kind: u8, number: u32, parts: &[&[u8]]) -> Vec<u8> {
    [&[kind], &number.to_be_bytes()[..], &parts.concat()].concat()
}

struct Track {
    grade: Grade,
    encoder: Encoder,
    rested: usize,
    held: Option<(u32, Vec<u8>)>,
}

impl Track {
    fn say(&mut self, kind: Kind, number: u32, sound: &[f32], line: &(impl Line + ?Sized)) {
        if !line.has(kind, self.grade) {
            self.held = None;
            return;
        }
        let mut spoken = vec![0; 1000];
        let Ok(length) = self.encoder.encode_float(sound, &mut spoken) else { return };
        spoken.truncate(length);
        line.send(kind, self.grade, false, packet(kind as u8, number, &[&spoken]));
        let quiet = length <= QUIET || self.rested > 0 && self.encoder.get_in_dtx().unwrap_or(false);
        self.rested = if quiet { self.rested + 1 } else { 0 };
        let said = (self.rested <= RESTS_AFTER).then_some(spoken);
        let send = |packet| line.send(kind, self.grade, true, packet);
        if (kind, self.grade) != (Kind::Voice, Grade::Weak) {
            if let Some(spoken) = said {
                send(packet(kind as u8, number, &[&spoken]));
            }
            return;
        }
        match (self.held.take(), said) {
            (Some((before, first)), Some(second)) => {
                send(packet(PAIR, before, &[&(first.len() as u16).to_be_bytes(), &first, &second]));
            }
            (Some((before, first)), None) => send(packet(kind as u8, before, &[&first])),
            (None, said) => self.held = said.map(|spoken| (number, spoken)),
        }
    }
}

pub struct Talker {
    tracks: Vec<Track>,
    kind: Kind,
    waiting: Vec<f32>,
    number: u32,
}

impl Talker {
    pub fn new(kind: Kind) -> Result<Self> {
        let track = |grade| Ok(Track { grade, encoder: encoder(kind, grade)?, rested: 0, held: None });
        let tracks = Grade::ALL.into_iter().map(track).collect::<Result<_>>()?;
        Ok(Self { tracks, kind, waiting: Vec::with_capacity(FRAME * 2), number: 0 })
    }

    fn whole(&self) -> usize {
        if self.kind == Kind::Voice { FRAME } else { FRAME * 2 }
    }

    pub fn say(&mut self, sound: &[f32], line: &(impl Line + ?Sized)) {
        for sample in sound {
            self.waiting.push(*sample);
            if self.waiting.len() < self.whole() {
                continue;
            }
            for track in &mut self.tracks {
                track.say(self.kind, self.number, &self.waiting, line);
            }
            self.waiting.clear();
            self.number = self.number.wrapping_add(1);
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub id: String,
    pub name: String,
}

pub fn devices() -> (Vec<Device>, Vec<Device>) {
    let host = cpal::default_host();
    let named = |device: cpal::Device, records: bool| {
        let (id, about) = (device.id().ok()?.to_string(), device.description().ok()?);
        is_real(&id, &about, records).then(|| Device { id, name: about.name().to_owned() })
    };
    let microphones = host.input_devices().into_iter().flatten().filter_map(|device| named(device, true));
    let speakers = host.output_devices().into_iter().flatten().filter_map(|device| named(device, false));
    (shortened(microphones.collect()), shortened(speakers.collect()))
}

fn shortened(devices: Vec<Device>) -> Vec<Device> {
    let short = |device: &Device| device.name.rsplit_once(" Controller ").map(|(_, name)| name.to_owned());
    let shorts: Vec<_> = devices.iter().map(|device| short(device).unwrap_or(device.name.clone())).collect();
    let name = |(ix, device): (usize, Device)| match shorts.iter().filter(|other| **other == shorts[ix]).count() {
        1 => Device { name: shorts[ix].clone(), ..device },
        _ => device,
    };
    devices.into_iter().enumerate().map(name).collect()
}

fn is_real(id: &str, about: &DeviceDescription, records: bool) -> bool {
    match id.split_once(':') {
        Some(("pipewire", _)) if records => about.direction() == DeviceDirection::Input && about.driver().is_some(),
        Some(("pipewire", _)) => about.direction() == DeviceDirection::Duplex && about.driver().is_some(),
        Some(("alsa", id)) => {
            let card = id.strip_prefix("plughw:CARD=");
            card.is_some_and(|card| !card.starts_with(|first: char| first.is_ascii_digit()))
        }
        _ => true,
    }
}

fn chosen(id: Option<&String>) -> Option<cpal::Device> {
    let id: DeviceId = id?.parse().ok()?;
    cpal::default_host().device_by_id(&id)
}

#[derive(Default)]
struct Mic {
    muted: AtomicBool,
    level: AtomicU32,
}

enum Wake {
    Again,
    Changed,
    Stop,
}

pub struct Sound {
    mic: Arc<Mic>,
    choice: Arc<Mutex<Choice>>,
    wake: mpsc::Sender<Wake>,
}

pub type Sending = Arc<dyn Line + Send + Sync>;

impl Sound {
    pub fn start(
        mixer: Arc<Mixer>,
        choice: Choice,
        send: Sending,
        problem: impl Fn(String) + Send + 'static,
    ) -> Result<Self> {
        Self::open(Some(mixer), Some(send), choice, problem)
    }

    pub fn open(
        plays: Option<Arc<Mixer>>,
        records: Option<Sending>,
        choice: Choice,
        problem: impl Fn(String) + Send + 'static,
    ) -> Result<Self> {
        let mic = Arc::new(Mic::default());
        let choice = Arc::new(Mutex::new(choice));
        let (wake, woken) = mpsc::channel();
        let (hears, chosen, again) = (mic.clone(), choice.clone(), wake.clone());
        std::thread::Builder::new().name("tincan-sound".into()).spawn(move || {
            loop {
                let choice = chosen.lock().unwrap().clone();
                let cleaner = Arc::new(Mutex::new(cleaner(choice.noisy)));
                let speaker = plays.clone().map(|mixer| speaker(&choice, mixer, cleaner.clone(), again.clone()));
                let microphone =
                    records.clone().map(|send| microphone(&choice, hears.clone(), cleaner, send, again.clone()));
                if let Some(Err(error)) = &speaker {
                    problem(format!("You cannot hear anyone: {error:#}"));
                }
                if let Some(Err(error)) = &microphone {
                    problem(format!("Nobody can hear you: {error:#}"));
                }
                let woke = woken.recv();
                drop((speaker, microphone));
                match woke {
                    Ok(Wake::Again) => std::thread::sleep(PAUSE),
                    Ok(Wake::Changed) => {}
                    Ok(Wake::Stop) | Err(_) => return,
                }
                while let Ok(wake) = woken.try_recv() {
                    if matches!(wake, Wake::Stop) {
                        return;
                    }
                }
            }
        })?;
        Ok(Self { mic, choice, wake })
    }

    pub fn echo(me: EndpointId, choice: Choice, problem: impl Fn(String) + Send + 'static) -> Result<Self> {
        let mixer = Arc::new(Mixer::default());
        mixer.listen_to(&[me])?;
        let (hears, later) = (mixer.clone(), Mutex::new(VecDeque::new()));
        let send = move |packet: Vec<u8>| {
            let mut later = later.lock().unwrap();
            later.push_back(packet);
            if later.len() > ECHO_AFTER
                && let Some(packet) = later.pop_front()
            {
                hears.hear(me, &packet);
            }
        };
        Self::start(mixer, choice, Arc::new(send), problem)
    }

    pub fn choose(&self, choice: Choice) {
        *self.choice.lock().unwrap() = choice;
        self.wake.send(Wake::Changed).ok();
    }

    pub fn mute(&self, muted: bool) {
        self.mic.muted.store(muted, Relaxed);
    }

    pub fn level(&self) -> f32 {
        f32::from_bits(self.mic.level.load(Relaxed))
    }
}

impl Drop for Sound {
    fn drop(&mut self) {
        self.wake.send(Wake::Stop).ok();
    }
}

fn evens_out() -> GainController2 {
    GainController2 { adaptive_digital: Some(AdaptiveDigital::default()), ..Default::default() }
}

fn evener() -> AudioProcessing {
    let config = Config { gain_controller2: Some(evens_out()), ..Default::default() };
    let format = Format::new(RATE, 1);
    AudioProcessing::builder().config(config).capture_config(format).render_config(format).build()
}

fn cleaner(noisy: bool) -> AudioProcessing {
    let hushes = !noisy && Hush::is_quick();
    let config = Config {
        pipeline: Pipeline {
            maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz,
            multi_channel_render: false,
            ..Default::default()
        },
        high_pass_filter: Some(HighPassFilter::default()),
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: (!noisy && !hushes).then(NoiseSuppression::default),
        gain_controller2: (!hushes).then(evens_out),
        ..Default::default()
    };
    let (spoken, heard) = (Format::new(RATE, 1), Format::new(RATE, 2));
    AudioProcessing::builder().config(config).capture_config(spoken).render_config(heard).build()
}

fn agreed(device: &cpal::Device, offers: Option<SupportedStreamConfig>) -> Result<(SampleFormat, StreamConfig)> {
    let offer = offers.with_context(|| match device.description() {
        Ok(description) => format!("{description} does not work."),
        Err(_) => "The sound device does not work.".into(),
    })?;
    if !offer.sample_rate().is_multiple_of(100) {
        bail!("A sound device with {} Hz cannot be used.", offer.sample_rate());
    }
    let config =
        StreamConfig { channels: offer.channels(), sample_rate: offer.sample_rate(), buffer_size: BufferSize::Default };
    Ok((offer.sample_format(), config))
}

fn on_trouble(again: mpsc::Sender<Wake>) -> impl FnMut(cpal::Error) + Send + 'static {
    move |error| match error.kind() {
        ErrorKind::DeviceNotAvailable | ErrorKind::StreamInvalidated => drop(again.send(Wake::Again)),
        _ => log::info!("sound: {error}"),
    }
}

fn speaker(
    choice: &Choice,
    mixer: Arc<Mixer>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream> {
    let usual = || cpal::default_host().default_output_device();
    let device = chosen(choice.speaker.as_ref()).or_else(usual).context("There is no speaker.")?;
    let (format, config) = agreed(&device, device.default_output_config().ok())?;
    match format {
        SampleFormat::F32 => play::<f32>(&device, config, mixer, cleaner, again),
        SampleFormat::I16 => play::<i16>(&device, config, mixer, cleaner, again),
        SampleFormat::I32 => play::<i32>(&device, config, mixer, cleaner, again),
        SampleFormat::U16 => play::<u16>(&device, config, mixer, cleaner, again),
        format => bail!("A speaker with {format} sound cannot be used."),
    }
}

fn play<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: StreamConfig,
    mixer: Arc<Mixer>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream> {
    let (ours, theirs) = (Format::new(RATE, 2), Format::new(config.sample_rate, 2));
    let channels = usize::from(config.channels);
    let frames = theirs.num_frames();
    let (mut left, mut right) = (vec![0.; frames], vec![0.; frames]);
    let mut at = frames;
    let fill = move |out: &mut [T], _: &_| {
        for frame in out.chunks_mut(channels) {
            if at == frames {
                let [from_left, from_right] = &mixer.mix();
                let from: [&[f32]; 2] = [from_left, from_right];
                let mut cleaner = cleaner.lock().unwrap();
                if cleaner.process_render_f32_with_config(&from, &ours, &theirs, &mut [&mut left, &mut right]).is_err()
                {
                    left.fill(0.);
                    right.fill(0.);
                }
                at = 0;
            }
            frame.fill(T::EQUILIBRIUM);
            match frame {
                [only] => *only = T::from_sample((left[at] + right[at]) / 2.),
                [first, second, ..] => {
                    *first = T::from_sample(left[at]);
                    *second = T::from_sample(right[at]);
                }
                [] => {}
            }
            at += 1;
        }
    };
    let stream = device.build_output_stream(config, fill, on_trouble(again), None)?;
    stream.play()?;
    Ok(stream)
}

fn microphone(
    choice: &Choice,
    mic: Arc<Mic>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    send: Sending,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream> {
    let usual = || cpal::default_host().default_input_device();
    let device = chosen(choice.microphone.as_ref()).or_else(usual).context("There is no microphone.")?;
    let (format, config) = agreed(&device, device.default_input_config().ok())?;
    match format {
        SampleFormat::F32 => record::<f32>(&device, config, choice.noisy, mic, cleaner, send, again),
        SampleFormat::I16 => record::<i16>(&device, config, choice.noisy, mic, cleaner, send, again),
        SampleFormat::I32 => record::<i32>(&device, config, choice.noisy, mic, cleaner, send, again),
        SampleFormat::U16 => record::<u16>(&device, config, choice.noisy, mic, cleaner, send, again),
        format => bail!("A microphone with {format} sound cannot be used."),
    }
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    config: StreamConfig,
    noisy: bool,
    mic: Arc<Mic>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    send: Sending,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let (theirs, ours) = (Format::new(config.sample_rate, 1), Format::new(RATE, 1));
    let mut hush = if noisy { None } else { Hush::new().map(|hush| (hush, evener())) };
    let channels = usize::from(config.channels);
    let mut talker = Talker::new(Kind::Voice)?;
    let mut block = Vec::with_capacity(theirs.num_frames());
    let take = move |sound: &[T], _: &_| {
        for frame in sound.chunks(channels) {
            block.push(frame.iter().map(|sample| f32::from_sample(*sample)).sum::<f32>() / channels as f32);
            if block.len() < theirs.num_frames() {
                continue;
            }
            let mut clean = [0.; BLOCK];
            let cleaned =
                cleaner.lock().unwrap().process_capture_f32_with_config(&[&block], &theirs, &ours, &mut [&mut clean]);
            block.clear();
            let muted = mic.muted.load(Relaxed);
            if cleaned.is_err() || muted {
                clean.fill(0.);
            }
            if let Some((hush, evener)) = &mut hush {
                hush.quieten(&mut clean);
                let quiet = clean;
                if muted || evener.process_capture_f32(&[&quiet], &mut [&mut clean]).is_err() {
                    clean.fill(0.);
                }
            }
            let level = follow(f32::from_bits(mic.level.load(Relaxed)), &clean);
            mic.level.store(level.to_bits(), Relaxed);
            if !muted {
                talker.say(&clean, &*send);
            }
        }
    };
    let stream = device.build_input_stream(config, take, on_trouble(again), None)?;
    stream.play()?;
    Ok(stream)
}

#[cfg(test)]
mod tests {
    use super::*;
    use iroh::SecretKey;
    use std::cell::RefCell;

    #[test]
    fn a_cue_is_heard_and_ends() {
        let loudest = |mixer: &Mixer| mixer.mix()[0].iter().fold(0_f32, |most, sample| most.max(sample.abs()));
        for cue in [Cue::Sent, Cue::Received, Cue::Joined, Cue::Left, Cue::On, Cue::Off] {
            let mixer = Mixer::default();
            mixer.ring(cue);
            let blocks: Vec<_> = (0..CUE_LASTS / BLOCK).map(|_| loudest(&mixer)).collect();
            assert!(blocks.iter().any(|most| *most > 0.08) && blocks.iter().all(|most| *most < 0.5));
            assert!(blocks.last().unwrap() < &0.005);
            assert_eq!(loudest(&mixer), 0.);
        }
    }

    #[test]
    fn a_voice_survives_a_bad_network() {
        let from = SecretKey::generate().public();
        let mixer = Mixer::default();
        mixer.listen_to(&[from]).unwrap();
        let mut talker = Talker::new(Kind::Voice).unwrap();
        let packets = RefCell::new(Vec::new());
        for block in 0..400 {
            let tone: Vec<_> = (0..BLOCK).map(|n| ((block * BLOCK + n) as f32 * 0.0576).sin() * 0.3).collect();
            talker.say(&tone, &|packet: Vec<u8>| packets.borrow_mut().push(packet));
        }
        let mut packets = packets.into_inner();
        assert_eq!(packets.len(), 200);
        packets.chunks_mut(2).for_each(|pair| pair.reverse());

        let (mut quietest, mut loudest) = (f32::MAX, 0_f32);
        for (n, pair) in packets.chunks(2).enumerate() {
            for (m, packet) in pair.iter().enumerate() {
                if (n * 2 + m) % 17 != 3 {
                    mixer.hear(from, packet);
                }
            }
            for _ in 0..4 {
                let [block, right] = mixer.mix();
                assert!(block.iter().zip(right).all(|(left, right)| (left - right).abs() < 1e-4));
                let loudness = (block.iter().map(|sample| sample * sample).sum::<f32>() / BLOCK as f32).sqrt();
                if n > 5 {
                    quietest = quietest.min(loudness);
                    loudest = loudest.max(loudness);
                }
            }
        }
        println!("between {quietest} and {loudest}");
        assert!(quietest > 0.05 && loudest < 0.4);

        mixer.hear(from, &[0, 0]);
        mixer.hear(from, &[9, 0, 0, 0, 0, 1, 2, 3]);
        mixer.hear(from, &[0, 255, 255, 255, 255, 1, 2, 3]);
        for _ in 0..40 {
            mixer.mix();
        }
        assert!(mixer.levels()[0].1 < 0.05);
    }

    #[test]
    fn someone_far_behind_catches_up() {
        let from = SecretKey::generate().public();
        let mixer = Mixer::default();
        mixer.listen_to(&[from]).unwrap();
        for number in 0..500_u32 {
            mixer.hear(from, &[&[0], &number.to_be_bytes()[..]].concat());
        }
        assert!(mixer.0.lock().unwrap().voices[&(from, Kind::Voice)].packets.len() <= FURTHEST_BEHIND);
    }

    #[test]
    fn a_voice_that_was_held_up_is_soon_close_again() {
        let mut talker = Talker::new(Kind::Voice).unwrap();
        let packets = RefCell::new(VecDeque::new());
        for block in 0..2100 {
            let tone: Vec<_> = (0..BLOCK).map(|n| ((block * BLOCK + n) as f32 * 0.0576).sin() * 0.3).collect();
            talker.say(&tone, &|packet: Vec<u8>| packets.borrow_mut().push_back(packet));
        }
        let (mut packets, mut voice) = (packets.into_inner(), Voice::new().unwrap());
        let mut hear = |voice: &mut Voice| {
            let packet = packets.pop_front().unwrap();
            voice.hear(u32::from_be_bytes(packet[1..5].try_into().unwrap()), &packet[5..]);
        };
        (0..FURTHEST_BEHIND).for_each(|_| hear(&mut voice));
        let mut sound: Vec<f32> = Vec::new();
        for _ in 0..1000 {
            voice.decode().unwrap();
            sound.extend(voice.ready.drain(..).step_by(2));
            hear(&mut voice);
        }
        assert!(voice.packets.len() <= HEAD_START + 1, "{} are waiting", voice.packets.len());
        let steepest = sound.windows(2).fold(0_f32, |most, pair| most.max((pair[1] - pair[0]).abs()));
        assert!(steepest < 0.1, "a jump of {steepest}");
    }

    #[test]
    fn a_voice_waits_as_long_as_the_network_makes_it() {
        let mut talker = Talker::new(Kind::Voice).unwrap();
        let packets = RefCell::new(VecDeque::new());
        let tone: Vec<_> = (0..FRAME * 4600).map(|n| (n as f32 * 0.0576).sin() * 0.3).collect();
        talker.say(&tone, &|packet: Vec<u8>| packets.borrow_mut().push_back(packet));
        let (mut packets, mut voice) = (packets.into_inner(), Voice::new().unwrap());
        let mut play = |voice: &mut Voice, frames: usize, at_once: usize| {
            let mut gaps = 0;
            for frame in 1..=frames {
                if frame % at_once == 0 {
                    for packet in packets.drain(..at_once) {
                        voice.hear(u32::from_be_bytes(packet[1..5].try_into().unwrap()), &packet[5..]);
                    }
                }
                voice.decode();
                gaps += usize::from(voice.starved);
            }
            gaps
        };
        play(&mut voice, 60, 1);
        assert!(play(&mut voice, 60, 6) > 0 && voice.wait > HEAD_START);
        assert_eq!(play(&mut voice, 300, 6), 0);
        assert_eq!(play(&mut voice, 4100, 1), 0);
        assert_eq!(voice.wait, LEAST_WAIT);
        assert!(voice.packets.len() <= LEAST_WAIT + 1, "{} are waiting", voice.packets.len());
    }

    #[test]
    fn a_weaker_line_carries_less() {
        struct Each(RefCell<[usize; 3]>);
        impl Line for Each {
            fn has(&self, _: Kind, _: Grade) -> bool {
                true
            }
            fn send(&self, _: Kind, grade: Grade, newer: bool, packet: Vec<u8>) {
                if !newer {
                    self.0.borrow_mut()[grade as usize] += packet.len();
                }
            }
        }
        for kind in [Kind::Voice, Kind::Film] {
            let mut talker = Talker::new(kind).unwrap();
            let mut seed = 1_u32;
            let grain = || {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (seed >> 24) as f32 / 1000.
            };
            let sound: Vec<_> = std::iter::repeat_with(grain).take(FRAME * 100).collect();
            let sent = Each(RefCell::default());
            talker.say(&sound, &sent);
            let [clear, relayed, weak] = sent.0.into_inner();
            assert!(relayed * 3 < clear * 2, "{relayed} of {clear}");
            assert!(weak > 0 && weak < relayed, "{weak} of {relayed}");
        }
    }

    struct Newest(Grade, RefCell<Vec<Vec<u8>>>);

    impl Line for Newest {
        fn has(&self, _: Kind, grade: Grade) -> bool {
            grade == self.0
        }

        fn send(&self, _: Kind, _: Grade, newer: bool, packet: Vec<u8>) {
            if newer {
                self.1.borrow_mut().push(packet);
            }
        }
    }

    fn syllables(from: usize) -> Vec<f32> {
        let voice = |n: usize| {
            let at = n as f32 / RATE as f32;
            let hum: f32 = (1..12).map(|over| (TAU * 140. * over as f32 * at).sin() / over as f32).sum();
            hum * 0.25 * (TAU * 4. * at).sin().max(0.)
        };
        (from..from + FRAME).map(voice).collect()
    }

    #[test]
    fn a_voice_on_a_weak_line_is_heard_and_says_nothing_when_silent() {
        for grade in [Grade::Clear, Grade::Weak] {
            let from = SecretKey::generate().public();
            let mixer = Mixer::default();
            mixer.listen_to(&[from]).unwrap();
            let (mut talker, line) = (Talker::new(Kind::Voice).unwrap(), Newest(grade, RefCell::default()));
            let (mut sent, mut loudest) = ([0; 3], [0_f32; 3]);
            for frame in 0..600 {
                let part = frame / 200;
                let sound = if part == 1 { vec![0.; FRAME] } else { syllables(frame * FRAME) };
                talker.say(&sound, &line);
                for packet in line.1.borrow_mut().drain(..) {
                    sent[part] += 1;
                    if sent[part] % 11 != 5 {
                        mixer.hear(from, &packet);
                    }
                }
                for _ in 0..2 {
                    let block = mixer.mix()[0];
                    if frame % 200 > 60 {
                        let sum: f32 = block.iter().map(|sample| sample * sample).sum();
                        loudest[part] = loudest[part].max((sum / BLOCK as f32).sqrt());
                    }
                }
            }
            let most = if grade == Grade::Weak { 105 } else { 200 };
            assert!(sent[0] > most * 3 / 4 && sent[0] <= most, "{grade:?} sent {sent:?}");
            assert!(sent[1] < 30, "{grade:?} sent {sent:?}");
            assert!(loudest[0] > 0.05 && loudest[2] > 0.05 && loudest[1] < 0.01, "{grade:?} heard {loudest:?}");
        }
    }

    #[test]
    fn a_closed_stream_is_not_heard() {
        let from = SecretKey::generate().public();
        let mixer = Mixer::default();
        mixer.listen_to(&[from]).unwrap();
        let waiting = |kind| mixer.0.lock().unwrap().voices[&(from, kind)].packets.len();
        let hear = |kind: Kind, number| mixer.hear(from, &packet(kind as u8, number, &[&[1, 2, 3]]));
        mixer.leave_out(from, true);
        hear(Kind::Film, 1);
        hear(Kind::Voice, 1);
        assert_eq!([waiting(Kind::Film), waiting(Kind::Voice)], [0, 1]);
        mixer.leave_out(from, false);
        hear(Kind::Film, 2);
        assert_eq!(waiting(Kind::Film), 1);
        for broken in [&[][..], &[0], &[0, 9, 1], &[255, 255]] {
            mixer.hear(from, &packet(PAIR, 5, &[broken]));
        }
        assert_eq!(waiting(Kind::Voice), 1);
        mixer.hear(from, &packet(PAIR, 5, &[&[0, 1, 7, 8, 9]]));
        assert_eq!(waiting(Kind::Voice), 3);
    }

    #[test]
    fn a_voice_message_plays_to_its_end() {
        let (mixer, packets) = (Mixer::default(), RefCell::new(Vec::new()));
        let tone: Vec<_> = (0..FRAME * 50).map(|n| (n as f32 * 0.0576).sin() * 0.3).collect();
        Talker::new(Kind::Voice)
            .unwrap()
            .say(&tone, &|packet: Vec<u8>| packets.borrow_mut().push(packet[5..].to_vec()));
        mixer.deafen(true);
        mixer.play(packets.into_inner()).unwrap();
        let blocks: Vec<_> = std::iter::from_fn(|| mixer.played().map(|_| follow(0., &mixer.mix()[0]))).collect();
        assert_eq!(blocks.len(), 101);
        assert!(blocks[10..100].iter().all(|loudness| *loudness > 0.5));
    }

    #[test]
    fn a_film_keeps_its_sides_and_its_volume() {
        let from = SecretKey::generate().public();
        let mixer = Mixer::default();
        mixer.listen_to(&[from]).unwrap();
        let mut talker = Talker::new(Kind::Film).unwrap();
        let loudness = |block: &[f32]| (block.iter().map(|sample| sample * sample).sum::<f32>() / BLOCK as f32).sqrt();
        let mut play = |from_frame: usize| {
            let mut last = [0.; 2];
            for frame in from_frame..from_frame + 50 {
                let tone = |n: usize| (((frame * FRAME + n) as f32) * 0.0576).sin() * 0.3;
                let sound: Vec<_> = (0..FRAME).flat_map(|n| [tone(n), 0.]).collect();
                talker.say(&sound, &|packet: Vec<u8>| mixer.hear(from, &packet));
                for _ in 0..2 {
                    last = mixer.mix().each_ref().map(|side| loudness(side));
                }
            }
            last
        };
        let [left, right] = play(0);
        assert!(left > 0.15 && right < 0.02, "{left} and {right}");
        mixer.set_volume(from, Kind::Film, 0.5);
        let [quieter, _] = play(50);
        assert!((quieter / left - 0.5).abs() < 0.1, "{quieter} after {left}");
        mixer.set_volume(from, Kind::Voice, 9.);
        assert_eq!(mixer.levels()[0].1, 0.);
        mixer.deafen(true);
        assert_eq!(play(100), [0., 0.]);
        mixer.deafen(false);
        assert!(play(150)[0] > 0.05);
    }
}
