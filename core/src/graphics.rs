mod watch;

pub use watch::Reader;

use crate::screen::{Picture, QUIET, Rung, SMALL, Studio, What, fitted, rate};
use anyhow::{Context, Result, bail, ensure};
use bytes::Bytes;
use std::{
    mem::ManuallyDrop,
    ptr::null_mut,
    slice,
    sync::mpsc::{Receiver, RecvTimeoutError, channel},
    time::{Duration, Instant},
};
use watch::Easel;
use windows::{
    Foundation::TypedEventHandler,
    Graphics::{
        Capture::{Direct3D11CaptureFramePool, GraphicsCaptureItem, GraphicsCaptureSession},
        DirectX::{Direct3D11::IDirect3DDevice, DirectXPixelFormat},
        SizeInt32,
    },
    Win32::{
        Foundation::{HMODULE, HWND, RECT},
        Graphics::{
            Direct3D::D3D_DRIVER_TYPE_HARDWARE,
            Direct3D11::*,
            Dxgi::{
                Common::{DXGI_FORMAT_NV12, DXGI_RATIONAL, DXGI_SAMPLE_DESC},
                IDXGIDevice,
            },
            Gdi::HMONITOR,
        },
        Media::MediaFoundation::*,
        System::{
            Com::CoTaskMemFree,
            Variant::VARIANT,
            WinRT::{
                Direct3D11::{CreateDirect3D11DeviceFromDXGIDevice, IDirect3DDxgiInterfaceAccess},
                Graphics::Capture::IGraphicsCaptureItemInterop,
                RO_INIT_MULTITHREADED, RoInitialize,
            },
        },
    },
    core::{GUID, IInspectable, Interface, factory},
};

const SHEETS: usize = 4;
const FRAMES_AHEAD: i32 = 2;
const PATIENCE: Duration = Duration::from_millis(100);
const MOST_MISSED: u32 = 30;
const TICKS: i64 = 10_000_000;
const LOWEST_DELAY_SECONDS: u32 = 1;
const ALL_LEVELS: u32 = 2 << 4;
const VIDEO_LEVELS: u32 = 1 << 4;
const BEGINS: [u8; 4] = [0, 0, 0, 1];
const PARAMETERS: u8 = 7;

enum Sight {
    Frame,
    Closed,
}

pub struct Card {
    device: ID3D11Device,
    handed: IDirect3DDevice,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    _item: GraphicsCaptureItem,
    sights: Receiver<Sight>,
    size: SizeInt32,
    smooth: bool,
    rung: Rung,
    press: Option<Press>,
    small: Option<(Press, Rung)>,
    easel: Option<Easel>,
}

