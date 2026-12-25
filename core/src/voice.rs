use crate::saved::Choice;
use anyhow::{Context, Result, bail};
use bytes::Bytes;
use cpal::{
    BufferSize, DeviceId, ErrorKind, FromSample, Sample, SampleFormat, SizedSample, StreamConfig,
    SupportedStreamConfig,
    traits::{DeviceTrait, HostTrait, StreamTrait},
};
use iroh::{EndpointId, endpoint::Connection};
use opus::{Application, Bitrate, Channels, Decoder, Encoder};
use sonora::{
    AudioProcessing, Config, StreamConfig as Format,
    config::{
        AdaptiveDigital, EchoCanceller, GainController2, HighPassFilter, MaxProcessingRate, NoiseSuppression, Pipeline,
    },
};
use std::{
    collections::{BTreeMap, HashMap, VecDeque, hash_map::Entry},
    f32::consts::TAU,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

const RATE: u32 = 48_000;
const BLOCK: usize = 480;
const FRAME: usize = 960;
const LONGEST_FRAME: usize = 5760;
const HEAD_START: usize = 3;
const LEAST_WAIT: usize = 2;
const MOST_WAIT: usize = 8;
const FURTHEST_BEHIND: usize = 12;
const MOST_LOST: usize = 5;
const WATCHED: usize = 50;
const CALM: usize = 10;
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
        })
    }

    fn hear(&mut self, number: u32, sound: &[u8]) {
        if self.next.is_none_or(|next| number >= next) {
            self.packets.insert(number, sound.to_vec());
            if std::mem::take(&mut self.starved) {
                self.wait = (self.wait + 1).min(MOST_WAIT);
                self.calm = 0;
            }
        }
        while self.packets.len() > FURTHEST_BEHIND {
            self.packets.pop_first();
            self.next = self.packets.keys().next().copied();
        }
    }

    fn decode(&mut self) -> Option<()> {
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

#[derive(Clone, Copy, Debug)]
pub enum Cue {
    Sent,
    Received,
    Joined,
    Left,
}

impl Cue {
    fn notes(self) -> &'static [(f32, f32, f32)] {
        match self {
            Self::Sent => &[(0., 704., 0.16)],
            Self::Received => &[(0., 528., 0.24), (0.06, 1056., 0.2)],
            Self::Joined => &[(0., 528., 0.2), (0.1, 704., 0.2)],
            Self::Left => &[(0., 704., 0.2), (0.1, 528., 0.2)],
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

    pub fn deafen(&self, deaf: bool) {
        self.1.store(deaf, Relaxed);
    }

    pub fn hear(&self, from: EndpointId, packet: &[u8]) {
        let Some((kind, packet)) = packet.split_first() else { return };
        let Some((number, sound)) = packet.split_first_chunk() else { return };
        let kind = match kind {
            0 => Kind::Voice,
            1 => Kind::Film,
            _ => return,
        };
        if let Some(voice) = self.0.lock().unwrap().voices.get_mut(&(from, kind)) {
            voice.hear(u32::from_be_bytes(*number), sound);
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
        let Heard { tape, cue, voices, volumes } = &mut *self.0.lock().unwrap();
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
    fn has(&self, relayed: bool) -> bool;
    fn send(&self, relayed: bool, packet: Vec<u8>);
}

impl<F: Fn(Vec<u8>)> Line for F {
    fn has(&self, relayed: bool) -> bool {
        !relayed
    }

    fn send(&self, _: bool, packet: Vec<u8>) {
        self(packet);
    }
}

#[derive(Default)]
pub struct Listeners(Mutex<Vec<(Connection, Arc<AtomicBool>)>>);

impl Listeners {
    pub fn set(&self, people: Vec<(Connection, Arc<AtomicBool>)>) {
        *self.0.lock().unwrap() = people;
    }
}

impl Line for Listeners {
    fn has(&self, relayed: bool) -> bool {
        self.0.lock().unwrap().iter().any(|(_, through)| through.load(Relaxed) == relayed)
    }

    fn send(&self, relayed: bool, packet: Vec<u8>) {
        let packet = Bytes::from(packet);
        for (conn, _) in self.0.lock().unwrap().iter().filter(|(_, through)| through.load(Relaxed) == relayed) {
            conn.send_datagram(packet.clone()).ok();
        }
    }
}

fn encoder(kind: Kind, relayed: bool) -> Result<Encoder> {
    let (channels, purpose) = match kind {
        Kind::Voice => (Channels::Mono, Application::Voip),
        Kind::Film => (Channels::Stereo, Application::Audio),
    };
    let bitrate = match (kind, relayed) {
        (Kind::Voice, false) => 64_000,
        (Kind::Voice, true) => 32_000,
        (Kind::Film, false) => 160_000,
        (Kind::Film, true) => 64_000,
    };
    let mut encoder = Encoder::new(RATE, channels, purpose)?;
    encoder.set_bitrate(Bitrate::Bits(bitrate))?;
    if kind == Kind::Voice {
        encoder.set_inband_fec(true)?;
        encoder.set_packet_loss_perc(5)?;
    }
    Ok(encoder)
}

pub struct Talker {
    direct: Encoder,
    relayed: Encoder,
    kind: Kind,
    waiting: Vec<f32>,
    number: u32,
}

impl Talker {
    pub fn new(kind: Kind) -> Result<Self> {
        let (direct, relayed) = (encoder(kind, false)?, encoder(kind, true)?);
        Ok(Self { direct, relayed, kind, waiting: Vec::with_capacity(FRAME * 2), number: 0 })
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
            for (relayed, encoder) in [(false, &mut self.direct), (true, &mut self.relayed)] {
                if !line.has(relayed) {
                    continue;
                }
                let mut packet = vec![0; 1100];
                packet[0] = self.kind as u8;
                packet[1..5].copy_from_slice(&self.number.to_be_bytes());
                if let Ok(length) = encoder.encode_float(&self.waiting, &mut packet[5..]) {
                    packet.truncate(5 + length);
                    line.send(relayed, packet);
                }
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
    let named = |device: cpal::Device| {
        Some(Device { id: device.id().ok()?.to_string(), name: device.description().ok()?.name().to_owned() })
    };
    let microphones = host.input_devices().into_iter().flatten().filter_map(named).collect();
    let speakers = host.output_devices().into_iter().flatten().filter_map(named).collect();
    (microphones, speakers)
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

fn cleaner(noisy: bool) -> AudioProcessing {
    let gain = GainController2 { adaptive_digital: Some(AdaptiveDigital::default()), ..Default::default() };
    let config = Config {
        pipeline: Pipeline {
            maximum_internal_processing_rate: MaxProcessingRate::Rate48kHz,
            multi_channel_render: false,
            ..Default::default()
        },
        high_pass_filter: Some(HighPassFilter::default()),
        echo_canceller: Some(EchoCanceller::default()),
        noise_suppression: (!noisy).then(NoiseSuppression::default),
        gain_controller2: Some(gain),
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
        SampleFormat::F32 => record::<f32>(&device, config, mic, cleaner, send, again),
        SampleFormat::I16 => record::<i16>(&device, config, mic, cleaner, send, again),
        SampleFormat::I32 => record::<i32>(&device, config, mic, cleaner, send, again),
        SampleFormat::U16 => record::<u16>(&device, config, mic, cleaner, send, again),
        format => bail!("A microphone with {format} sound cannot be used."),
    }
}

fn record<T: SizedSample>(
    device: &cpal::Device,
    config: StreamConfig,
    mic: Arc<Mic>,
    cleaner: Arc<Mutex<AudioProcessing>>,
    send: Sending,
    again: mpsc::Sender<Wake>,
) -> Result<cpal::Stream>
where
    f32: FromSample<T>,
{
    let (theirs, ours) = (Format::new(config.sample_rate, 1), Format::new(RATE, 1));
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
            if cleaned.is_err() || mic.muted.load(Relaxed) {
                clean.fill(0.);
            }
            let level = follow(f32::from_bits(mic.level.load(Relaxed)), &clean);
            mic.level.store(level.to_bits(), Relaxed);
            if !mic.muted.load(Relaxed) {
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
        for cue in [Cue::Sent, Cue::Received, Cue::Joined, Cue::Left] {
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
        for block in 0..1200 {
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
        for _ in 0..500 {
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
        talker.say(&vec![0.1; FRAME * 2000], &|packet: Vec<u8>| packets.borrow_mut().push_back(packet));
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
        assert_eq!(play(&mut voice, 1200, 1), 0);
        assert_eq!(voice.wait, LEAST_WAIT);
        assert!(voice.packets.len() <= LEAST_WAIT + 1, "{} are waiting", voice.packets.len());
    }

    #[test]
    fn a_relay_carries_less() {
        struct Both(RefCell<[usize; 2]>);
        impl Line for Both {
            fn has(&self, _: bool) -> bool {
                true
            }
            fn send(&self, relayed: bool, packet: Vec<u8>) {
                self.0.borrow_mut()[usize::from(relayed)] += packet.len();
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
            let sent = Both(RefCell::default());
            talker.say(&sound, &sent);
            let [direct, relayed] = sent.0.into_inner();
            assert!(relayed > 0 && relayed * 3 < direct * 2, "{relayed} of {direct}");
        }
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
