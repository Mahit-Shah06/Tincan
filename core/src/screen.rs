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
const LARGEST: usize = 8 * 1024 * 1024;
const MOST_WAITING: usize = 12;
const SLICE: u32 = 200_000;
const MOST_THREADS: usize = 4;
pub(crate) const QUIET: Duration = Duration::from_millis(250);
const SETTLING: usize = 8;
const UNSEEN: Duration = Duration::from_millis(200);
const GLIMPSE: Duration = Duration::from_secs(1);
const MIRRORED: Duration = Duration::from_millis(100);
#[cfg(windows)]
const PROOF: usize = 8;
const SLOWER_AFTER: Duration = Duration::from_secs(2);
const FASTER_AFTER: Duration = Duration::from_secs(12);
const FASTER_AT_LAST: Duration = Duration::from_secs(120);

#[derive(Clone, Copy)]
pub(crate) struct Rung {
    pub widest: usize,
    pub bitrate: u32,
}

const fn rung(widest: usize, bitrate: u32) -> Rung {
    Rung { widest, bitrate }
}

const SHARP: [Rung; 7] = [
    rung(2560, 20_000_000),
    rung(2560, 12_000_000),
    rung(1920, 8_000_000),
    rung(1600, 4_000_000),
    rung(1280, 2_000_000),
    rung(1280, 1_000_000),
    rung(960, 250_000),
];
const SMOOTH: [Rung; 7] = [
    rung(1920, 20_000_000),
    rung(1920, 12_000_000),
    rung(1280, 7_000_000),
    rung(1280, 4_000_000),
    rung(960, 2_000_000),
    rung(640, 1_000_000),
    rung(480, 250_000),
];
const THROUGH_A_RELAY: usize = SHARP.len() - 1;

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
    miniature(&mut Resizer::new(), image.into_raw(), width, height).ok().map(Arc::new)
}

fn miniature(resizer: &mut Resizer, pixels: Vec<u8>, width: usize, height: usize) -> Result<Picture> {
    let (mut bgra, (width, height)) = fit(resizer, pixels, width, height, SMALL)?;
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Ok(Picture { width: width as u32, height: height as u32, bgra })
}

#[derive(Clone, Default)]
pub struct View(Arc<Mutex<Option<Waiting>>>);

struct Waiting {
    picture: Picture,
    since: Instant,
    put: Instant,
}

impl View {
    pub fn take(&self) -> Option<Picture> {
        self.0.lock().unwrap().take().map(|waiting| waiting.picture)
    }

    fn put(&self, picture: Picture) -> bool {
        let (mut waiting, now) = (self.0.lock().unwrap(), Instant::now());
        let since = waiting.as_ref().map(|waiting| waiting.since);
        *waiting = Some(Waiting { picture, since: since.unwrap_or(now), put: now });
        since.is_none()
    }

    fn is_watched(&self) -> bool {
        let waiting = self.0.lock().unwrap();
        waiting.as_ref().is_none_or(|waiting| waiting.since.elapsed() < UNSEEN || waiting.put.elapsed() > GLIMPSE)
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
    waiting: usize,
    behind: bool,
    small: bool,
    relayed: Arc<AtomicBool>,
}

impl Viewer {
    fn wants_small(&self, split: bool) -> bool {
        split && self.relayed.load(Relaxed)
    }
}

#[derive(Default)]
struct Viewers(Mutex<Vec<Viewer>>);

impl Viewers {
    fn any(&self, relayed: bool) -> bool {
        self.0.lock().unwrap().iter().any(|viewer| viewer.relayed.load(Relaxed) == relayed)
    }

    fn need_whole(&self, small: bool, split: bool) -> bool {
        self.0.lock().unwrap().iter().any(|viewer| {
            let is_new = viewer.behind || viewer.small != small;
            viewer.wants_small(split) == small && is_new && viewer.waiting <= MOST_WAITING / 2
        })
    }

    fn show(&self, frame: &Bytes, whole: bool, small: bool, split: bool) -> bool {
        let mut fell_behind = false;
        for viewer in self.0.lock().unwrap().iter_mut().filter(|viewer| viewer.wants_small(split) == small) {
            viewer.behind |= viewer.small != small;
            viewer.small = small;
            if viewer.waiting >= MOST_WAITING {
                fell_behind |= !viewer.behind;
                viewer.behind = true;
            } else if whole || !viewer.behind {
                viewer.behind = false;
                viewer.waiting += 1;
                viewer.frames.send(frame.clone()).ok();
            }
        }
        fell_behind
    }
}

struct Mirror {
    view: View,
    wanted: Arc<AtomicBool>,
    drew: Box<dyn Fn() + Send>,
}

pub struct Share {
    viewers: Arc<Viewers>,
    wanted: Arc<Mutex<Option<(What, bool)>>>,
    mirrored: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
}

impl Share {
    pub fn start(
        what: What,
        smooth: bool,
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
            .spawn(move || ended(record(what, smooth, &viewers, &wanted, &mirror, &stop)))?;
        Ok(share)
    }

