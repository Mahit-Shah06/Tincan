use crate::node::Road;
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer, images::Image};
use iroh::{
    EndpointId,
    endpoint::{Connection, RecvStream},
};
use openh264::{
    OpenH264API,
    decoder::Decoder,
    encoder::{BitRate, Encoder, EncoderConfig, FrameRate, IntraFramePeriod, RateControlMode, UsageType},
    formats::{RgbaSliceU8, YUVBuffer, YUVSource},
};
use std::{
    collections::VecDeque,
    fmt,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering::Relaxed},
        mpsc::RecvTimeoutError,
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc;
use xcap::{FrameReceiver, Monitor, VideoRecorder, Window, image::RgbaImage};

pub const SCREEN: u8 = 2;

pub(crate) const SMALL: usize = 480;
const WHOLE: usize = 1920;
const LARGEST: usize = 8 * 1024 * 1024;
const MOST_WAITING: usize = 60;
#[cfg(any(windows, target_os = "macos"))]
const FASTEST: u32 = 60;
const SLICE: u32 = 200_000;
const MOST_THREADS: usize = 4;
pub(crate) const QUIET: Duration = Duration::from_millis(250);
const SETTLING: usize = 8;
const UNSEEN: Duration = Duration::from_millis(200);
const GLIMPSE: Duration = Duration::from_secs(1);
const LEFT_ALONE: Duration = Duration::from_secs(3);
const MIRRORED: Duration = Duration::from_millis(100);
const MIRRORED_WHOLE: Duration = Duration::from_millis(30);
#[cfg(windows)]
const PROOF: usize = 8;
const CLOGGED: Duration = Duration::from_millis(250);
const HICCUP: Duration = Duration::from_millis(500);
const FORGIVEN: Duration = Duration::from_secs(1);
const SLACK: Duration = Duration::from_millis(30);
const MEASURED: Duration = Duration::from_millis(100);
const NARROW: u32 = 1_000_000;
const CROWDED_FOR: Duration = Duration::from_secs(10);
const WEAK_FOR: Duration = Duration::from_secs(60);
const SLOWER_AFTER: Duration = Duration::from_millis(500);
const SETTLES_IN: Duration = Duration::from_secs(1);
const FASTER_AFTER: Duration = Duration::from_secs(4);
const FASTER_AT_LAST: Duration = Duration::from_secs(120);

#[derive(Clone, Copy, PartialEq)]
pub struct Style {
    smooth: bool,
    pace: u32,
}

impl Style {
    pub fn new(smooth: bool, pace: Option<u32>) -> Self {
        Self { smooth, pace: pace.unwrap_or(if smooth { 60 } else { 30 }) }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Rung {
    pub widest: usize,
    pub bitrate: u32,
    pub pace: u32,
}

const fn rung(widest: usize, bitrate: u32, pace: u32) -> Rung {
    Rung { widest, bitrate, pace }
}

const SHARP: [Rung; 9] = [
    rung(2560, 20_000_000, 60),
    rung(2560, 12_000_000, 60),
    rung(1920, 8_000_000, 60),
    rung(1600, 4_000_000, 60),
    rung(1280, 2_000_000, 30),
    rung(1280, 1_000_000, 30),
    rung(960, 500_000, 20),
    rung(960, 250_000, 15),
    rung(640, 150_000, 15),
];
const SMOOTH: [Rung; 9] = [
    rung(1920, 20_000_000, 60),
    rung(1920, 12_000_000, 60),
    rung(1280, 7_000_000, 60),
    rung(1280, 4_000_000, 60),
    rung(960, 2_000_000, 60),
    rung(640, 1_000_000, 30),
    rung(640, 500_000, 30),
    rung(480, 250_000, 20),
    rung(400, 150_000, 15),
];
const LAST: usize = SHARP.len() - 1;
const THROUGH_A_RELAY: usize = LAST - 1;
const BEGINS_AT: usize = 4;
const MOST_STEPS: usize = 2;

pub struct Picture {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

impl fmt::Debug for Picture {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Picture {}x{}", self.width, self.height)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Screen(u32),
    Window(u32),
    Game(u32),
}

#[derive(Clone, Debug)]
pub struct Source {
    pub what: What,
    pub name: String,
    pub picture: Option<Arc<Picture>>,
}

pub fn sources() -> Vec<Source> {
    let screens = Monitor::all().unwrap_or_default();
    let only = screens.len() == 1;
    let screens = screens.into_iter().enumerate().filter_map(|(n, monitor)| {
        let name = if only { "The whole screen".into() } else { format!("Screen {}", n + 1) };
        let picture = if is_wayland() { None } else { monitor.capture_image().ok().and_then(small) };
        Some(Source { what: What::Screen(monitor.id().ok()?), name, picture })
    });
    let windows = if is_wayland() { Vec::new() } else { Window::all().unwrap_or_default() };
    let windows = windows.into_iter().filter_map(|window| {
        let title = window.title().ok()?;
        let size = window.width().ok()?.min(window.height().ok()?);
        if window.pid().ok()? == std::process::id() || title.trim().is_empty() || size < 80 {
            return None;
        }
        let picture =
            if window.is_minimized().ok()? { return None } else { window.capture_image().ok().and_then(small)? };
        Some(Source { what: What::Window(window.id().ok()?), name: title, picture: Some(picture) })
    });
    screens.chain(windows).collect()
}

pub fn owner(id: u32) -> Option<u32> {
    let window = Window::all().ok()?.into_iter().find(|window| window.id().is_ok_and(|other| other == id))?;
    window.pid().ok()
}

fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
}

fn small(image: RgbaImage) -> Option<Arc<Picture>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    miniature(&mut Resizer::new(), image.into_raw(), width, height, SMALL).ok().map(Arc::new)
}

pub(crate) fn miniature(
    resizer: &mut Resizer,
    pixels: Vec<u8>,
    width: usize,
    height: usize,
    widest: usize,
) -> Result<Picture> {
    let (mut bgra, (width, height)) = fit(resizer, pixels, width, height, widest)?;
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Ok(Picture { width: width as u32, height: height as u32, bgra })
}

#[derive(Clone, Default)]
pub struct View(Arc<Mutex<Shown>>);

#[derive(Default)]
struct Shown {
    waiting: Option<Waiting>,
    closed: bool,
}

struct Waiting {
    picture: Picture,
    since: Instant,
    put: Instant,
}

impl View {
    pub fn take(&self) -> Option<Picture> {
        self.0.lock().unwrap().waiting.take().map(|waiting| waiting.picture)
    }

    pub fn close(&self, closed: bool) {
        *self.0.lock().unwrap() = Shown { waiting: None, closed };
    }

    pub fn is_closed(&self) -> bool {
        self.0.lock().unwrap().closed
    }