fn device() -> Result<ID3D11Device> {
    let mut device = None;
    let flags = D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_VIDEO_SUPPORT;
    unsafe {
        D3D11CreateDevice(
            None,
            D3D_DRIVER_TYPE_HARDWARE,
            HMODULE::default(),
            flags,
            None,
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    let device = device.context("There is no graphics card.")?;
    unsafe {
        device.cast::<ID3D11Multithread>()?.SetMultithreadProtected(true).ok().ok();
        device.cast::<IDXGIDevice>()?.SetGPUThreadPriority(7).ok();
    }
    Ok(device)
}

fn started() -> Result<()> {
    unsafe {
        RoInitialize(RO_INIT_MULTITHREADED).ok();
        Ok(MFStartup(MF_VERSION, MFSTARTUP_LITE)?)
    }
}

impl Card {
    pub fn open(what: What, smooth: bool, rung: Rung) -> Result<Self> {
        started()?;
        let device = device()?;
        let handed = unsafe { CreateDirect3D11DeviceFromDXGIDevice(&device.cast::<IDXGIDevice>()?)? };
        let handed: IDirect3DDevice = handed.cast()?;
        let maker = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?;
        let item: GraphicsCaptureItem = unsafe {
            match what {
                What::Screen(id) => maker.CreateForMonitor(HMONITOR(id as usize as *mut _))?,
                What::Window(id) | What::Game(id) => maker.CreateForWindow(HWND(id as usize as *mut _))?,
            }
        };
        let size = item.Size()?;
        let format = DirectXPixelFormat::B8G8R8A8UIntNormalized;
        let pool = Direct3D11CaptureFramePool::CreateFreeThreaded(&handed, format, FRAMES_AHEAD, size)?;
        let session = pool.CreateCaptureSession(&item)?;
        session.SetIsBorderRequired(false).ok();
        let (sees, sights) = channel();
        let closes = sees.clone();
        pool.FrameArrived(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            sees.send(Sight::Frame).ok();
            Ok(())
        }))?;
        item.Closed(&TypedEventHandler::<_, IInspectable>::new(move |_, _| {
            closes.send(Sight::Closed).ok();
            Ok(())
        }))?;
        let mut card = Self {
            device,
            handed,
            pool,
            session,
            _item: item,
            sights,
            size,
            smooth,
            rung,
            press: None,
            small: None,
            easel: None,
        };
        card.press = Some(card.press_for(size, rung)?);
        card.session.StartCapture()?;
        Ok(card)
    }

    fn press_for(&self, from: SizeInt32, rung: Rung) -> Result<Press> {
        ensure!(from.Width >= 16 && from.Height >= 16, "The window is too small.");
        Press::new(&self.device, (from.Width as u32, from.Height as u32), self.smooth, rung)
    }
}

impl Studio for Card {
    fn look(&mut self) -> Result<bool> {
        match self.sights.recv_timeout(QUIET) {
            Ok(Sight::Frame) => {}
            Ok(Sight::Closed) => bail!("That window is closed."),
            Err(RecvTimeoutError::Timeout) => return Ok(false),
            Err(RecvTimeoutError::Disconnected) => bail!("The system stopped it."),
        }
        for sight in self.sights.try_iter() {
            ensure!(matches!(sight, Sight::Frame), "That window is closed.");
        }
        let mut last = None;
        while let Ok(frame) = self.pool.TryGetNextFrame() {
            last = Some(frame);
        }
        let Some(frame) = last else { return Ok(false) };
        let size = frame.ContentSize()?;
        if size != self.size {
            drop(frame);
            if size.Width >= 16 && size.Height >= 16 {
                self.pool.Recreate(&self.handed, DirectXPixelFormat::B8G8R8A8UIntNormalized, FRAMES_AHEAD, size)?;
                (self.press, self.easel) = (None, None);
                self.press = Some(self.press_for(size, self.rung)?);
                if let Some((_, rung)) = self.small.take() {
                    self.small = Some((self.press_for(size, rung)?, rung));
                }
                self.size = size;
            }
            return Ok(false);
        }
        let picture: ID3D11Texture2D =
            unsafe { frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()? };
        self.press.as_mut().context("nothing to draw on")?.draw(&picture)?;
        if let Some((small, _)) = &mut self.small {
            small.draw(&picture)?;
        }
        Ok(true)
    }

    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.press.as_mut().context("nothing to draw on")?.print(whole)
    }

    fn print_small(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        self.small.as_mut().context("nothing small to draw on")?.0.print(whole)
    }

    fn add_small(&mut self, rung: Option<Rung>) -> Result<()> {
        self.small = None;
        let Some(rung) = rung else { return Ok(()) };
        let mut small = self.press_for(self.size, rung)?;
        if let Some(press) = &self.press {
            small.keep(press)?;
        }
        self.small = Some((small, rung));
        Ok(())
    }

    fn tune(&mut self, smooth: bool, rung: Rung) -> Result<()> {
        (self.smooth, self.rung) = (smooth, rung);
        let before = self.press.take();
        let mut press = self.press_for(self.size, rung)?;
        if let Some(before) = before {
            press.keep(&before)?;
        }
        self.press = Some(press);
        Ok(())
    }

    fn glimpse(&mut self) -> Result<Option<Picture>> {
        let Some(press) = self.press.as_ref().filter(|press| press.is_drawn) else { return Ok(None) };
        if self.easel.is_none() {
            let (wide, tall) = (self.size.Width as u32, self.size.Height as u32);
            let (_, (across, down)) = fitted(wide as usize, tall as usize, SMALL);
            let onto = (across as u32, down as u32);
            self.easel = Some(Easel::new(&self.device, &press.from, (wide, tall), onto, ALL_LEVELS)?);
        }
        self.easel.as_ref().context("nothing to draw on")?.draw(&press.from, 0).map(Some)
    }

    fn can_fail(&self) -> bool {
        true
    }
}