    pub fn change(&self, what: What, smooth: bool) {
        *self.wanted.lock().unwrap() = Some((what, smooth));
    }

    pub fn mirror(&self, on: bool) {
        self.mirrored.store(on, Relaxed);
    }

    pub fn show_to(&self, people: &[(EndpointId, Connection, Arc<AtomicBool>)]) {
        let mut viewers = self.viewers.0.lock().unwrap();
        viewers.retain(|viewer| people.iter().any(|(id, ..)| *id == viewer.id));
        for (id, conn, relayed) in people {
            if viewers.iter().all(|viewer| viewer.id != *id) {
                let (frames, outgoing) = mpsc::unbounded_channel();
                tokio::spawn(send(conn.clone(), outgoing));
                viewers.push(Viewer {
                    id: *id,
                    frames,
                    waiting: 0,
                    behind: true,
                    small: false,
                    relayed: relayed.clone(),
                });
            }
        }
    }

    pub fn seen_by(&self, id: EndpointId) {
        if let Some(viewer) = self.viewers.0.lock().unwrap().iter_mut().find(|viewer| viewer.id == id) {
            viewer.waiting = viewer.waiting.saturating_sub(1);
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
    smooth: bool,
    at: usize,
    changed: Instant,
    patience: Duration,
    climbed: bool,
    slow: u32,
}

impl Film {
    fn new(smooth: bool) -> Self {
        Self { smooth, at: 1, changed: Instant::now(), patience: FASTER_AFTER, climbed: false, slow: 0 }
    }

    fn rung(&self) -> Rung {
        ladder(self.smooth)[self.at]
    }

    fn took(&mut self, spent: Duration) {
        let late = spent > Duration::from_secs(1) / rate(self.smooth);
        self.slow = if late { self.slow + 1 } else { self.slow.saturating_sub(1) };
    }

    fn adapt(&mut self, fell_behind: bool, relayed: bool) -> bool {
        if relayed {
            let changes = self.at != THROUGH_A_RELAY;
            (self.at, self.changed, self.climbed, self.slow) = (THROUGH_A_RELAY, Instant::now(), false, 0);
            return changes;
        }
        let since = self.changed.elapsed();
        let struggles = fell_behind || self.slow > rate(self.smooth);
        let climbs = !struggles && since > self.patience && self.at > 0;
        if struggles && since > SLOWER_AFTER && self.at + 1 < SHARP.len() {
            if self.climbed {
                self.patience = (self.patience * 2).min(FASTER_AT_LAST);
            }
            self.at += 1;
        } else if climbs {
            self.at -= 1;
        } else {
            return false;
        }
        (self.changed, self.climbed, self.slow) = (Instant::now(), climbs, 0);
        true
    }
}

fn ladder(smooth: bool) -> &'static [Rung] {
    if smooth { &SMOOTH } else { &SHARP }
}

pub(crate) fn rate(smooth: bool) -> u32 {
    if smooth { 60 } else { 30 }
}

fn encoder(smooth: bool, rung: Rung) -> Result<Encoder> {
    let usage = if smooth { UsageType::CameraVideoRealTime } else { UsageType::ScreenContentRealTime };
    let threads = std::thread::available_parallelism().map_or(1, usize::from).min(MOST_THREADS);
    let config = EncoderConfig::new()
        .usage_type(usage)
        .rate_control_mode(RateControlMode::Bitrate)
        .bitrate(BitRate::from_bps(rung.bitrate))
        .max_frame_rate(FrameRate::from_hz(rate(smooth) as f32))
        .intra_frame_period(IntraFramePeriod::auto())
        .num_threads(threads as u16)
        .max_slice_len(SLICE)
        .skip_frames(false);
    Ok(Encoder::with_api_config(OpenH264API::from_source(), config)?)
}

#[cfg(any(windows, target_os = "macos"))]
fn recorder(monitor: &Monitor) -> Result<(VideoRecorder, FrameReceiver)> {
    let options = xcap::VideoRecorderOptions::default().fps(rate(true)).channel_capacity(1);
    Ok(monitor.video_recorder_with_options(options)?)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn recorder(monitor: &Monitor) -> Result<(VideoRecorder, FrameReceiver)> {
    Ok(monitor.video_recorder()?)
}

enum Feed {
    Screen(VideoRecorder, FrameReceiver),
    Window(Window, Vec<u8>),
}

impl Feed {
    fn open(what: What) -> Result<Self> {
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

    fn next(&mut self) -> Result<Option<(Vec<u8>, usize, usize)>> {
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
    fn glimpse(&mut self) -> Result<Option<Picture>>;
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
        if let Some((pixels, width, height)) = self.seen.take() {
            let (pixels, size) = fit(&mut self.resizer, pixels, width, height, self.sheet.widest)?;
            self.sheet.draw(&pixels, size);
            self.drawn = Some((pixels, size));
            self.draw_small()?;
        }
        self.sheet.print(whole)
    }

    fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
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

    fn glimpse(&mut self) -> Result<Option<Picture>> {
        let (pixels, width, height) = match (&self.seen, &self.drawn) {
            (Some((pixels, width, height)), _) | (None, Some((pixels, (width, height)))) => (pixels, *width, *height),
            (None, None) => return Ok(None),
        };
        miniature(&mut self.resizer, pixels.clone(), width, height).map(Some)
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
    match crate::graphics::Card::open(what, smooth, rung) {
        Ok(card) => return Ok(Box::new(card)),
        Err(error) => log::warn!("the graphics card does not record: {error:#}"),
    }
    Ok(Box::new(Plain::open(what, smooth, rung)?))
}

struct Recording<'a> {
    what: What,
    film: Film,
    studio: Box<dyn Studio>,
    viewers: &'a Viewers,
    mirror: &'a Mirror,
    mirrored: Instant,
    stale: bool,
    fresh: bool,
    fell_behind: bool,
    still: usize,
    split: bool,
    can_split: bool,
}

impl Recording<'_> {
    fn divide(&mut self) {
        let split = self.can_split && self.viewers.any(true) && self.viewers.any(false);
        if split == self.split {
            return;
        }
        let rung = split.then(|| ladder(self.film.smooth)[THROUGH_A_RELAY]);
        self.split = split;
        if let Err(error) = self.studio.add_small(rung) {
            log::warn!("everyone gets the same picture: {error:#}");
            (self.split, self.can_split) = (false, false);
        }
    }

    fn next(&mut self) -> Result<()> {
        self.divide();
        let is_new = self.studio.look()?;
        self.stale |= is_new;
        if self.viewers.any(true) || self.viewers.any(false) {
            self.print(is_new)?;
        }
        self.reflect();
        Ok(())
    }

    fn reflect(&mut self) {
        let is_due = self.stale && self.mirrored.elapsed() >= MIRRORED;
        if !is_due || !self.mirror.wanted.load(Relaxed) || !self.mirror.view.is_watched() {
            return;
        }
        (self.stale, self.mirrored) = (false, Instant::now());
        match self.studio.glimpse() {
            Ok(Some(picture)) => {
                if self.mirror.view.put(picture) {
                    (self.mirror.drew)();
                }
            }
            Ok(None) => {}
            Err(error) => log::info!("your own screen is not shown: {error:#}"),
        }
    }

    fn print(&mut self, is_new: bool) -> Result<()> {
        let split = self.split;
        if is_new {
            self.still = 0;
        } else if self.viewers.need_whole(false, split) || self.viewers.need_whole(true, split) || self.still < SETTLING
        {
            self.still += 1;
        } else {
            return Ok(());
        }
        if self.film.adapt(std::mem::take(&mut self.fell_behind), !split && self.viewers.any(true)) {
            self.studio.tune(self.film.smooth, self.film.rung())?;
            self.fresh = true;
        }
        let began = Instant::now();
        if let Some((printed, whole)) = self.studio.print(self.viewers.need_whole(false, split) || self.fresh)? {
            self.fresh &= !whole;
            self.film.took(began.elapsed());
            self.fell_behind = self.viewers.show(&printed, whole, false, split);
        }
        if split && let Some((printed, whole)) = self.studio.print_small(self.viewers.need_whole(true, split))? {
            self.viewers.show(&printed, whole, true, split);
        }
        Ok(())
    }

    fn use_studio(&mut self, studio: Box<dyn Studio>) {
        self.studio = studio;
        (self.fresh, self.split, self.can_split) = (true, false, true);
    }

    fn change(&mut self, what: What, smooth: bool) -> Result<()> {
        if smooth != self.film.smooth {
            self.film = Film::new(smooth);
        }
        self.what = what;
        self.use_studio(studio(what, smooth, self.film.rung())?);
        Ok(())
    }
}

fn record(
    what: What,
    smooth: bool,
    viewers: &Viewers,
    wanted: &Mutex<Option<(What, bool)>>,
    mirror: &Mirror,
    stop: &AtomicBool,
) -> Result<()> {
    let film = Film::new(smooth);
    let studio = studio(what, smooth, film.rung())?;
    let mut recording = Recording {
        what,
        film,
        studio,
        viewers,
        mirror,
        mirrored: Instant::now(),
        stale: false,
        fresh: true,
        fell_behind: false,
        still: 0,
        split: false,
        can_split: true,
    };
    let mut due = Instant::now();
    while !stop.load(Relaxed) {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        due = Instant::now() + Duration::from_secs(1) / rate(recording.film.smooth);
        let change = wanted.lock().unwrap().take();
        if let Some((what, smooth)) = change {
            recording.change(what, smooth)?;
        }
        match recording.next() {
            Err(error) if recording.studio.can_fail() => {
                log::warn!("the graphics card stopped recording: {error:#}");
                let (smooth, rung) = (recording.film.smooth, recording.film.rung());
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
            let mut press = encoder(smooth, Film::new(smooth).rung()).unwrap();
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
            let mut press = encoder(smooth, Film::new(smooth).rung()).unwrap();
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
            let mut press = encoder(smooth, Film::new(smooth).rung()).unwrap();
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
    fn a_film_steps_down_and_is_patient_after() {
        let mut film = Film::new(false);
        assert!(!film.adapt(true, false));
        let later = |film: &mut Film, passed| film.changed = Instant::now().checked_sub(passed).unwrap();
        later(&mut film, FASTER_AFTER * 2);
        assert!(film.adapt(false, false) && film.at == 0);
        later(&mut film, SLOWER_AFTER * 2);
        assert!(film.adapt(true, false) && film.at == 1 && film.patience == FASTER_AFTER * 2);
        (0..40).for_each(|_| film.took(Duration::from_millis(50)));
        later(&mut film, SLOWER_AFTER * 2);
        assert!(film.adapt(false, false) && film.at == 2 && film.slow == 0);
        assert!(film.adapt(false, true) && film.at == THROUGH_A_RELAY);
        later(&mut film, FASTER_AT_LAST * 2);
        assert!(!film.adapt(false, true));
        later(&mut film, FASTER_AT_LAST * 2);
        assert!(film.adapt(false, false) && film.at == THROUGH_A_RELAY - 1);
    }

    #[test]
    fn a_slow_viewer_skips_ahead() {
        let (frames, mut sent) = mpsc::unbounded_channel();
        let viewer = Viewer {
            id: iroh::SecretKey::generate().public(),
            frames,
            waiting: 0,
            behind: true,
            small: false,
            relayed: Arc::default(),
        };
        let share = Share {
            viewers: Arc::new(Viewers(Mutex::new(vec![viewer]))),
            wanted: Arc::default(),
            mirrored: Arc::default(),
            stop: Arc::default(),
        };
        let id = share.viewers.0.lock().unwrap()[0].id;
        let mut show = |whole| {
            let fell_behind = share.viewers.show(&Bytes::from_static(b"picture"), whole, false, false);
            (std::iter::from_fn(|| sent.try_recv().ok()).count(), fell_behind)
        };
        assert!(share.viewers.need_whole(false, false));
        assert_eq!(show(false), (0, false));
        assert_eq!(show(true), (1, false));
        for _ in 1..MOST_WAITING {
            assert_eq!(show(false), (1, false));
        }
        assert_eq!(show(false), (0, true));
        assert_eq!(show(false), (0, false));
        assert!(!share.viewers.need_whole(false, false));
        (0..MOST_WAITING).for_each(|_| share.seen_by(id));
        assert!(share.viewers.need_whole(false, false));
        assert_eq!(show(false), (0, false));
        assert_eq!(show(true), (1, false));
    }

    #[test]
    fn only_who_is_behind_a_relay_gets_the_small_picture() {
        let (mut sent, mut viewers) = (Vec::new(), Vec::new());
        for relayed in [false, true] {
            let (frames, shown) = mpsc::unbounded_channel();
            sent.push(shown);
            let (id, relayed) = (iroh::SecretKey::generate().public(), Arc::new(AtomicBool::new(relayed)));
            viewers.push(Viewer { id, frames, waiting: 0, behind: true, small: false, relayed });
        }
        let path = viewers[1].relayed.clone();
        let viewers = Viewers(Mutex::new(viewers));
        let mut show = |whole, small, split| {
            viewers.show(&Bytes::from_static(b"picture"), whole, small, split);
            let mut count = |n: usize| std::iter::from_fn(|| sent[n].try_recv().ok()).count();
            (count(0), count(1))
        };
        assert!(viewers.any(true) && viewers.any(false));
        assert_eq!((show(true, false, true), show(true, true, true)), ((1, 0), (0, 1)));
        assert!(!viewers.need_whole(false, true) && !viewers.need_whole(true, true));
        path.store(false, Relaxed);
        assert!(viewers.need_whole(false, false));
        assert_eq!((show(false, false, false), show(true, false, false)), ((1, 0), (1, 1)));
        assert_eq!(show(false, false, false), (1, 1));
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