    pub(crate) fn wants_picture(&self) -> bool {
        let shown = self.0.lock().unwrap();
        !shown.closed && shown.waiting.as_ref().is_none_or(|waiting| waiting.since.elapsed() < LEFT_ALONE)
    }

    fn put(&self, picture: Picture) -> bool {
        let (mut shown, now) = (self.0.lock().unwrap(), Instant::now());
        if shown.closed {
            return false;
        }
        let since = shown.waiting.as_ref().map(|waiting| waiting.since);
        shown.waiting = Some(Waiting { picture, since: since.unwrap_or(now), put: now });
        since.is_none()
    }

    fn is_watched(&self) -> bool {
        let shown = self.0.lock().unwrap();
        let is_seen = |waiting: &Waiting| waiting.since.elapsed() < UNSEEN || waiting.put.elapsed() > GLIMPSE;
        !shown.closed && shown.waiting.as_ref().is_none_or(is_seen)
    }
}

impl fmt::Debug for View {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("View")
    }
}

struct Viewer {
    id: EndpointId,
    frames: mpsc::UnboundedSender<Bytes>,
    road: Arc<Road>,
    waiting: VecDeque<(Instant, usize)>,
    seen: Instant,
    carried: usize,
    busy: Duration,
    carries: Option<u32>,
    stuck: Option<(Instant, Instant)>,
    crowded: Option<Instant>,
    weak: Option<Instant>,
    behind: bool,
    small: bool,
}

impl Viewer {
    fn new(id: EndpointId, frames: mpsc::UnboundedSender<Bytes>, road: Arc<Road>, now: Instant) -> Self {
        Self {
            id,
            frames,
            road,
            waiting: VecDeque::new(),
            seen: now,
            carried: 0,
            busy: Duration::ZERO,
            carries: None,
            stuck: None,
            crowded: None,
            weak: None,
            behind: true,
            small: false,
        }
    }

    fn looks(&self) -> bool {
        self.road.looks.load(Relaxed)
    }

    fn is_apart(&self) -> bool {
        self.weak.is_some() || self.road.relayed.load(Relaxed)
    }

    fn is_new_to(&self, small: bool) -> bool {
        self.behind || self.small != small
    }

    fn delay(&self) -> Duration {
        Duration::from_millis(self.road.delay.load(Relaxed).into()) + SLACK
    }

    fn is_clogged(&self, now: Instant) -> bool {
        let is_late = |(sent, _): &(Instant, usize)| now.saturating_duration_since(*sent) > self.delay() + CLOGGED;
        self.waiting.len() >= MOST_WAITING || self.waiting.front().is_some_and(is_late)
    }

    fn is_strained(&self, now: Instant) -> bool {
        let lasts = |(first, _)| now.saturating_duration_since(first) >= HICCUP;
        self.is_clogged(now) && self.stuck.is_some_and(lasts)
    }

    fn on_the_way(&self, now: Instant) -> Option<(usize, Duration)> {
        let (sent, bytes) = *self.waiting.front()?;
        Some((bytes, now.saturating_duration_since(self.seen.max(sent + self.delay()))))
    }

    fn see(&mut self, now: Instant) {
        let Some((bytes, spent)) = self.on_the_way(now) else { return };
        let queued = self.waiting.pop_front().is_some_and(|(sent, _)| sent + self.delay() <= self.seen);
        self.seen = now;
        if queued || spent >= SLACK {
            self.carried += bytes;
            self.busy += spent;
        }
        if self.busy >= MEASURED {
            self.carries = Some(speed(self.carried, self.busy));
            (self.carried, self.busy) = (0, Duration::ZERO);
        }
    }

    fn carries(&self, now: Instant) -> u32 {
        let known = self.carries.unwrap_or(u32::MAX);
        match self.on_the_way(now) {
            Some((bytes, spent)) if spent >= MEASURED => known.min(speed(bytes, spent)),
            _ => known,
        }
    }

    fn affords(&self, now: Instant) -> u32 {
        self.carries(now) / 10 * 7
    }

    fn judge(&mut self, now: Instant, caught_up: bool) {
        self.behind |= !self.looks();
        self.stuck.take_if(|(_, last)| now.saturating_duration_since(*last) > FORGIVEN);
        if self.is_clogged(now) {
            self.stuck.get_or_insert((now, now)).1 = now;
        }
        let strained = self.is_strained(now);
        if strained && self.carries(now) < NARROW {
            self.crowded = Some(now);
        }
        self.crowded.take_if(|since| now.saturating_duration_since(*since) > CROWDED_FOR);
        self.road.crowded.store(self.crowded.is_some(), Relaxed);
        self.weak.take_if(|since| caught_up || now.saturating_duration_since(*since) > WEAK_FOR);
        if strained && self.weak.is_some() {
            self.weak = Some(now);
        }
    }
}

impl Drop for Viewer {
    fn drop(&mut self) {
        self.road.crowded.store(false, Relaxed);
    }
}

fn speed(bytes: usize, spent: Duration) -> u32 {
    (bytes as f64 * 8. / spent.as_secs_f64()) as u32
}

#[derive(Clone, Copy)]
struct Strain {
    affords: u32,
    since: Instant,
}

#[derive(Default)]
struct Crowd {
    looks: bool,
    ready: bool,
    whole: bool,
    relayed: bool,
    strain: Option<Strain>,
}

#[derive(Default)]
struct Viewers(Mutex<Vec<Viewer>>);

impl Viewers {
    fn divide(&self, now: Instant, bitrate: u32, caught_up: bool) -> bool {
        let mut viewers = self.0.lock().unwrap();
        viewers.iter_mut().for_each(|viewer| viewer.judge(now, caught_up));
        if viewers.iter().any(|viewer| viewer.looks() && !viewer.is_apart() && !viewer.is_clogged(now)) {
            for viewer in viewers.iter_mut().filter(|viewer| viewer.looks() && !viewer.is_apart()) {
                if viewer.is_strained(now) && viewer.affords(now) < bitrate {
                    viewer.weak = Some(now);
                }
            }
        }
        let some = |apart| viewers.iter().any(|viewer| viewer.looks() && viewer.is_apart() == apart);
        let split = some(true) && some(false);
        if !split {
            viewers.iter_mut().for_each(|viewer| viewer.weak = None);
        }
        split
    }

    fn crowd(&self, now: Instant, small: bool, split: bool) -> Crowd {
        let mut crowd = Crowd::default();
        let viewers = self.0.lock().unwrap();
        for viewer in viewers.iter().filter(|viewer| viewer.looks() && (split && viewer.is_apart()) == small) {
            let (clogged, is_new) = (viewer.is_clogged(now), viewer.is_new_to(small));
            let starts = is_new && viewer.waiting.is_empty();
            crowd.looks = true;
            crowd.ready |= starts || !is_new && !clogged;
            crowd.whole |= starts;
            crowd.relayed |= viewer.road.relayed.load(Relaxed);
            if let Some((since, _)) = viewer.waiting.front().filter(|_| viewer.is_strained(now)) {
                let affords = viewer.affords(now);
                if crowd.strain.is_none_or(|strain| affords < strain.affords) {
                    crowd.strain = Some(Strain { affords, since: *since });
                }
            }
        }
        crowd
    }

