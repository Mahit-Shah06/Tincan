mod calls;
mod headers;

use crate::screen::{Feed, Picture, Rung, Studio, What, decode, fitted, miniature};
use anyhow::{Context as _, Result, bail, ensure};
use bytes::Bytes;
use calls::*;
use fast_image_resize::Resizer;
use headers::{Header, Shape};
use openh264::decoder::Decoder;
use std::{
    ffi::{c_int, c_void},
    fs::{self, File},
    os::fd::AsRawFd,
    path::{Path, PathBuf},
    ptr::null_mut,
    rc::Rc,
};

const SEQUENCE_FIELDS: u32 = 0xb25;
const FIRST: u32 = 0x203;
const NEXT: u32 = 0x202;
const MOVES_FREELY: u32 = 0x8f7e;
const NO_STUFFING: u32 = 4;
const LONGEST: u32 = 60 * 60;
const BLOCK: usize = 16;
const WINDOW: u32 = 1000;
const LEAST_QUANTIZER: u32 = 16;
const USUAL_QUANTIZER: u8 = 26;
const PROOF: (usize, usize) = (640, 480);
const PROOFS: usize = 4;
const TOLERATED: u8 = 14;
const RED: [u8; 4] = [220, 40, 30, 255];
const BLUE: [u8; 4] = [20, 60, 200, 255];

struct Device {
    calls: Calls,
    display: Display,
    _card: File,
}

impl Device {
    fn open(path: &Path) -> Result<Rc<Self>> {
        let calls = Calls::load()?;
        let card = File::options().read(true).write(true).open(path)?;
        let display = calls.display(card.as_raw_fd())?;
        Ok(Rc::new(Self { calls, display, _card: card }))
    }

    fn offers(&self, profile: c_int, entry: c_int, kind: c_int) -> Result<u32> {
        let mut attribute = Attribute { kind, value: 0 };
        let asked = unsafe { (self.calls.attributes)(self.display, profile, entry, &mut attribute, 1) };
        self.calls.check(asked)?;
        Ok(if attribute.value == 1 << 31 { 0 } else { attribute.value })
    }
}

impl Drop for Device {
    fn drop(&mut self) {
        unsafe { (self.calls.end)(self.display) };
    }
}

struct Surface {
    device: Rc<Device>,
    id: Id,
    size: (usize, usize),
}

impl Surface {
    fn new(device: &Rc<Device>, format: u32, pixels: u32, size: (usize, usize)) -> Result<Self> {
        let (mut id, mut pixels) = (NOTHING, SurfaceAttribute::pixels(pixels));
        let (wide, tall) = (size.0 as u32, size.1 as u32);
        let Device { calls, display, .. } = &**device;
        calls.check(unsafe { (calls.create_surfaces)(*display, format, wide, tall, &mut id, 1, &mut pixels, 1) })?;
        Ok(Self { device: device.clone(), id, size })
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        unsafe { (self.device.calls.destroy_surfaces)(self.device.display, &mut self.id, 1) };
    }
}

struct Work {
    device: Rc<Device>,
    config: Id,
    context: Id,
}

impl Work {
    fn new(
        device: &Rc<Device>,
        (profile, entry): (c_int, c_int),
        attributes: &mut [Attribute],
        size: (usize, usize),
    ) -> Result<Self> {
        let Device { calls, display, .. } = &**device;
        let mut work = Self { device: device.clone(), config: NOTHING, context: NOTHING };
        let (asked, count) = (attributes.as_mut_ptr(), attributes.len() as c_int);
        calls.check(unsafe { (calls.create_config)(*display, profile, entry, asked, count, &mut work.config) })?;
        let (wide, tall) = (size.0 as c_int, size.1 as c_int);
        calls.check(unsafe {
            (calls.create_context)(*display, work.config, wide, tall, PROGRESSIVE, null_mut(), 0, &mut work.context)
        })?;
        Ok(work)
    }

    fn buffer<T>(&self, kind: c_int, mut value: T) -> Result<Buffer> {
        self.make(kind, size_of::<T>(), (&raw mut value).cast())
    }

    fn make(&self, kind: c_int, size: usize, bytes: *mut c_void) -> Result<Buffer> {
        let Device { calls, display, .. } = &*self.device;
        let mut id = NOTHING;
        calls.check(unsafe { (calls.create_buffer)(*display, self.context, kind, size as u32, 1, bytes, &mut id) })?;
        Ok(Buffer { device: self.device.clone(), id })
    }