impl Drop for Card {
    fn drop(&mut self) {
        self.session.Close().ok();
        self.pool.Close().ok();
    }
}

struct Press {
    video: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    plan: ID3D11VideoProcessorEnumerator,
    mixer: ID3D11VideoProcessor,
    from: ID3D11Texture2D,
    sheets: Vec<ID3D11Texture2D>,
    at: usize,
    is_drawn: bool,
    encoder: Encoder,
}

fn texture(device: &ID3D11Device, about: &D3D11_TEXTURE2D_DESC) -> Result<ID3D11Texture2D> {
    let mut texture = None;
    unsafe { device.CreateTexture2D(about, None, Some(&mut texture))? };
    texture.context("The graphics card has no room.")
}

impl Press {
    fn new(device: &ID3D11Device, (wide, tall): (u32, u32), smooth: bool, rung: Rung) -> Result<Self> {
        let (share, (across, down)) = fitted(wide as usize, tall as usize, rung.widest);
        let (across, down) = (across as u32, down as u32);
        let (video, context) = unsafe { (device.cast::<ID3D11VideoDevice>()?, device.GetImmediateContext()?.cast()?) };
        let context: ID3D11VideoContext = context;
        let pace = DXGI_RATIONAL { Numerator: rate(smooth), Denominator: 1 };
        let plan = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: pace,
            InputWidth: wide,
            InputHeight: tall,
            OutputFrameRate: pace,
            OutputWidth: across,
            OutputHeight: down,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let plan = unsafe { video.CreateVideoProcessorEnumerator(&plan)? };
        let mixer = unsafe { video.CreateVideoProcessor(&plan, 0)? };
        let covered = |side: u32, whole: u32| ((f64::from(side) / share).round() as u32).min(whole) as i32;
        let used = RECT { left: 0, top: 0, right: covered(across, wide), bottom: covered(down, tall) };
        unsafe {
            context.VideoProcessorSetStreamFrameFormat(&mixer, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            context.VideoProcessorSetStreamAutoProcessingMode(&mixer, 0, false);
            context.VideoProcessorSetStreamSourceRect(&mixer, 0, true, Some(&used));
            let levels = |bits| D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: bits };
            context.VideoProcessorSetStreamColorSpace(&mixer, 0, &levels(ALL_LEVELS));
            context.VideoProcessorSetOutputColorSpace(&mixer, &levels(VIDEO_LEVELS));
        }
        let sheet = D3D11_TEXTURE2D_DESC {
            Width: across,
            Height: down,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_NV12,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: (D3D11_BIND_RENDER_TARGET | D3D11_BIND_VIDEO_ENCODER).0 as u32,
            ..Default::default()
        };
        let sheets = (0..SHEETS).map(|_| texture(device, &sheet)).collect::<Result<_>>()?;
        let from = D3D11_TEXTURE2D_DESC {
            Width: wide,
            Height: tall,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..sheet
        };
        Ok(Self {
            from: texture(device, &from)?,
            encoder: Encoder::new(device, (across, down), smooth, rung.bitrate)?,
            video,
            context,
            plan,
            mixer,
            sheets,
            at: 0,
            is_drawn: false,
        })
    }

    fn keep(&mut self, before: &Self) -> Result<()> {
        if before.is_drawn {
            self.draw(&before.from)?;
        }
        Ok(())
    }