    fn show(&self, now: Instant, frame: &Bytes, whole: bool, small: bool, split: bool) {
        let mut viewers = self.0.lock().unwrap();
        for viewer in viewers.iter_mut().filter(|viewer| viewer.looks() && (split && viewer.is_apart()) == small) {
            viewer.behind |= viewer.small != small || viewer.is_clogged(now);
            viewer.small = small;
            if (whole || !viewer.behind) && !viewer.is_clogged(now) {
                viewer.behind = false;
                viewer.waiting.push_back((now, frame.len()));
                viewer.frames.send(frame.clone()).ok();
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Preview {
    #[default]
    Off,
    Small,
    Whole,
}

struct Mirror {
    view: View,
    wanted: Arc<Mutex<Preview>>,
    drew: Box<dyn Fn() + Send>,
}

pub struct Share {
    viewers: Arc<Viewers>,
    wanted: Arc<Mutex<Option<(What, Style)>>>,
    mirrored: Arc<Mutex<Preview>>,
    stop: Arc<AtomicBool>,
}

impl Share {
    pub fn start(
        what: What,
        style: Style,
        view: View,
        drew: impl Fn() + Send + 'static,
        ended: impl FnOnce(Result<()>) + Send + 'static,
    ) -> Result<Self> {
        let share =
            Self { viewers: Arc::default(), wanted: Arc::default(), mirrored: Arc::default(), stop: Arc::default() };
        let mirror = Mirror { view, wanted: share.mirrored.clone(), drew: Box::new(drew) };
        let (viewers, wanted, stop) = (share.viewers.clone(), share.wanted.clone(), share.stop.clone());
        std::thread::Builder::new()
            .name("tincan-screen".into())
            .spawn(move || ended(record(what, style, &viewers, &wanted, &mirror, &stop)))?;
        Ok(share)
    }

    pub fn change(&self, what: What, style: Style) {
        *self.wanted.lock().unwrap() = Some((what, style));
    }

    pub fn mirror(&self, preview: Preview) {
        *self.mirrored.lock().unwrap() = preview;
    }

    pub fn show_to(&self, people: &[(EndpointId, Connection, Arc<Road>)]) {
        let mut viewers = self.viewers.0.lock().unwrap();
        viewers.retain(|viewer| people.iter().any(|(id, ..)| *id == viewer.id));
        for (id, conn, road) in people {
            if viewers.iter().all(|viewer| viewer.id != *id) {
                let (frames, outgoing) = mpsc::unbounded_channel();
                tokio::spawn(send(conn.clone(), outgoing));
                road.looks.store(true, Relaxed);
                road.hears.store(true, Relaxed);
                viewers.push(Viewer::new(*id, frames, road.clone(), Instant::now()));
            }
        }
    }

    pub fn seen_by(&self, id: EndpointId) {
        if let Some(viewer) = self.viewers.0.lock().unwrap().iter_mut().find(|viewer| viewer.id == id) {
            viewer.see(Instant::now());
        }
    }
}

impl Drop for Share {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
    }
}

async fn send(conn: Connection, mut frames: mpsc::UnboundedReceiver<Bytes>) {
    let sent: Result<()> = async {
        let mut stream = conn.open_uni().await?;
        stream.set_priority(1)?;
        stream.write_all(&[SCREEN, 0, 0, 0, 0, 0, 0, 0, 0]).await?;
        while let Some(frame) = frames.recv().await {
            stream.write_all(&(frame.len() as u32).to_be_bytes()).await?;
            stream.write_all(&frame).await?;
        }
        Ok(stream.finish()?)
    }
    .await;
    if let Err(error) = sent {
        log::info!("a screen was not sent: {error:#}");
    }
}

struct Film {
    style: Style,
    at: usize,
    changed: Instant,
    strained: Instant,
    patience: Duration,
    climbed: bool,
    slow: u32,
    fresh: bool,
}

impl Film {
    fn new(style: Style, now: Instant) -> Self {
        Self {
            style,
            at: BEGINS_AT,
            changed: now,
            strained: now,
            patience: FASTER_AFTER,
            climbed: false,
            slow: 0,
            fresh: true,
        }
    }

    fn rung(&self) -> Rung {
        let rung = ladder(self.style.smooth)[self.at];
        Rung { pace: rung.pace.min(self.style.pace), ..rung }
    }

    fn pause(&self) -> Duration {
        Duration::from_secs(1) / self.rung().pace
    }

    fn took(&mut self, spent: Duration) {
        self.slow = if spent > self.pause() { self.slow + 1 } else { self.slow.saturating_sub(1) };
    }

    fn lowered(&self, now: Instant, strain: Option<Strain>, late: bool) -> usize {
        if now.saturating_duration_since(self.changed) <= SLOWER_AFTER {
            return self.at;
        }
        let lasts = late || strain.is_some_and(|strain| strain.since >= self.changed + SETTLES_IN);
        let fits = strain.map_or(0, |strain| {
            let fits = ladder(self.style.smooth).iter().position(|rung| rung.bitrate <= strain.affords);
            fits.unwrap_or(LAST)
        });
        fits.clamp(self.at + usize::from(lasts), self.at + MOST_STEPS).min(LAST)
    }

    fn adapt(&mut self, now: Instant, strain: Option<Strain>, relayed: bool) -> bool {
        let late = self.slow > self.rung().pace;
        if strain.is_some() {
            self.strained = now;
        }
        let calm = now.saturating_duration_since(self.changed.max(self.strained));
        let at = match late || strain.is_some() {
            true => self.lowered(now, strain, late),
            false if calm > self.patience => self.at.saturating_sub(1),
            false => self.at,
        };
        let at = at.max(if relayed { THROUGH_A_RELAY } else { 0 });
        if at == self.at {
            return false;
        }
        let climbs = at < self.at;
        if self.climbed {
            let patience = if climbs { self.patience / 2 } else { self.patience * 2 };
            self.patience = patience.clamp(FASTER_AFTER, FASTER_AT_LAST);
        }
        (self.at, self.changed, self.climbed, self.slow, self.fresh) = (at, now, climbs, 0, true);
        true
    }
}

fn ladder(smooth: bool) -> &'static [Rung] {
    if smooth { &SMOOTH } else { &SHARP }
}

fn encoder(smooth: bool, rung: Rung) -> Result<Encoder> {
    let usage = if smooth { UsageType::CameraVideoRealTime } else { UsageType::ScreenContentRealTime };
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(MOST_THREADS);
    let config = EncoderConfig::new()
        .usage_type(usage)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(rung.bitrate))
        .max_frame_rate(FrameRate::from_hz(rung.pace as f32))
        .intra_frame_period(IntraFramePeriod::auto())
        .num_threads(threads as u16)
        .max_slice_len(SLICE)
        .skip_frames(false);
    Ok(Encoder::with_api_config(OpenH264API::from_source(), config)?)
}

#[cfg(any(windows, target_os = "macos"))]
fn recorder(monitor: &Monitor) -> Result<(VideoRecorder, FrameReceiver)> {
    let options = xcap::VideoRecorderOptions::default().fps(FASTEST).channel_capacity(1);
    Ok(monitor.video_recorder_with_options(options)?)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn recorder(monitor: &Monitor) -> Result<(VideoRecorder, FrameReceiver)> {
    Ok(monitor.video_recorder()?)
}

pub(crate) enum Feed {
    Screen(VideoRecorder, FrameReceiver),
    Window(Window, Vec<u8>),
}

impl Feed {
    pub(crate) fn open(what: What) -> Result<Self> {
        match what {
            What::Screen(id) => {
                let monitors = Monitor::all().context("The screen cannot be seen.")?;
                let chosen = monitors.iter().find(|monitor| monitor.id().is_ok_and(|other| other == id));
                let (recorder, frames) = recorder(chosen.context("That screen is not there any more.")?)?;
                recorder.start()?;
                Ok(Self::Screen(recorder, frames))
            }
            What::Window(id) | What::Game(id) => {
                let chosen = Window::all()?.into_iter().find(|window| window.id().is_ok_and(|other| other == id));
                Ok(Self::Window(chosen.context("That window is closed.")?, Vec::new()))
            }
        }
    }

    pub(crate) fn next(&mut self) -> Result<Option<(Vec<u8>, usize, usize)>> {
        match self {
            Self::Screen(_, frames) => match frames.recv_timeout(QUIET) {
                Ok(frame) => Ok(Some((frame.raw, frame.width as usize, frame.height as usize))),
                Err(RecvTimeoutError::Timeout) => Ok(None),
                Err(RecvTimeoutError::Disconnected) => bail!("The system stopped it."),
            },
            Self::Window(window, last) => {
                let seen = if window.is_minimized().unwrap_or(false) { None } else { window.capture_image().ok() };
                let Some(image) = seen.filter(|image| image.width() >= 16 && image.height() >= 16) else {
                    let id = window.id()?;
                    let there = Window::all()?.iter().any(|window| window.id().is_ok_and(|other| other == id));
                    ensure!(there, "That window is closed.");
                    std::thread::sleep(QUIET);
                    return Ok(None);
                };
                let (width, height) = (image.width() as usize, image.height() as usize);
                if image.as_raw() == last {
                    return Ok(None);
                }
                last.clone_from(image.as_raw());
                Ok(Some((image.into_raw(), width, height)))
            }
        }
    }
}

impl Drop for Feed {
    fn drop(&mut self) {
        if let Self::Screen(recorder, _) = self {
            recorder.stop().ok();
        }
    }
}

pub(crate) trait Studio {
    fn look(&mut self) -> Result<bool>;
    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>>;
    fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>>;
    fn add_small(&mut self, rung: Option<Rung>) -> Result<()>;
    fn tune(&mut self, smooth: bool, rung: Rung) -> Result<()>;
    fn glimpse(&mut self, widest: usize) -> Result<Option<Picture>>;
    fn can_fail(&self) -> bool;
}

struct Sheet {
    encoder: Encoder,
    widest: usize,
    picture: Option<YUVBuffer>,
    fresh: bool,
}

impl Sheet {
    fn new(smooth: bool, rung: Rung) -> Result<Self> {
        Ok(Self { encoder: encoder(smooth, rung)?, widest: rung.widest, picture: None, fresh: true })
    }

    fn draw(&mut self, pixels: &[u8], size: (usize, usize)) {
        let pixels = RgbaSliceU8::new(pixels, size);
        match self.picture.as_mut().filter(|picture| picture.dimensions() == size) {
            Some(picture) => picture.read_rgba8(pixels),
            None => {
                self.picture = Some(YUVBuffer::from_rgba8_source(pixels));
                self.fresh = true;
            }
        }
    }

    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        let Some(picture) = &self.picture else { return Ok(None) };
        let whole = std::mem::take(&mut self.fresh) || whole;
        let printed = print(&mut self.encoder, picture, whole)?;
        Ok((!printed.is_empty()).then_some((printed, whole)))
    }
}

struct Plain {
    feed: Feed,
    smooth: bool,
    sheet: Sheet,
    small: Option<Sheet>,
    resizer: Resizer,
    seen: Option<(Vec<u8>, usize, usize)>,
    drawn: Option<(Vec<u8>, (usize, usize))>,
}

impl Plain {
    fn open(what: What, smooth: bool, rung: Rung) -> Result<Self> {
        let (feed, sheet) = (Feed::open(what)?, Sheet::new(smooth, rung)?);
        Ok(Self { feed, smooth, sheet, small: None, resizer: Resizer::new(), seen: None, drawn: None })
    }