    fn run(&self, target: &Surface, buffers: &[Buffer]) -> Result<()> {
        let Device { calls, display, .. } = &*self.device;
        let mut ids: Vec<Id> = buffers.iter().map(|buffer| buffer.id).collect();
        unsafe {
            calls.check((calls.begin_picture)(*display, self.context, target.id))?;
            let given = (calls.render_picture)(*display, self.context, ids.as_mut_ptr(), ids.len() as c_int);
            let ended = (calls.end_picture)(*display, self.context);
            calls.check(given)?;
            calls.check(ended)
        }
    }
}

impl Drop for Work {
    fn drop(&mut self) {
        let Device { calls, display, .. } = &*self.device;
        unsafe {
            if self.context != NOTHING {
                (calls.destroy_context)(*display, self.context);
            }
            if self.config != NOTHING {
                (calls.destroy_config)(*display, self.config);
            }
        }
    }
}

struct Buffer {
    device: Rc<Device>,
    id: Id,
}

impl Buffer {
    fn read<T>(&self, read: impl FnOnce(*mut c_void) -> Result<T>) -> Result<T> {
        mapped(&self.device, self.id, read)
    }
}

impl Drop for Buffer {
    fn drop(&mut self) {
        unsafe { (self.device.calls.destroy_buffer)(self.device.display, self.id) };
    }
}

fn mapped<T>(device: &Device, buffer: Id, with: impl FnOnce(*mut c_void) -> Result<T>) -> Result<T> {
    let mut place = null_mut();
    device.calls.check(unsafe { (device.calls.map)(device.display, buffer, &mut place) })?;
    let done = if place.is_null() { bail!("its memory cannot be read") } else { with(place) };
    unsafe { (device.calls.unmap)(device.display, buffer) };
    done
}

struct Canvas {
    surface: Surface,
    image: Image,
}

impl Canvas {
    fn new(device: &Rc<Device>, size: (usize, usize)) -> Result<Self> {
        let surface = Surface::new(device, FORMAT_RGB32, RGBX, size)?;
        let mut format = ImageFormat {
            fourcc: RGBX,
            byte_order: 1,
            bits_per_pixel: 32,
            depth: 24,
            red: 0xff,
            green: 0xff00,
            blue: 0xff_0000,
            ..ImageFormat::default()
        };
        let (wide, tall) = (size.0 as c_int, size.1 as c_int);
        let mut image = Image::default();
        let Device { calls, display, .. } = &**device;
        calls.check(unsafe { (calls.create_image)(*display, &mut format, wide, tall, &mut image) })?;
        Ok(Self { surface, image })
    }

    fn paint(&self, pixels: &[u8]) -> Result<()> {
        let (device, (wide, tall)) = (&self.surface.device, self.surface.size);
        let (row, pitch, offset) = (wide * 4, self.image.pitches[0] as usize, self.image.offsets[0] as usize);
        let room = self.image.data_size as usize;
        ensure!(pixels.len() >= row * tall && pitch >= row && offset + pitch * tall <= room, "its memory is too small");
        mapped(device, self.image.buffer, |place| {
            let place = unsafe { std::slice::from_raw_parts_mut(place.cast::<u8>().add(offset), pitch * tall) };
            for (to, from) in place.chunks_exact_mut(pitch).zip(pixels.chunks_exact(row)) {
                to[..row].copy_from_slice(from);
            }
            Ok(())
        })?;
        let (wide, tall) = (wide as u32, tall as u32);
        let put = unsafe {
            (device.calls.put_image)(device.display, self.surface.id, self.image.id, 0, 0, wide, tall, 0, 0, wide, tall)
        };
        device.calls.check(put)
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        let device = &self.surface.device;
        unsafe { (device.calls.destroy_image)(device.display, self.image.id) };
    }
}

struct Press {
    work: Work,
    input: Surface,
    kept: [Surface; 2],
    coded: Buffer,
    size: (usize, usize),
    rung: Rung,
    writes: bool,
    number: u32,
    wholes: u16,
}