    fn draw(&mut self, picture: &ID3D11Texture2D) -> Result<()> {
        self.at = (self.at + 1) % SHEETS;
        let (mut seen, mut drawn) = (None, None);
        unsafe {
            self.context.cast::<ID3D11DeviceContext>()?.CopyResource(&self.from, picture);
            let from = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            self.video.CreateVideoProcessorInputView(&self.from, &self.plan, &from, Some(&mut seen))?;
            let onto = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            self.video.CreateVideoProcessorOutputView(&self.sheets[self.at], &self.plan, &onto, Some(&mut drawn))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(seen),
                ..Default::default()
            };
            let mixed = self.context.VideoProcessorBlt(
                &self.mixer,
                drawn.as_ref().context("nothing to draw on")?,
                0,
                slice::from_ref(&stream),
            );
            ManuallyDrop::drop(&mut stream.pInputSurface);
            mixed?;
        }
        self.is_drawn = true;
        Ok(())
    }

    fn print(&mut self, whole: bool) -> Result<Option<(Bytes, bool)>> {
        if !self.is_drawn {
            return Ok(None);
        }
        self.encoder.encode(&self.sheets[self.at], whole)
    }
}

struct Encoder {
    transform: IMFTransform,
    events: IMFMediaEventGenerator,
    settings: ICodecAPI,
    _manager: IMFDXGIDeviceManager,
    size: (u32, u32),
    rate: u32,
    wants: u32,
    has: u32,
    number: i64,
    missed: u32,
}

fn share(device: &ID3D11Device) -> Result<IMFDXGIDeviceManager> {
    let (mut token, mut manager) = (0, None);
    unsafe { MFCreateDXGIDeviceManager(&mut token, &mut manager)? };
    let manager = manager.context("The graphics card is not shared.")?;
    unsafe { manager.ResetDevice(device, token)? };
    Ok(manager)
}

fn offers(
    category: GUID,
    kind: MFT_ENUM_FLAG,
    takes: Option<*const MFT_REGISTER_TYPE_INFO>,
    gives: Option<*const MFT_REGISTER_TYPE_INFO>,
) -> Result<Vec<IMFActivate>> {
    let (mut found, mut count) = (null_mut(), 0);
    unsafe {
        MFTEnumEx(category, kind | MFT_ENUM_FLAG_SORTANDFILTER, takes, gives, &mut found, &mut count)?;
        ensure!(count > 0 && !found.is_null(), "The graphics card cannot do this.");
        let offers = slice::from_raw_parts_mut(found, count as usize).iter_mut().filter_map(Option::take).collect();
        CoTaskMemFree(Some(found as *const _));
        Ok(offers)
    }
}

fn choose(transform: &IMFTransform, wanted: &GUID) -> Result<()> {
    for n in 0.. {
        let kind = unsafe { transform.GetOutputAvailableType(0, n)? };
        if unsafe { kind.GetGUID(&MF_MT_SUBTYPE)? } == *wanted {
            unsafe { transform.SetOutputType(0, &kind, 0)? };
            break;
        }
    }
    Ok(())
}

fn sides(wide: u32, tall: u32) -> u64 {
    u64::from(wide) << 32 | u64::from(tall)
}

impl Encoder {
    fn new(device: &ID3D11Device, size: (u32, u32), smooth: bool, bitrate: u32) -> Result<Self> {
        let manager = share(device)?;
        let kind = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        for offer in offers(MFT_CATEGORY_VIDEO_ENCODER, MFT_ENUM_FLAG_HARDWARE, None, Some(&kind))? {
            match Self::set_up(&offer, manager.clone(), size, rate(smooth), bitrate) {
                Ok(encoder) => return Ok(encoder),
                Err(error) => log::info!("one encoder cannot be used: {error:#}"),
            }
        }
        bail!("No encoder of the graphics card can be used.")
    }