    fn draw(&mut self) -> Result<()> {
        let Some((pixels, width, height)) = self.seen.take() else { return Ok(()) };
        let (pixels, size) = fit(&mut self.resizer, pixels, width, height, self.sheet.widest)?;
        self.sheet.draw(&pixels, size);
        self.drawn = Some((pixels, size));
        self.draw_small()
    }

    fn draw_small(&mut self) -> Result<()> {
        let (Some(small), Some((pixels, (width, height)))) = (&mut self.small, &self.drawn) else { return Ok(()) };
        let (pixels, size) = fit(&mut self.resizer, pixels.clone(), *width, *height, small.widest)?;
        small.draw(&pixels, size);
        Ok(())
    }
}

impl Studio for Plain {
    fn look(&mut self) -> Result<bool> {
        let seen = self.feed.next()?;
        let is_new = seen.is_some();
        self.seen = seen.or(self.seen.take());
        Ok(is_new)
    }

    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.draw()?;
        self.sheet.print(whole)
    }

    fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.draw()?;
        self.small.as_mut().context("nothing small to draw on")?.print(whole)
    }

    fn add_small(&mut self, rung: Option<Rung>) -> Result<()> {
        self.small = rung.map(|rung| Sheet::new(self.smooth, rung)).transpose()?;
        self.draw_small()
    }

    fn tune(&mut self, smooth: bool, rung: Rung) -> Result<()> {
        self.smooth = smooth;
        self.sheet.encoder = encoder(smooth, rung)?;
        self.sheet.widest = rung.widest;
        Ok(())
    }

    fn glimpse(&mut self, widest: usize) -> Result<Option<Picture>> {
        let (pixels, width, height) = match (&self.seen, &self.drawn) {
            (Some((pixels, width, height)), _) | (None, Some((pixels, (width, height)))) => (pixels, *width, *height),
            (None, None) => return Ok(None),
        };
        miniature(&mut self.resizer, pixels.clone(), width, height, widest).map(Some)
    }

    fn can_fail(&self) -> bool {
        false
    }
}