impl Press {
    fn new(device: &Rc<Device>, size: (usize, usize), rung: Rung) -> Result<Self> {
        let rates = device.offers(PROFILE_H264, ENTRY_ENCODE, ATTRIBUTE_RATE)?;
        let rate = [RATE_CONSTANT, RATE_VARIABLE].into_iter().find(|rate| rates & rate != 0);
        let writes = device.offers(PROFILE_H264, ENTRY_ENCODE, ATTRIBUTE_HEADERS)? & HEADERS == HEADERS;
        let mut attributes = vec![
            Attribute { kind: ATTRIBUTE_FORMAT, value: FORMAT_YUV420 },
            Attribute { kind: ATTRIBUTE_RATE, value: rate.context("it cannot keep to a rate")? },
        ];
        if writes {
            attributes.push(Attribute { kind: ATTRIBUTE_HEADERS, value: HEADERS });
        }
        let whole = (size.0.next_multiple_of(BLOCK), size.1.next_multiple_of(BLOCK));
        let work = Work::new(device, (PROFILE_H264, ENTRY_ENCODE), &mut attributes, whole)?;
        let surface = || Surface::new(device, FORMAT_YUV420, NV12, whole);
        let (input, kept) = (surface()?, [surface()?, surface()?]);
        let coded = work.make(CODED, whole.0 * whole.1 * 3 / 2 + 4096, null_mut())?;
        Ok(Self { work, input, kept, coded, size, rung, writes, number: 0, wholes: 0 })
    }

    fn level(&self) -> u8 {
        let blocks = (self.input.size.0 / BLOCK * (self.input.size.1 / BLOCK)) as u32;
        match (blocks, blocks * self.rung.pace) {
            (..=8_192, ..=245_760) => 41,
            (..=8_704, ..=522_240) => 42,
            (..=36_864, ..=983_040) => 51,
            _ => 52,
        }
    }

    fn head(&self, kind: u32, header: Header) -> Result<[Buffer; 2]> {
        let Header { mut bytes, bits } = header;
        let heading = self.work.buffer(HEADER, Heading { kind, bits, escaped: 1, ..blank() })?;
        Ok([heading, self.work.make(HEADER_BYTES, bytes.len(), bytes.as_mut_ptr().cast())?])
    }

    fn beginning(&self) -> Result<Vec<Buffer>> {
        let ((wide, tall), (across, down)) = (self.input.size, self.size);
        let Rung { bitrate, pace, .. } = self.rung;
        let sequence = Sequence {
            level: self.level(),
            intra_period: LONGEST,
            idr_period: LONGEST,
            ip_period: 1,
            bitrate,
            references: 1,
            wide: (wide / BLOCK) as u16,
            tall: (tall / BLOCK) as u16,
            fields: SEQUENCE_FIELDS,
            crops: u8::from((wide, tall) != (across, down)),
            crop_right: ((wide - across) / 2) as u32,
            crop_bottom: ((tall - down) / 2) as u32,
            describes: 1,
            description: MOVES_FREELY,
            tick: 1,
            time_scale: pace * 2,
            ..blank()
        };
        let rate = Rate {
            kind: MISC_RATE,
            bitrate,
            percentage: 100,
            window: WINDOW,
            least_quantizer: LEAST_QUANTIZER,
            flags: NO_STUFFING,
            ..blank()
        };
        let buffered = Buffered { kind: MISC_BUFFER, first: bitrate / 2, size: bitrate, ..blank() };
        let shape = Shape {
            level: self.level(),
            blocks: ((wide / BLOCK) as u32, (tall / BLOCK) as u32),
            cropped: (sequence.crop_right, sequence.crop_bottom),
            pace,
        };
        let mut beginning = vec![
            self.work.buffer(SEQUENCE, sequence)?,
            self.work.buffer(MISC, rate)?,
            self.work.buffer(MISC, Pace { kind: MISC_PACE, pace, ..blank() })?,
            self.work.buffer(MISC, buffered)?,
        ];
        if self.writes {
            beginning.extend(self.head(HEADER_SEQUENCE, headers::sequence(&shape))?);
            beginning.extend(self.head(HEADER_PICTURE, headers::picture())?);
        }
        Ok(beginning)
    }