    fn set_up(
        offer: &IMFActivate,
        manager: IMFDXGIDeviceManager,
        (wide, tall): (u32, u32),
        rate: u32,
        bitrate: u32,
    ) -> Result<Self> {
        unsafe {
            let transform: IMFTransform = offer.ActivateObject()?;
            let attributes = transform.GetAttributes()?;
            attributes.SetUINT32(&MF_TRANSFORM_ASYNC_UNLOCK, 1)?;
            attributes.SetUINT32(&MF_LOW_LATENCY, 1).ok();
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            let settings: ICodecAPI = transform.cast()?;
            let wishes: [(GUID, VARIANT); 6] = [
                (CODECAPI_AVEncCommonRateControlMode, (eAVEncCommonRateControlMode_CBR.0 as u32).into()),
                (CODECAPI_AVEncCommonMeanBitRate, bitrate.into()),
                (CODECAPI_AVEncCommonBufferSize, (bitrate * LOWEST_DELAY_SECONDS).into()),
                (CODECAPI_AVEncMPVDefaultBPictureCount, 0_u32.into()),
                (CODECAPI_AVEncMPVGOPSize, (rate * 60).into()),
                (CODECAPI_AVLowLatencyMode, true.into()),
            ];
            for (wish, value) in &wishes {
                settings.SetValue(wish, value).ok();
            }
            let kind = |subtype: &GUID| -> Result<IMFMediaType> {
                let kind = MFCreateMediaType()?;
                kind.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
                kind.SetGUID(&MF_MT_SUBTYPE, subtype)?;
                kind.SetUINT64(&MF_MT_FRAME_SIZE, sides(wide, tall))?;
                kind.SetUINT64(&MF_MT_FRAME_RATE, sides(rate, 1))?;
                kind.SetUINT64(&MF_MT_PIXEL_ASPECT_RATIO, sides(1, 1))?;
                kind.SetUINT32(&MF_MT_INTERLACE_MODE, MFVideoInterlace_Progressive.0 as u32)?;
                kind.SetUINT32(&MF_MT_YUV_MATRIX, MFVideoTransferMatrix_BT601.0 as u32)?;
                kind.SetUINT32(&MF_MT_VIDEO_NOMINAL_RANGE, MFNominalRange_16_235.0 as u32)?;
                Ok(kind)
            };
            let printed = kind(&MFVideoFormat_H264)?;
            printed.SetUINT32(&MF_MT_AVG_BITRATE, bitrate)?;
            printed.SetUINT32(&MF_MT_MPEG2_PROFILE, eAVEncH264VProfile_Base.0 as u32)?;
            transform.SetOutputType(0, &printed, 0)?;
            transform.SetInputType(0, &kind(&MFVideoFormat_NV12)?, 0)?;
            let gives = transform.GetOutputStreamInfo(0)?.dwFlags;
            let own = (MFT_OUTPUT_STREAM_PROVIDES_SAMPLES.0 | MFT_OUTPUT_STREAM_CAN_PROVIDE_SAMPLES.0) as u32;
            ensure!(gives & own != 0, "It keeps no pictures of its own.");
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            let events = transform.cast()?;
            Ok(Self {
                transform,
                events,
                settings,
                _manager: manager,
                size: (wide, tall),
                rate,
                wants: 0,
                has: 0,
                number: 0,
                missed: 0,
            })
        }
    }