fn print(encoder: &mut Encoder, picture: &YUVBuffer, whole: bool) -> Result<Bytes> {
    if whole {
        encoder.force_intra_frame();
    }
    Ok(encoder.encode(picture)?.to_vec().into())
}

fn studio(what: What, smooth: bool, rung: Rung) -> Result<Box<dyn Studio>> {
    #[cfg(windows)]
    match crate::graphics::Card::open(what, rung) {
        Ok(card) => return Ok(Box::new(card)),
        Err(error) => log::warn!("the graphics card does not record: {error:#}"),
    }
    #[cfg(target_os = "linux")]
    match crate::vaapi::ready() {
        Ok(card) => return Ok(Box::new(card(what, rung)?)),
        Err(error) => log::info!("the graphics card does not record: {error:#}"),
    }
    Ok(Box::new(Plain::open(what, smooth, rung)?))
}

struct Recording<'a> {
    what: What,
    film: Film,
    small: Film,
    small_due: Instant,
    studio: Box<dyn Studio>,
    viewers: &'a Viewers,
    mirror: &'a Mirror,
    mirrored: Instant,
    preview: Preview,
    stale: bool,
    still: usize,
    split: bool,
    can_split: bool,
}

impl<'a> Recording<'a> {
    fn new(
        what: What,
        style: Style,
        studio: Box<dyn Studio>,
        viewers: &'a Viewers,
        mirror: &'a Mirror,
        now: Instant,
    ) -> Self {
        Self {
            what,
            film: Film::new(style, now),
            small: Film::new(style, now),
            small_due: now,
            studio,
            viewers,
            mirror,
            mirrored: now,
            preview: Preview::Off,
            stale: false,
            still: 0,
            split: false,
            can_split: true,
        }
    }

    fn next(&mut self) -> Result<()> {
        let is_new = self.studio.look()?;
        self.stale |= is_new;
        self.show(is_new, Instant::now())?;
        self.reflect();
        Ok(())
    }

    fn show(&mut self, is_new: bool, now: Instant) -> Result<()> {
        if is_new {
            self.still = 0;
        }
        let bitrate = if self.film.at == LAST { 0 } else { self.film.rung().bitrate };
        let caught_up = self.split && self.small.at <= self.film.at;
        let split = self.viewers.divide(now, bitrate, caught_up) && self.can_split;
        let [all, few] = [false, true].map(|small| self.viewers.crowd(now, small, split));
        let is_due = self.still < SETTLING || all.whole || few.whole;
        if !(all.looks || few.looks) || !is_due && split == self.split {
            return Ok(());
        }
        if self.film.adapt(now, all.strain, all.relayed) {
            let Rung { widest, bitrate, pace } = self.film.rung();
            let affords = all.strain.map(|strain| strain.affords);
            log::info!(
                "the screen goes at {widest} wide, {bitrate} bit/s, {pace} a second; the line affords {affords:?}"
            );
            self.studio.tune(self.film.style.smooth, self.film.rung())?;
        }
        if !self.fit_small(now, split, &few) {
            return Ok(());
        }
        self.still += 1;
        self.print(now, &all, &few)
    }

    fn fit_small(&mut self, now: Instant, split: bool, few: &Crowd) -> bool {
        let divided = std::mem::replace(&mut self.split, split) != split;
        if divided && split {
            (self.small.at, self.small.fresh) = ((self.film.at + 1).min(LAST), true);
        }
        let changed = split && self.small.adapt(now, few.strain, few.relayed);
        if !divided && !changed {
            return true;
        }
        let added = self.studio.add_small(split.then(|| self.small.rung()));
        if let Err(error) = &added {
            log::warn!("everyone gets the same picture: {error:#}");
            (self.split, self.can_split) = (false, false);
        }
        added.is_ok()
    }

    fn print(&mut self, now: Instant, all: &Crowd, few: &Crowd) -> Result<()> {
        if all.ready {
            let began = Instant::now();
            if let Some((printed, whole)) = self.studio.print(all.whole || self.film.fresh)? {
                self.film.fresh &= !whole;
                self.film.took(began.elapsed());
                self.viewers.show(now, &printed, whole, false, self.split);
            }
        }
        if few.ready && (few.whole || now >= self.small_due) {
            self.small_due = now + self.small.pause() * 3 / 4;
            if let Some((printed, whole)) = self.studio.print_small(few.whole || self.small.fresh)? {
                self.small.fresh &= !whole;
                self.viewers.show(now, &printed, whole, true, self.split);
            }
        }
        if [all, few].iter().any(|crowd| crowd.looks && !crowd.ready) {
            self.still = 0;
        }
        Ok(())
    }

    fn reflect(&mut self) {
        let wanted = *self.mirror.wanted.lock().unwrap();
        self.stale |= std::mem::replace(&mut self.preview, wanted) != wanted;
        let (widest, pause) = match wanted {
            Preview::Off => return,
            Preview::Small => (SMALL, MIRRORED),
            Preview::Whole => (WHOLE, MIRRORED_WHOLE),
        };
        if !self.stale || self.mirrored.elapsed() < pause || !self.mirror.view.is_watched() {
            return;
        }
        (self.stale, self.mirrored) = (false, Instant::now());
        match self.studio.glimpse(widest) {
            Ok(Some(picture)) => {
                if self.mirror.view.put(picture) {
                    (self.mirror.drew)();
                }
            }
            Ok(None) => {}
            Err(error) => log::info!("your own screen is not shown: {error:#}"),
        }
    }

    fn use_studio(&mut self, studio: Box<dyn Studio>) {
        self.studio = studio;
        (self.film.fresh, self.split, self.can_split) = (true, false, true);
    }

    fn change(&mut self, what: What, style: Style) -> Result<()> {
        if style.smooth != self.film.style.smooth {
            (self.film, self.small) = (Film::new(style, Instant::now()), Film::new(style, Instant::now()));
        }
        (self.film.style, self.small.style) = (style, style);
        self.what = what;
        self.use_studio(studio(what, style.smooth, self.film.rung())?);
        Ok(())
    }
}