    fn print(&mut self, whole: bool) -> Result<(Bytes, bool)> {
        let whole = whole || self.number == 0 || self.number >= LONGEST;
        if whole {
            self.number = 0;
            self.wholes = self.wholes.wrapping_add(1);
        }
        let order = |number: u32| number as i32 * 2;
        let turn = self.number as usize % 2;
        let current = Reference::new(self.kept[turn].id, self.number, order(self.number));
        let before = match whole {
            true => Reference::NONE,
            false => Reference::new(self.kept[1 - turn].id, self.number - 1, order(self.number - 1)),
        };
        let mut picture = PictureParameters {
            current: Reference { flags: 0, ..current },
            references: [Reference::NONE; 16],
            coded: self.coded.id,
            frame: self.number as u16,
            quantizer: USUAL_QUANTIZER,
            fields: if whole { FIRST } else { NEXT },
            ..blank()
        };
        picture.references[0] = before;
        let mut slice = Slice {
            blocks: (self.input.size.0 / BLOCK * (self.input.size.1 / BLOCK)) as u32,
            block_info: NOTHING,
            kind: if whole { 2 } else { 0 },
            idr: self.wholes,
            forward: [Reference::NONE; 32],
            backward: [Reference::NONE; 32],
            ..blank()
        };
        slice.forward[0] = before;
        let mut buffers = if whole { self.beginning()? } else { Vec::new() };
        buffers.push(self.work.buffer(PICTURE, picture)?);
        if self.writes {
            buffers.extend(self.head(HEADER_SLICE, headers::slice(whole.then_some(self.wholes), self.number))?);
        }
        buffers.push(self.work.buffer(SLICES, slice)?);
        self.work.run(&self.input, &buffers)?;
        let device = &self.work.device;
        device.calls.check(unsafe { (device.calls.sync)(device.display, self.input.id) })?;
        let printed = self.coded.read(|place| gathered(place.cast()))?;
        self.number += 1;
        Ok((printed, whole))
    }
}

fn gathered(mut segment: *const Segment) -> Result<Bytes> {
    let mut printed = Vec::new();
    while let Some(Segment { size, status, bytes, next, .. }) = unsafe { segment.as_ref() } {
        ensure!(status & OVERFLOWED == 0, "a picture did not fit");
        ensure!(!bytes.is_null(), "a picture is missing");
        printed.extend_from_slice(unsafe { std::slice::from_raw_parts(*bytes, *size as usize) });
        segment = *next;
    }
    ensure!(!printed.is_empty(), "it printed nothing");
    Ok(printed.into())
}

struct Darkroom {
    device: Rc<Device>,
    scaler: Work,
    canvas: Option<Canvas>,
}

impl Darkroom {
    fn open(path: &Path) -> Result<Self> {
        let device = Device::open(path)?;
        let mut attributes = [Attribute { kind: ATTRIBUTE_FORMAT, value: FORMAT_YUV420 }];
        let scaler = Work::new(&device, (PROFILE_NONE, ENTRY_VIDEO), &mut attributes, PROOF)?;
        Ok(Self { device, scaler, canvas: None })
    }

    fn paint(&mut self, pixels: &[u8], size: (usize, usize)) -> Result<()> {
        if self.canvas.as_ref().is_none_or(|canvas| canvas.surface.size != size) {
            self.canvas = Some(Canvas::new(&self.device, size)?);
        }
        self.canvas.as_ref().context("nothing to paint on")?.paint(pixels)
    }

    fn press_for(&self, rung: Rung) -> Result<Press> {
        let (wide, tall) = self.canvas.as_ref().context("nothing was seen")?.surface.size;
        Press::new(&self.device, fitted(wide, tall, rung.widest).1, rung)
    }

    fn expose(&self, press: &Press) -> Result<()> {
        let canvas = &self.canvas.as_ref().context("nothing was seen")?.surface;
        let region = |(wide, tall): (usize, usize)| Region { x: 0, y: 0, width: wide as u16, height: tall as u16 };
        let share = (press.rung.widest as f64 / canvas.size.0.max(canvas.size.1) as f64).min(1.);
        let seen = |side: usize, most: usize| ((side as f64 / share).round() as usize).min(most);
        let from = region((seen(press.size.0, canvas.size.0), seen(press.size.1, canvas.size.1)));
        let to = region(press.size);
        let pipeline = Pipeline {
            surface: canvas.id,
            surface_region: &from,
            surface_colours: COLOURS_BT601,
            output_region: &to,
            background: 0xff00_0000,
            output_colours: COLOURS_BT601,
            input: Colours { range: FULL, ..Colours::default() },
            output: Colours { range: REDUCED, ..Colours::default() },
            ..blank()
        };
        self.scaler.run(&press.input, &[self.scaler.buffer(PIPELINE, pipeline)?])
    }