    fn wait(&mut self, is_enough: impl Fn(&Self) -> bool) -> Result<bool> {
        let began = Instant::now();
        while !is_enough(self) {
            match unsafe { self.events.GetEvent(MF_EVENT_FLAG_NO_WAIT) } {
                Ok(event) => {
                    unsafe { event.GetStatus()?.ok()? };
                    let kind = MF_EVENT_TYPE(unsafe { event.GetType()? } as i32);
                    self.wants += u32::from(kind == METransformNeedInput);
                    self.has += u32::from(kind == METransformHaveOutput);
                }
                Err(error) if error.code() == MF_E_NO_EVENTS_AVAILABLE => {
                    if began.elapsed() > PATIENCE {
                        return Ok(false);
                    }
                    std::thread::sleep(Duration::from_micros(500));
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(true)
    }

    fn encode(&mut self, picture: &ID3D11Texture2D, whole: bool) -> Result<Option<(Bytes, bool)>> {
        if self.wait(|encoder| encoder.wants > 0)? {
            self.give(picture, whole)?;
        }
        while self.wait(|encoder| encoder.has > 0)? {
            self.has -= 1;
            if let Some(printed) = self.take()? {
                self.missed = 0;
                return Ok(Some(printed));
            }
        }
        self.missed += 1;
        ensure!(self.missed < MOST_MISSED, "The graphics card does not answer.");
        Ok(None)
    }

    fn give(&mut self, picture: &ID3D11Texture2D, whole: bool) -> Result<()> {
        let (wide, tall) = self.size;
        let lasts = TICKS / i64::from(self.rate);
        unsafe {
            if whole {
                self.settings.SetValue(&CODECAPI_AVEncVideoForceKeyFrame, &1_u32.into())?;
            }
            let buffer = MFCreateDXGISurfaceBuffer(&ID3D11Texture2D::IID, picture, 0, false)?;
            buffer.SetCurrentLength(wide * tall * 3 / 2)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.number * lasts)?;
            sample.SetSampleDuration(lasts)?;
            self.transform.ProcessInput(0, &sample, 0)?;
        }
        self.wants -= 1;
        self.number += 1;
        Ok(())
    }

    fn take(&mut self) -> Result<Option<(Bytes, bool)>> {
        let mut taken = [MFT_OUTPUT_DATA_BUFFER::default()];
        let mut status = 0;
        let went = unsafe { self.transform.ProcessOutput(0, &mut taken, &mut status) };
        let [taken] = taken;
        let sample = ManuallyDrop::into_inner(taken.pSample);
        drop(ManuallyDrop::into_inner(taken.pEvents));
        match went {
            Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                unsafe {
                    let kind = self.transform.GetOutputAvailableType(0, 0)?;
                    self.transform.SetOutputType(0, &kind, 0)?;
                }
                return Ok(None);
            }
            went => went?,
        }
        let sample = sample.context("The graphics card gave nothing.")?;
        let whole = unsafe { sample.GetUINT32(&MFSampleExtension_CleanPoint) }.is_ok_and(|clean| clean != 0);
        let mut printed = Vec::new();
        unsafe {
            let buffer = sample.ConvertToContiguousBuffer()?;
            let (mut bytes, mut length) = (null_mut(), 0);
            buffer.Lock(&mut bytes, None, Some(&mut length))?;
            printed.extend_from_slice(slice::from_raw_parts(bytes, length as usize));
            buffer.Unlock()?;
        }
        if whole && !has_parameters(&printed) {
            printed.splice(0..0, self.parameters()?);
        }
        Ok(Some((printed.into(), whole)))
    }

    fn parameters(&self) -> Result<Vec<u8>> {
        unsafe {
            let kind = self.transform.GetOutputCurrentType(0)?;
            let mut parameters = vec![0; kind.GetBlobSize(&MF_MT_MPEG_SEQUENCE_HEADER)? as usize];
            kind.GetBlob(&MF_MT_MPEG_SEQUENCE_HEADER, &mut parameters, None)?;
            Ok(parameters)
        }
    }
}

impl Drop for Encoder {
    fn drop(&mut self) {
        unsafe {
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0).ok();
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0).ok();
            self.transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0).ok();
            if let Ok(closes) = self.transform.cast::<IMFShutdown>() {
                closes.Shutdown().ok();
            }
        }
    }
}

