use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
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

const RATE: u32 = 30;
const WIDEST: usize = 2560;
const SMALL: usize = 480;
const LARGEST: usize = 8 * 1024 * 1024;
const MOST_WAITING: usize = 8;
const QUIET: Duration = Duration::from_millis(250);
const BITRATES: (u32, u32) = (1_000_000, 12_000_000);
const SLOWER_AFTER: Duration = Duration::from_secs(2);
const FASTER_AFTER: Duration = Duration::from_secs(12);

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

fn is_wayland() -> bool {
    cfg!(target_os = "linux") && std::env::var_os("WAYLAND_DISPLAY").is_some_and(|display| !display.is_empty())
}

fn small(image: RgbaImage) -> Option<Arc<Picture>> {
    let (width, height) = (image.width() as usize, image.height() as usize);
    let (mut bgra, (width, height)) = fit(image.into_raw(), width, height, SMALL).ok()?;
    bgra.as_chunks_mut::<4>().0.iter_mut().for_each(|pixel| pixel.swap(0, 2));
    Some(Arc::new(Picture { width: width as u32, height: height as u32, bgra }))
}

#[derive(Clone, Default)]
pub struct View(Arc<Mutex<Option<Picture>>>);

impl View {
    pub fn take(&self) -> Option<Picture> {
        self.0.lock().unwrap().take()
    }

    fn put(&self, picture: Picture) -> bool {
        self.0.lock().unwrap().replace(picture).is_none()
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
}

#[derive(Default)]
struct Viewers(Mutex<Vec<Viewer>>);

impl Viewers {
    fn need_whole(&self) -> bool {
        self.0.lock().unwrap().iter().any(|viewer| viewer.behind && viewer.waiting <= MOST_WAITING / 2)
    }