    fn prove(&mut self) -> Result<()> {
        let (wide, tall) = PROOF;
        let pixels: Vec<u8> = (0..wide * tall).flat_map(|at| if at % wide < wide / 2 { RED } else { BLUE }).collect();
        self.paint(&pixels, PROOF)?;
        let mut press = self.press_for(Rung { widest: wide / 2, bitrate: 1_000_000, pace: 30 })?;
        let (mut decoder, mut shown) = (Decoder::new()?, None);
        for _ in 0..PROOFS {
            self.expose(&press)?;
            shown = decode(&mut decoder, &press.print(false)?.0, true)?.or(shown);
        }
        let shown = shown.context("its pictures cannot be read")?;
        ensure!(
            (shown.width as usize, shown.height as usize) == (wide / 2, tall / 2),
            "its pictures have a wrong size"
        );
        let looks = |across: usize, [red, green, blue, _]: [u8; 4]| {
            let at = (tall / 4 * (wide / 2) + across) * 4;
            shown.bgra[at..at + 3].iter().zip([blue, green, red]).all(|(a, b)| a.abs_diff(b) <= TOLERATED)
        };
        ensure!(looks(wide / 8, RED) && looks(wide * 3 / 8, BLUE), "its colours are wrong");
        Ok(())
    }
}

pub struct Card {
    room: Darkroom,
    feed: Feed,
    rung: Rung,
    small_rung: Option<Rung>,
    press: Option<Press>,
    small: Option<Press>,
    seen: Option<(Vec<u8>, usize, usize)>,
    painted: bool,
    resizer: Resizer,
}

pub fn ready() -> Result<impl FnOnce(What, Rung) -> Result<Card>> {
    let mut why = anyhow::anyhow!("there is no graphics card");
    for path in cards()? {
        match Darkroom::open(&path).and_then(|mut room| room.prove().map(|()| room)) {
            Ok(room) => {
                log::info!("the graphics card at {} records", path.display());
                return Ok(move |what, rung| Card::new(room, what, rung));
            }
            Err(error) => why = error.context(path.display().to_string()),
        }
    }
    Err(why)
}

fn cards() -> Result<Vec<PathBuf>> {
    let names = fs::read_dir("/dev/dri")?.flatten().map(|entry| entry.file_name().to_string_lossy().into_owned());
    let mut names: Vec<_> = names.filter(|name| name.starts_with("renderD")).collect();
    let shows = |name: &String| {
        let first = fs::read_to_string(format!("/sys/class/drm/{name}/device/boot_vga"));
        first.is_ok_and(|first| first.trim() == "1")
    };
    names.sort_by_key(|name| (!shows(name), name.clone()));
    Ok(names.into_iter().map(|name| Path::new("/dev/dri").join(name)).collect())
}

impl Card {
    fn new(room: Darkroom, what: What, rung: Rung) -> Result<Self> {
        let (feed, resizer) = (Feed::open(what)?, Resizer::new());
        Ok(Self { room, feed, rung, small_rung: None, press: None, small: None, seen: None, painted: false, resizer })
    }

    fn develop(&mut self, small: bool, whole: bool) -> Result<Option<(Bytes, bool)>> {
        let Some((pixels, wide, tall)) = &self.seen else { return Ok(None) };
        let (wide, tall) = (*wide, *tall);
        if !self.painted {
            self.room.paint(pixels, (wide, tall))?;
            self.painted = true;
        }
        let (press, rung) = match small {
            true => (&mut self.small, self.small_rung.context("nothing small to draw on")?),
            false => (&mut self.press, self.rung),
        };
        if press.as_ref().is_none_or(|press| press.size != fitted(wide, tall, rung.widest).1) {
            *press = Some(self.room.press_for(rung)?);
        }
        let press = press.as_mut().context("nothing to draw on")?;
        self.room.expose(press)?;
        press.print(whole).map(Some)
    }
}

impl Studio for Card {
    fn look(&mut self) -> Result<bool> {
        let Some((pixels, wide, tall)) = self.feed.next()? else { return Ok(false) };
        ensure!(wide >= 16 && tall >= 16 && pixels.len() == wide * tall * 4, "The screen sent a broken picture.");
        (self.seen, self.painted) = (Some((pixels, wide, tall)), false);
        Ok(true)
    }

    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.develop(false, whole)
    }

    fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.develop(true, whole)
    }

    fn add_small(&mut self, rung: Option<Rung>) -> Result<()> {
        (self.small_rung, self.small) = (rung, None);
        Ok(())
    }

    fn tune(&mut self, _: bool, rung: Rung) -> Result<()> {
        (self.rung, self.press) = (rung, None);
        Ok(())
    }

    fn glimpse(&mut self, widest: usize) -> Result<Option<Picture>> {
        let Some((pixels, wide, tall)) = &self.seen else { return Ok(None) };
        miniature(&mut self.resizer, pixels.clone(), *wide, *tall, widest).map(Some)
    }

    fn can_fail(&self) -> bool {
        true
    }
}