fn has_parameters(printed: &[u8]) -> bool {
    printed.windows(5).take(256).any(|part| part[1..4] == BEGINS[1..] && part[4] & 31 == PARAMETERS)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::screen::decode;
    use openh264::decoder::Decoder;

    pub(super) fn painted(device: &ID3D11Device, (wide, tall): (u32, u32), shift: usize) -> ID3D11Texture2D {
        let pixel = |n: usize| {
            let across = (n % wide as usize + shift) % wide as usize;
            if across < wide as usize / 2 { [30, 40, 220, 255] } else { [200, 60, 20, 255] }
        };
        let pixels: Vec<u8> = (0..(wide * tall) as usize).flat_map(pixel).collect();
        let about = D3D11_TEXTURE2D_DESC {
            Width: wide,
            Height: tall,
            MipLevels: 1,
            ArraySize: 1,
            Format: windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let data =
            D3D11_SUBRESOURCE_DATA { pSysMem: pixels.as_ptr() as *const _, SysMemPitch: wide * 4, SysMemSlicePitch: 0 };
        let mut texture = None;
        unsafe { device.CreateTexture2D(&about, Some(&data), Some(&mut texture)).unwrap() };
        texture.unwrap()
    }

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_keeps_colours_and_is_quick() {
        started().unwrap();
        let device = device().unwrap();
        for (size, smooth, rung) in [
            ((1920, 1080), true, Rung { widest: 1920, bitrate: 12_000_000 }),
            ((2560, 1440), false, Rung { widest: 2560, bitrate: 12_000_000 }),
            ((1919, 1079), true, Rung { widest: 1280, bitrate: 4_000_000 }),
        ] {
            let mut press = Press::new(&device, size, smooth, rung).unwrap();
            let mut decoder = Decoder::new().unwrap();
            let pictures: Vec<_> = (0..8).map(|n| painted(&device, size, n * 16)).collect();
            let (mut spent, mut bytes, mut shown, mut wholes) = (Duration::ZERO, 0, None, 0);
            for n in 0..120 {
                let began = Instant::now();
                press.draw(&pictures[if n < 90 { n % 8 } else { 0 }]).unwrap();
                let printed = press.print(n == 0 || n == 60).unwrap();
                spent += began.elapsed();
                let Some((printed, whole)) = printed else { continue };
                wholes += u32::from(whole);
                bytes += printed.len();
                shown = decode(&mut decoder, &printed, true).unwrap().or(shown);
            }
            let shown = shown.unwrap();
            println!("{}x{}: {:?} each, {bytes} bytes, {wholes} whole", shown.width, shown.height, spent / 120);
            let near = |share: f64, wanted: [u8; 3]| {
                let at = (shown.height / 2 * shown.width) as usize + (f64::from(shown.width) * share) as usize;
                let seen = &shown.bgra[at * 4..at * 4 + 3];
                assert!(seen.iter().zip(wanted).all(|(a, b)| a.abs_diff(b) < 14), "{seen:?} for {wanted:?}");
            };
            near(0.2, [30, 40, 220]);
            near(0.8, [200, 60, 20]);
            assert!(wholes >= 2);
        }
    }

    #[test]
    #[ignore = "needs a graphics card and a screen"]
    fn a_screen_is_seen() {
        let monitor = xcap::Monitor::all().unwrap().remove(0).id().unwrap();
        let rung = Rung { widest: 1920, bitrate: 12_000_000 };
        let mut card = Card::open(What::Screen(monitor), true, rung).unwrap();
        let mut decoder = Decoder::new().unwrap();
        let (mut seen, mut shown, mut spent) = (0, 0, Duration::ZERO);
        let began = Instant::now();
        while began.elapsed() < Duration::from_secs(4) {
            seen += u32::from(card.look().unwrap());
            let before = Instant::now();
            let Some((printed, _)) = card.print(shown == 0).unwrap() else { continue };
            spent += before.elapsed();
            decode(&mut decoder, &printed, true).unwrap();
            shown += 1;
        }
        println!("{seen} seen, {shown} printed, {:?} each", spent / shown.max(1));
        card.tune(false, Rung { widest: 1280, bitrate: 2_000_000 }).unwrap();
        assert!(shown > 0 && card.print(true).unwrap().is_some());
        card.add_small(Some(Rung { widest: 480, bitrate: 250_000 })).unwrap();
        let (small, _) = card.print_small(true).unwrap().unwrap();
        assert_eq!(decode(&mut Decoder::new().unwrap(), &small, true).unwrap().unwrap().width, 480);
        assert_eq!(card.glimpse().unwrap().unwrap().width, 480);
    }
}