fn record(
    what: What,
    style: Style,
    viewers: &Viewers,
    wanted: &Mutex<Option<(What, Style)>>,
    mirror: &Mirror,
    stop: &AtomicBool,
) -> Result<()> {
    let now = Instant::now();
    let studio = studio(what, style.smooth, Film::new(style, now).rung())?;
    let mut recording = Recording::new(what, style, studio, viewers, mirror, now);
    let mut due = Instant::now();
    while !stop.load(Relaxed) {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        due = Instant::now() + recording.film.pause();
        let change = wanted.lock().unwrap().take();
        if let Some((what, style)) = change {
            recording.change(what, style)?;
        }
        match recording.next() {
            Err(error) if recording.studio.can_fail() => {
                log::warn!("the graphics card stopped recording: {error:#}");
                let (smooth, rung) = (recording.film.style.smooth, recording.film.rung());
                recording.use_studio(Box::new(Plain::open(recording.what, smooth, rung)?));
            }
            went => went?,
        }
    }
    Ok(())
}

pub(crate) fn fitted(width: usize, height: usize, widest: usize) -> (f64, (usize, usize)) {
    let share = (widest as f64 / width.max(height) as f64).min(1.);
    let even = |side: usize| ((side as f64 * share).round() as usize & !1).max(2);
    (share, (even(width), even(height)))
}

fn fit(
    resizer: &mut Resizer,
    mut pixels: Vec<u8>,
    width: usize,
    height: usize,
    widest: usize,
) -> Result<(Vec<u8>, (usize, usize))> {
    ensure!(width >= 16 && height >= 16 && pixels.len() == width * height * 4, "The screen sent a broken picture.");
    let (share, (across, down)) = fitted(width, height, widest);
    if across == width {
        pixels.truncate(across * down * 4);
        return Ok((pixels, (across, down)));
    }
    let from = Image::from_vec_u8(width as u32, height as u32, pixels, PixelType::U8x4)?;
    let mut fitted = Image::new(across as u32, down as u32, PixelType::U8x4);
    let filter = ResizeAlg::Convolution(FilterType::Bilinear);
    let (wide, tall) = (across as f64 / share, down as f64 / share);
    let options = ResizeOptions::new().resize_alg(filter).use_alpha(false).crop(
        0.,
        0.,
        wide.min(width as f64),
        tall.min(height as f64),
    );
    resizer.resize(&from, &mut fitted, &options)?;
    Ok((fitted.into_vec(), (across, down)))
}

pub async fn watch(mut stream: RecvStream, view: View, drew: impl Fn(bool) + Send + 'static) -> Result<()> {
    let (frames, mut arrived) = mpsc::channel::<Vec<u8>>(1);
    std::thread::Builder::new().name("tincan-watch".into()).spawn(move || {
        let watched = Reader::new().and_then(|mut reader| {
            while let Some(frame) = arrived.blocking_recv() {
                let picture = reader.read(frame, view.is_watched())?;
                drew(picture.is_some_and(|picture| view.put(picture)));
            }
            Ok(())
        });
        if let Err(error) = watched {
            log::info!("a screen cannot be shown: {error:#}");
        }
    })?;
    loop {
        let mut length = [0; 4];
        if stream.read_exact(&mut length).await.is_err() {
            return Ok(());
        }
        let length = u32::from_be_bytes(length) as usize;
        ensure!(length <= LARGEST, "a picture is too large");
        let mut frame = vec![0; length];
        stream.read_exact(&mut frame).await?;
        if frames.send(frame).await.is_err() {
            return Ok(());
        }
    }
}

pub(crate) enum Reader {
    Plain(Decoder),
    #[cfg(windows)]
    Card(crate::graphics::Reader, Option<Vec<Vec<u8>>>),
}

impl Reader {
    pub(crate) fn new() -> Result<Self> {
        #[cfg(windows)]
        match crate::graphics::Reader::new() {
            Ok(card) => return Ok(Self::Card(card, Some(Vec::new()))),
            Err(error) => log::info!("screens are shown without the graphics card: {error:#}"),
        }
        Ok(Self::Plain(Decoder::new()?))
    }

    pub(crate) fn read(&mut self, frame: Vec<u8>, wanted: bool) -> Result<Option<Picture>> {
        match self {
            Self::Plain(decoder) => decode(decoder, &frame, wanted),
            #[cfg(windows)]
            Self::Card(card, unproven) => {
                let read = card.read(&frame, wanted || unproven.is_some());
                let Some(frames) = unproven else { return read };
                frames.push(frame);
                match read {
                    Ok(Some(picture)) => {
                        *unproven = None;
                        return Ok(Some(picture));
                    }
                    Ok(None) if frames.len() < PROOF => return Ok(None),
                    Ok(None) => log::info!("the graphics card shows nothing"),
                    Err(error) => log::info!("the graphics card cannot show this: {error:#}"),
                }
                let (mut decoder, mut last) = (Decoder::new()?, None);
                for frame in frames {
                    last = decode(&mut decoder, frame, true)?.or(last);
                }
                *self = Self::Plain(decoder);
                Ok(last)
            }
        }
    }
}