    fn show(&self, frame: &Bytes, whole: bool) -> bool {
        let mut fell_behind = false;
        for viewer in self.0.lock().unwrap().iter_mut() {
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

pub struct Share {
    viewers: Arc<Viewers>,
    wanted: Arc<Mutex<Option<What>>>,
    stop: Arc<AtomicBool>,
}

impl Share {
    pub fn start(what: What, ended: impl FnOnce(Result<()>) + Send + 'static) -> Result<Self> {
        let share = Self { viewers: Arc::default(), wanted: Arc::default(), stop: Arc::default() };
        let (viewers, wanted, stop) = (share.viewers.clone(), share.wanted.clone(), share.stop.clone());
        std::thread::Builder::new()
            .name("tincan-screen".into())
            .spawn(move || ended(record(what, &viewers, &wanted, &stop)))?;
        Ok(share)
    }

    pub fn change(&self, what: What) {
        *self.wanted.lock().unwrap() = Some(what);
    }

    pub fn show_to(&self, people: &[(EndpointId, Connection)]) {
        let mut viewers = self.viewers.0.lock().unwrap();
        viewers.retain(|viewer| people.iter().any(|(id, _)| *id == viewer.id));
        for (id, conn) in people {
            if viewers.iter().all(|viewer| viewer.id != *id) {
                let (frames, outgoing) = mpsc::unbounded_channel();
                tokio::spawn(send(conn.clone(), outgoing));
                viewers.push(Viewer { id: *id, frames, waiting: 0, behind: true });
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
    encoder: Encoder,
    bitrate: u32,
    changed: Instant,
}

impl Film {
    fn new(bitrate: u32) -> Result<Self> {
        let config = EncoderConfig::new()
            .usage_type(UsageType::ScreenContentRealTime)
            .rate_control_mode(RateControlMode::Bitrate)
            .bitrate(BitRate::from_bps(bitrate))
            .max_frame_rate(FrameRate::from_hz(RATE as f32))
            .intra_frame_period(IntraFramePeriod::auto())
            .skip_frames(false);
        let encoder = Encoder::with_api_config(OpenH264API::from_source(), config)?;
        Ok(Self { encoder, bitrate, changed: Instant::now() })
    }

    fn encode(&mut self, picture: &YUVBuffer, whole: bool) -> Result<Bytes> {
        if whole {
            self.encoder.force_intra_frame();
        }
        Ok(self.encoder.encode(picture)?.to_vec().into())
    }

    fn adapt(&mut self, fell_behind: bool) -> Result<bool> {
        let (least, most) = BITRATES;
        let since = self.changed.elapsed();
        let bitrate = match fell_behind {
            true if since > SLOWER_AFTER => (self.bitrate / 2).max(least),
            false if since > FASTER_AFTER => (self.bitrate / 2 * 3).min(most),
            _ => return Ok(false),
        };
        if bitrate == self.bitrate {
            return Ok(false);
        }
        *self = Self::new(bitrate)?;
        Ok(true)
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn recorder(monitor: &Monitor) -> Result<(VideoRecorder, FrameReceiver)> {
    let options = xcap::VideoRecorderOptions::default().fps(RATE).channel_capacity(1);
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
            What::Window(id) => {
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

fn record(what: What, viewers: &Viewers, wanted: &Mutex<Option<What>>, stop: &AtomicBool) -> Result<()> {
    let mut feed = Feed::open(what)?;
    let mut film = Film::new(BITRATES.1 / 2)?;
    let mut fresh = true;
    let mut last: Option<YUVBuffer> = None;
    let mut due = Instant::now();
    while !stop.load(Relaxed) {
        std::thread::sleep(due.saturating_duration_since(Instant::now()));
        due = Instant::now() + Duration::from_secs(1) / RATE;
        let change = wanted.lock().unwrap().take();
        if let Some(what) = change {
            feed = Feed::open(what)?;
        }
        match feed.next()? {
            Some((pixels, width, height)) => {
                let (pixels, size) = fit(pixels, width, height, WIDEST)?;
                let pixels = RgbaSliceU8::new(&pixels, size);
                match last.as_mut().filter(|last| last.dimensions() == size) {
                    Some(last) => last.read_rgba8(pixels),
                    None => {
                        last = Some(YUVBuffer::from_rgba8_source(pixels));
                        fresh = true;
                    }
                }
            }
            None if viewers.need_whole() => {}
            None => continue,
        }
        let Some(picture) = &last else { continue };
        let whole = viewers.need_whole() || fresh;
        let encoded = film.encode(picture, whole)?;
        if encoded.is_empty() {
            continue;
        }
        let fell_behind = viewers.show(&encoded, whole);
        fresh = film.adapt(fell_behind)?;
    }
    Ok(())
}

fn fit(mut pixels: Vec<u8>, width: usize, height: usize, widest: usize) -> Result<(Vec<u8>, (usize, usize))> {
    ensure!(width >= 16 && height >= 16 && pixels.len() == width * height * 4, "The screen sent a broken picture.");
    let step = width.max(height).div_ceil(widest);
    let (across, down) = ((width / step) & !1, (height / step) & !1);
    if step == 1 && across == width {
        pixels.truncate(across * down * 4);
        return Ok((pixels, (across, down)));
    }
    let share = (step * step) as u32;
    let mut fitted = Vec::with_capacity(across * down * 4);
    for y in 0..down {
        for x in 0..across {
            let mut sum = [0_u32; 4];
            for row in y * step..(y + 1) * step {
                let from = (row * width + x * step) * 4;
                for pixel in pixels[from..from + step * 4].as_chunks::<4>().0 {
                    sum.iter_mut().zip(pixel).for_each(|(sum, part)| *sum += u32::from(*part));
                }
            }
            fitted.extend(sum.map(|sum| (sum / share) as u8));
        }
    }
    Ok((fitted, (across, down)))
}

pub async fn watch(mut stream: RecvStream, view: View, drew: impl Fn(bool)) -> Result<()> {
    let mut decoder = Decoder::new()?;
    let mut frame = Vec::new();
    loop {
        let mut length = [0; 4];
        if stream.read_exact(&mut length).await.is_err() {
            return Ok(());
        }
        let length = u32::from_be_bytes(length) as usize;
        ensure!(length <= LARGEST, "a picture is too large");
        frame.resize(length, 0);
        stream.read_exact(&mut frame).await?;
        let picture = tokio::task::block_in_place(|| decode(&mut decoder, &frame))?;
        drew(picture.is_some_and(|picture| view.put(picture)));
    }
}

fn decode(decoder: &mut Decoder, frame: &[u8]) -> Result<Option<Picture>> {
    let Some(decoded) = decoder.decode(frame)? else { return Ok(None) };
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
        let (pixels, size) = fit(stripes(1281, 721), 1281, 721, WIDEST).unwrap();
        assert_eq!(size, (1280, 720));
        let picture = YUVBuffer::from_rgba8_source(RgbaSliceU8::new(&pixels, size));
        let mut film = Film::new(4_000_000).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let began = Instant::now();
        let mut shown = None;
        for n in 0..30 {
            shown = decode(&mut decoder, &film.encode(&picture, n == 0).unwrap()).unwrap().or(shown);
        }
        println!("30 pictures there and back in {:?}", began.elapsed());
        let shown = shown.unwrap();
        assert_eq!((shown.width, shown.height), (1280, 720));
        let near = |at: usize, wanted: [u8; 3]| {
            shown.bgra[at * 4..at * 4 + 3].iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 12)
        };
        assert!(near(1280 * 300 + 200, [30, 40, 220]) && near(1280 * 300 + 1100, [200, 60, 20]));
    }

    #[test]
    fn a_large_screen_is_made_smaller() {
        let (pixels, size) = fit(stripes(3840, 2160), 3840, 2160, WIDEST).unwrap();
        assert_eq!((size, pixels.len()), ((1920, 1080), 1920 * 1080 * 4));
        assert_eq!(pixels[..4], [220, 40, 30, 255]);
    }

    #[test]
    fn a_slow_viewer_skips_ahead() {
        let (frames, mut sent) = mpsc::unbounded_channel();
        let viewer = Viewer { id: iroh::SecretKey::generate().public(), frames, waiting: 0, behind: true };
        let share = Share {
            viewers: Arc::new(Viewers(Mutex::new(vec![viewer]))),
            wanted: Arc::default(),
            stop: Arc::default(),
        };
        let id = share.viewers.0.lock().unwrap()[0].id;
        let mut show = |whole| {
            let fell_behind = share.viewers.show(&Bytes::from_static(b"picture"), whole);
            (std::iter::from_fn(|| sent.try_recv().ok()).count(), fell_behind)
        };
        assert!(share.viewers.need_whole());
        assert_eq!(show(false), (0, false));
        assert_eq!(show(true), (1, false));
        for _ in 1..MOST_WAITING {
            assert_eq!(show(false), (1, false));
        }
        assert_eq!(show(false), (0, true));
        assert_eq!(show(false), (0, false));
        assert!(!share.viewers.need_whole());
        (0..MOST_WAITING).for_each(|_| share.seen_by(id));
        assert!(share.viewers.need_whole());
        assert_eq!(show(false), (0, false));
        assert_eq!(show(true), (1, false));
    }
}