pub(crate) fn decode(decoder: &mut Decoder, frame: &[u8], wanted: bool) -> Result<Option<Picture>> {
    let Some(decoded) = decoder.decode(frame)?.filter(|_| wanted) else { return Ok(None) };
    let (width, height) = decoded.dimensions();
    let mut bgra = vec![0; width * height * 4];
    decoded.write_rgba8(&mut bgra);
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Ok(Some(Picture { width: width as u32, height: height as u32, bgra }))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stripes(width: usize, height: usize) -> Vec<u8> {
        let pixel = |n: usize| if n % width < width / 2 { [220, 40, 30, 255] } else { [20, 60, 200, 255] };
        (0..width * height).flat_map(pixel).collect()
    }

    #[test]
    fn a_picture_keeps_its_colours() {
        let (pixels, size) = fit(&mut Resizer::new(), stripes(1281, 721), 1281, 721, 2560).unwrap();
        assert_eq!(size, (1280, 720));
        let picture = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(&pixels, size));
        for smooth in [false, true] {
            let mut press = encoder(smooth, ladder(smooth)[BEGINS_AT]).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let mut shown = None;
            for n in 0..10 {
                shown = decode(&mut decoder, &print(&mut press, &picture, n == 0).unwrap(), true).unwrap().or(shown);
            }
            let shown = shown.unwrap();
            assert_eq!((shown.width, shown.height), (1280, 720));
            let near = |at: usize, wanted: [u8; 3]| {
                shown.bgra[at * 4..at * 4 + 3].iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 12)
            };
            assert!(near(1280 * 300 + 200, [30, 40, 220]) && near(1280 * 300 + 1100, [200, 60, 20]));
        }
    }

    #[test]
    fn a_screen_nobody_looks_at_is_only_glimpsed() {
        let (view, picture) = (View::default(), || Picture { width: 1, height: 1, bgra: vec![0; 4] });
        assert!(view.is_watched() && view.put(picture()) && view.is_watched());
        std::thread::sleep(UNSEEN);
        assert!(!view.is_watched());
        std::thread::sleep(GLIMPSE);
        assert!(view.is_watched() && !view.put(picture()) && !view.is_watched());
        assert!(view.take().is_some() && view.is_watched());
    }

    #[test]
    fn a_moving_picture_is_quick_enough() {
        for (smooth, width, height) in [(false, 2560, 1440), (true, 1920, 1080)] {
            let mut press = encoder(smooth, ladder(smooth)[BEGINS_AT]).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let wide = stripes(width * 2, height);
            let (mut encoding, mut decoding, mut size) = (Duration::ZERO, Duration::ZERO, 0);
            for n in 0..30 {
                let row = |y: usize| &wide[(y * width * 2 + n * 16) * 4..][..width * 4];
                let pixels: Vec<u8> = (0..height).flat_map(row).copied().collect();
                let began = Instant::now();
                let picture = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(&pixels, (width, height)));
                let frame = print(&mut press, &picture, n == 0).unwrap();
                encoding += began.elapsed();
                let began = Instant::now();
                decode(&mut decoder, &frame, true).unwrap();
                decoding += began.elapsed();
                size += frame.len();
            }
            println!("{width}x{height}: {:?} in, {:?} out, {} bytes", encoding / 30, decoding / 30, size / 30);
        }
    }

    #[test]
    fn a_picture_full_of_noise_arrives() {
        let (width, height) = (2560, 1440);
        let mut seed = 1_u32;
        for smooth in [false, true] {
            let mut press = encoder(smooth, ladder(smooth)[BEGINS_AT]).unwrap();
            let mut decoder = Decoder::new().unwrap();
            for n in 0..4 {
                let grain = || {
                    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                    (seed >> 24) as u8
                };
                let pixels: Vec<u8> = std::iter::repeat_with(grain).take(width * height * 4).collect();
                let picture = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(&pixels, (width, height)));
                let frame = print(&mut press, &picture, n == 0).unwrap();
                assert!(frame.len() <= LARGEST);
                let shown = decode(&mut decoder, &frame, true).unwrap().unwrap();
                assert_eq!((shown.width, shown.height), (2560, 1440));
            }
        }
    }

    #[test]
    fn a_large_screen_is_made_smaller() {
        for (width, height, fitted) in
            [(3840, 2160, (2560, 1440)), (3440, 1440, (2560, 1072)), (1366, 768, (1366, 768))]
        {
            let (pixels, size) = fit(&mut Resizer::new(), stripes(width, height), width, height, 2560).unwrap();
            assert_eq!((size, pixels.len()), (fitted, fitted.0 * fitted.1 * 4));
            assert_eq!(pixels[..4], [220, 40, 30, 255]);
        }
    }

    #[test]
    fn a_closed_or_forgotten_screen_asks_for_no_pictures() {
        let (view, picture) = (View::default(), || Picture { width: 1, height: 1, bgra: vec![0; 4] });
        assert!(view.wants_picture() && view.put(picture()) && view.wants_picture());
        let long_ago = Instant::now().checked_sub(LEFT_ALONE).unwrap();
        view.0.lock().unwrap().waiting.as_mut().unwrap().since = long_ago;
        assert!(!view.wants_picture() && !view.is_closed());
        assert!(view.take().is_some() && view.wants_picture());
        view.close(true);
        assert!(view.is_closed() && !view.wants_picture() && !view.is_watched());
        assert!(!view.put(picture()) && view.take().is_none());
        view.close(false);
        assert!(view.wants_picture() && view.put(picture()));
    }

    #[test]
    fn a_film_falls_to_what_fits_and_is_patient_after() {
        let mut now = Instant::now();
        let mut film = Film::new(Style::new(false, None), now);
        let strain = |affords, since| Some(Strain { affords, since });
        assert!(!film.adapt(now, strain(600_000, now), false));
        now += SLOWER_AFTER * 2;
        assert!(!film.adapt(now, strain(3_000_000, film.changed), false));
        assert!(film.adapt(now, strain(600_000, film.changed), false) && film.at == 6 && film.fresh);
        now += FASTER_AFTER * 2;
        assert!(film.adapt(now, None, false) && film.at == 5);
        now += SETTLES_IN * 2;
        assert!(film.adapt(now, strain(3_000_000, now), false) && film.at == 6);
        assert_eq!(film.patience, FASTER_AFTER * 2);
        now += FASTER_AFTER;
        assert!(!film.adapt(now, None, false));
        (0..40).for_each(|_| film.took(Duration::from_millis(80)));
        assert!(film.adapt(now, None, false) && film.at == 7 && film.slow == 0);
        film.at = 0;
        assert!(film.adapt(now, None, true) && film.at == THROUGH_A_RELAY);
        now += FASTER_AT_LAST * 2;
        assert!(!film.adapt(now, None, true));
        assert!(film.adapt(now, None, false) && film.at == THROUGH_A_RELAY - 1);
    }

    #[test]
    fn a_chosen_pace_is_kept_unless_the_line_is_weak() {
        let pace = |smooth, pace, at| {
            let mut film = Film::new(Style::new(smooth, pace), Instant::now());
            film.at = at;
            film.rung().pace
        };
        assert_eq!([pace(false, None, 0), pace(true, None, 0)], [30, 60]);
        assert_eq!([pace(false, Some(60), 0), pace(true, Some(15), 0)], [60, 15]);
        assert_eq!([pace(false, Some(60), LAST), pace(true, Some(60), LAST)], [15, 15]);
    }

    #[derive(Default)]
    struct Made {
        all: Option<Rung>,
        few: Option<Rung>,
        whole: usize,
    }

    struct Pretend(Arc<Mutex<Made>>);

    impl Pretend {
        fn frame(&self, rung: Option<Rung>, whole: bool) -> Result<Option<(Bytes, bool)>> {
            let rung = rung.context("there is nothing to print")?;
            self.0.lock().unwrap().whole += usize::from(whole);
            let bytes = (rung.bitrate / rung.pace / 8) as usize * if whole { 4 } else { 1 };
            Ok(Some((vec![0; bytes].into(), whole)))
        }
    }

    impl Studio for Pretend {
        fn look(&mut self) -> Result<bool> {
            Ok(true)
        }

        fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
            let rung = self.0.lock().unwrap().all;
            self.frame(rung, whole)
        }

        fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
            let rung = self.0.lock().unwrap().few;
            self.frame(rung, whole)
        }

        fn add_small(&mut self, rung: Option<Rung>) -> Result<()> {
            self.0.lock().unwrap().few = rung;
            Ok(())
        }

        fn tune(&mut self, _: bool, rung: Rung) -> Result<()> {
            self.0.lock().unwrap().all = Some(rung);
            Ok(())
        }

        fn glimpse(&mut self, _: usize) -> Result<Option<Picture>> {
            Ok(None)
        }

        fn can_fail(&self) -> bool {
            false
        }
    }

    struct Line {
        carries: u32,
        frames: mpsc::UnboundedReceiver<Bytes>,
        road: Arc<Road>,
        free: Instant,
        arrives: VecDeque<Instant>,
        got: usize,
        longest: Duration,
    }

    struct Show {
        viewers: Viewers,
        lines: Vec<Line>,
        made: Arc<Mutex<Made>>,
        now: Instant,
    }

    const TRIP: Duration = Duration::from_millis(40);

    impl Show {
        fn new(carries: &[u32]) -> Self {
            let (now, mut viewers, mut lines) = (Instant::now(), Vec::new(), Vec::new());
            for carries in carries {
                let (outgoing, frames) = mpsc::unbounded_channel();
                let road = Arc::new(Road::new(true));
                road.delay.store(TRIP.as_millis() as u32, Relaxed);
                viewers.push(Viewer::new(iroh::SecretKey::generate().public(), outgoing, road.clone(), now));
                let (arrives, longest) = (VecDeque::new(), Duration::ZERO);
                lines.push(Line { carries: *carries, frames, road, free: now, arrives, got: 0, longest });
            }
            let made = Made { all: Some(ladder(false)[BEGINS_AT]), ..Made::default() };
            Self { viewers: Viewers(Mutex::new(viewers)), lines, made: Arc::new(Mutex::new(made)), now }
        }

        fn run(&mut self, parts: &[Duration], mut between: impl FnMut(usize, &mut Self)) {
            let mirror = Mirror { view: View::default(), wanted: Arc::default(), drew: Box::new(|| {}) };
            let studio = Box::new(Pretend(self.made.clone()));
            let viewers = std::mem::take(&mut self.viewers);
            let mut recording =
                Recording::new(What::Screen(0), Style::new(false, None), studio, &viewers, &mirror, self.now);
            for (part, lasts) in parts.iter().enumerate() {
                let ends = self.now + *lasts;
                while self.now < ends {
                    for (n, line) in self.lines.iter_mut().enumerate() {
                        while let Some(seen) = line.arrives.pop_front_if(|seen| *seen <= self.now) {
                            viewers.0.lock().unwrap()[n].see(seen);
                        }
                    }
                    recording.show(true, self.now).unwrap();
                    for line in &mut self.lines {
                        while let Ok(frame) = line.frames.try_recv() {
                            let takes = Duration::from_secs_f64(frame.len() as f64 * 8. / f64::from(line.carries));
                            line.free = line.free.max(self.now) + takes;
                            line.arrives.push_back(line.free + TRIP);
                            line.longest = line.longest.max(line.free - self.now);
                            line.got += frame.len();
                        }
                    }
                    self.now += recording.film.pause();
                }
                between(part, self);
            }
        }

        fn all(&self) -> u32 {
            self.made.lock().unwrap().all.unwrap().bitrate
        }

        fn few(&self) -> Option<u32> {
            self.made.lock().unwrap().few.map(|rung| rung.bitrate)
        }
    }

    #[test]
    fn a_stream_falls_to_what_the_line_carries_and_climbs_back() {
        let mut show = Show::new(&[400_000]);
        show.run(&[Duration::from_secs(4), Duration::from_secs(60), Duration::from_secs(200)], |part, show| {
            let bitrate = show.all();
            match part {
                0 => {
                    assert!(bitrate <= 250_000, "{bitrate} on a line of 400 kbit/s");
                    assert!(show.lines[0].road.crowded.load(Relaxed));
                    show.lines[0].longest = Duration::ZERO;
                }
                1 => {
                    let longest = show.lines[0].longest;
                    assert!(longest < Duration::from_secs(1), "{longest:?} were waiting");
                    show.lines[0].carries = 100_000_000;
                }
                _ => {
                    assert!(bitrate >= 2_000_000, "{bitrate} on a good line");
                    assert!(!show.lines[0].road.crowded.load(Relaxed));
                }
            }
        });
    }

    #[test]
    fn one_hiccup_of_a_good_line_changes_nothing() {
        let mut show = Show::new(&[100_000_000]);
        show.run(&[Duration::from_secs(1), Duration::from_secs(2)], |part, show| {
            assert_eq!(show.all(), ladder(false)[BEGINS_AT].bitrate);
            if part == 0 {
                show.lines[0].free = show.now + Duration::from_millis(400);
            } else {
                assert!(show.lines[0].longest >= Duration::from_millis(400));
            }
        });
    }

    #[test]
    fn a_weak_viewer_gets_their_own_smaller_picture() {
        let mut show = Show::new(&[100_000_000, 400_000]);
        show.run(&[Duration::from_secs(30), Duration::from_secs(120)], |part, show| {
            let (all, few) = (show.all(), show.few());
            if part == 0 {
                assert!(all >= 4_000_000, "everyone else gets {all}");
                assert!(few.is_some_and(|few| few <= 500_000), "the weak one gets {few:?}");
                show.lines[1].carries = 100_000_000;
            } else {
                assert!(all == 20_000_000 && few.is_none(), "{all} and {few:?}");
            }
        });
    }

    #[test]
    fn who_does_not_look_is_sent_nothing_until_they_do() {
        let mut show = Show::new(&[100_000_000]);
        show.run(&[Duration::from_secs(1); 3], |part, show| {
            let got = std::mem::take(&mut show.lines[0].got);
            let whole = std::mem::take(&mut show.made.lock().unwrap().whole);
            assert_eq!((got > 0, whole), (part != 1, usize::from(part != 1)));
            show.lines[0].road.looks.store(part == 1, Relaxed);
        });
    }

    #[test]
    fn only_who_is_behind_a_relay_gets_the_small_picture() {
        let mut show = Show::new(&[100_000_000; 2]);
        show.lines[1].road.relayed.store(true, Relaxed);
        let part = Duration::from_secs(20);
        show.run(&[part, part * 10], |part, show| {
            if part == 0 {
                assert!(show.all() > 4_000_000 && show.few() == Some(ladder(false)[THROUGH_A_RELAY].bitrate));
                show.lines[1].road.relayed.store(false, Relaxed);
            } else {
                assert!(show.all() == 20_000_000 && show.few().is_none());
            }
        });
    }

    #[test]
    fn a_small_picture_is_the_same_picture() {
        let relay = ladder(true)[THROUGH_A_RELAY];
        let (pixels, size) = fit(&mut Resizer::new(), stripes(1920, 1080), 1920, 1080, relay.widest).unwrap();
        let mut sheet = Sheet::new(true, relay).unwrap();
        assert!(sheet.print(true).unwrap().is_none());
        sheet.draw(&pixels, size);
        let (printed, whole) = sheet.print(false).unwrap().unwrap();
        let shown = decode(&mut Decoder::new().unwrap(), &printed, true).unwrap().unwrap();
        assert!(whole && (shown.width, shown.height) == (480, 270));
        assert!(!sheet.print(false).unwrap().unwrap().1);
    }
}
