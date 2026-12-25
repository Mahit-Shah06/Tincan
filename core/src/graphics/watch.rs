use super::{ALL_LEVELS, VIDEO_LEVELS, choose, offers, share, started, texture};
use crate::screen::Picture;
use anyhow::{Context, Result, bail, ensure};
use std::{mem::ManuallyDrop, ptr::null_mut, slice};
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct3D11::*,
            Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_RATIONAL, DXGI_SAMPLE_DESC},
        },
        Media::MediaFoundation::*,
        System::Variant::VARIANT,
    },
    core::Interface,
};

const LASTS: i64 = 166_667;
const MOST_CHANGES: usize = 4;

pub struct Reader {
    transform: IMFTransform,
    device: ID3D11Device,
    _manager: IMFDXGIDeviceManager,
    easel: Option<Easel>,
    number: i64,
}

impl Reader {
    pub fn new() -> Result<Self> {
        started()?;
        let device = super::device()?;
        let manager = share(&device)?;
        let takes = MFT_REGISTER_TYPE_INFO { guidMajorType: MFMediaType_Video, guidSubtype: MFVideoFormat_H264 };
        for offer in offers(MFT_CATEGORY_VIDEO_DECODER, MFT_ENUM_FLAG_SYNCMFT, Some(&takes), None)? {
            match Self::set_up(&offer, &manager) {
                Ok(transform) => return Ok(Self { transform, device, _manager: manager, easel: None, number: 0 }),
                Err(error) => log::info!("one decoder cannot be used: {error:#}"),
            }
        }
        bail!("No decoder of the graphics card can be used.")
    }

    fn set_up(offer: &IMFActivate, manager: &IMFDXGIDeviceManager) -> Result<IMFTransform> {
        unsafe {
            let transform: IMFTransform = offer.ActivateObject()?;
            let attributes = transform.GetAttributes()?;
            ensure!(
                attributes.GetUINT32(&MF_SA_D3D11_AWARE).is_ok_and(|aware| aware != 0),
                "It knows no graphics card."
            );
            attributes.SetUINT32(&MF_LOW_LATENCY, 1).ok();
            if let Ok(settings) = transform.cast::<ICodecAPI>() {
                settings.SetValue(&CODECAPI_AVLowLatencyMode, &VARIANT::from(true)).ok();
            }
            transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, manager.as_raw() as usize)?;
            let takes = MFCreateMediaType()?;
            takes.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Video)?;
            takes.SetGUID(&MF_MT_SUBTYPE, &MFVideoFormat_H264)?;
            transform.SetInputType(0, &takes, 0)?;
            choose(&transform, &MFVideoFormat_NV12)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_BEGIN_STREAMING, 0)?;
            transform.ProcessMessage(MFT_MESSAGE_NOTIFY_START_OF_STREAM, 0)?;
            Ok(transform)
        }
    }

    pub fn read(&mut self, frame: &[u8], wanted: bool) -> Result<Option<Picture>> {
        let sample = self.wrap(frame)?;
        let mut last = None;
        if let Err(error) = unsafe { self.transform.ProcessInput(0, &sample, 0) } {
            if error.code() != MF_E_NOTACCEPTING {
                return Err(error.into());
            }
            while let Some(next) = self.take()? {
                last = Some(next);
            }
            unsafe { self.transform.ProcessInput(0, &sample, 0)? };
        }
        while let Some(next) = self.take()? {
            last = Some(next);
        }
        last.filter(|_| wanted).map(|sample| self.picture(&sample)).transpose()
    }

    fn wrap(&mut self, frame: &[u8]) -> Result<IMFSample> {
        self.number += 1;
        unsafe {
            let buffer = MFCreateMemoryBuffer(frame.len() as u32)?;
            let mut bytes = null_mut();
            buffer.Lock(&mut bytes, None, None)?;
            bytes.copy_from_nonoverlapping(frame.as_ptr(), frame.len());
            buffer.Unlock()?;
            buffer.SetCurrentLength(frame.len() as u32)?;
            let sample = MFCreateSample()?;
            sample.AddBuffer(&buffer)?;
            sample.SetSampleTime(self.number * LASTS)?;
            sample.SetSampleDuration(LASTS)?;
            Ok(sample)
        }
    }

    fn take(&mut self) -> Result<Option<IMFSample>> {
        for _ in 0..MOST_CHANGES {
            let (mut taken, mut status) = ([MFT_OUTPUT_DATA_BUFFER::default()], 0);
            let went = unsafe { self.transform.ProcessOutput(0, &mut taken, &mut status) };
            let [taken] = taken;
            let sample = ManuallyDrop::into_inner(taken.pSample);
            drop(ManuallyDrop::into_inner(taken.pEvents));
            match went {
                Ok(()) => return Ok(sample),
                Err(error) if error.code() == MF_E_TRANSFORM_NEED_MORE_INPUT => return Ok(None),
                Err(error) if error.code() == MF_E_TRANSFORM_STREAM_CHANGE => {
                    choose(&self.transform, &MFVideoFormat_NV12)?;
                    self.easel = None;
                }
                Err(error) => return Err(error.into()),
            }
        }
        bail!("The picture changes without an end.")
    }

    fn picture(&mut self, sample: &IMFSample) -> Result<Picture> {
        let mut from: Option<ID3D11Texture2D> = None;
        let layer = unsafe {
            let buffer: IMFDXGIBuffer = sample.GetBufferByIndex(0)?.cast()?;
            buffer.GetResource(&ID3D11Texture2D::IID, &mut from as *mut _ as *mut _)?;
            buffer.GetSubresourceIndex()?
        };
        let from = from.context("The graphics card gave no picture.")?;
        if self.easel.is_none() {
            let size = self.size()?;
            self.easel = Some(Easel::new(&self.device, &from, size, size, VIDEO_LEVELS)?);
        }
        self.easel.as_ref().context("nothing to draw on")?.draw(&from, layer)
    }

    fn size(&self) -> Result<(u32, u32)> {
        unsafe {
            let kind = self.transform.GetOutputCurrentType(0)?;
            let mut area = [0; size_of::<MFVideoArea>()];
            if kind.GetBlob(&MF_MT_MINIMUM_DISPLAY_APERTURE, &mut area, None).is_ok() {
                let side = |at: usize| u32::from_le_bytes([area[at], area[at + 1], area[at + 2], area[at + 3]]);
                return Ok((side(8), side(12)));
            }
            let sides = kind.GetUINT64(&MF_MT_FRAME_SIZE)?;
            Ok(((sides >> 32) as u32, sides as u32))
        }
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        unsafe {
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_OF_STREAM, 0).ok();
            self.transform.ProcessMessage(MFT_MESSAGE_NOTIFY_END_STREAMING, 0).ok();
            self.transform.ProcessMessage(MFT_MESSAGE_SET_D3D_MANAGER, 0).ok();
        }
    }
}

pub(super) struct Easel {
    video: ID3D11VideoDevice,
    context: ID3D11VideoContext,
    plan: ID3D11VideoProcessorEnumerator,
    mixer: ID3D11VideoProcessor,
    sheet: ID3D11Texture2D,
    copy: ID3D11Texture2D,
    size: (u32, u32),
}

impl Easel {
    pub(super) fn new(
        device: &ID3D11Device,
        from: &ID3D11Texture2D,
        used: (u32, u32),
        (wide, tall): (u32, u32),
        has: u32,
    ) -> Result<Self> {
        let mut whole = D3D11_TEXTURE2D_DESC::default();
        unsafe { from.GetDesc(&mut whole) };
        ensure!(used.0 > 0 && used.1 > 0, "The picture has no size.");
        ensure!(used.0 <= whole.Width && used.1 <= whole.Height, "The picture is cut off.");
        let (video, context) = unsafe { (device.cast::<ID3D11VideoDevice>()?, device.GetImmediateContext()?.cast()?) };
        let context: ID3D11VideoContext = context;
        let pace = DXGI_RATIONAL { Numerator: 60, Denominator: 1 };
        let plan = D3D11_VIDEO_PROCESSOR_CONTENT_DESC {
            InputFrameFormat: D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE,
            InputFrameRate: pace,
            InputWidth: whole.Width,
            InputHeight: whole.Height,
            OutputFrameRate: pace,
            OutputWidth: wide,
            OutputHeight: tall,
            Usage: D3D11_VIDEO_USAGE_OPTIMAL_SPEED,
        };
        let plan = unsafe { video.CreateVideoProcessorEnumerator(&plan)? };
        let mixer = unsafe { video.CreateVideoProcessor(&plan, 0)? };
        let used = RECT { left: 0, top: 0, right: used.0 as i32, bottom: used.1 as i32 };
        unsafe {
            context.VideoProcessorSetStreamFrameFormat(&mixer, 0, D3D11_VIDEO_FRAME_FORMAT_PROGRESSIVE);
            context.VideoProcessorSetStreamAutoProcessingMode(&mixer, 0, false);
            context.VideoProcessorSetStreamSourceRect(&mixer, 0, true, Some(&used));
            let levels = |bits| D3D11_VIDEO_PROCESSOR_COLOR_SPACE { _bitfield: bits };
            context.VideoProcessorSetStreamColorSpace(&mixer, 0, &levels(has));
            context.VideoProcessorSetOutputColorSpace(&mixer, &levels(ALL_LEVELS));
        }
        let sheet = D3D11_TEXTURE2D_DESC {
            Width: wide,
            Height: tall,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            Usage: D3D11_USAGE_DEFAULT,
            BindFlags: D3D11_BIND_RENDER_TARGET.0 as u32,
            ..Default::default()
        };
        let copy = D3D11_TEXTURE2D_DESC {
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            ..sheet
        };
        let (sheet, copy) = (texture(device, &sheet)?, texture(device, &copy)?);
        Ok(Self { video, context, plan, mixer, sheet, copy, size: (wide, tall) })
    }

    pub(super) fn draw(&self, from: &ID3D11Texture2D, layer: u32) -> Result<Picture> {
        let (mut seen, mut drawn) = (None, None);
        let (wide, tall) = (self.size.0 as usize * 4, self.size.1 as usize);
        let mut bgra = Vec::with_capacity(wide * tall);
        unsafe {
            let about = D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC {
                ViewDimension: D3D11_VPIV_DIMENSION_TEXTURE2D,
                Anonymous: D3D11_VIDEO_PROCESSOR_INPUT_VIEW_DESC_0 {
                    Texture2D: D3D11_TEX2D_VPIV { MipSlice: 0, ArraySlice: layer },
                },
                ..Default::default()
            };
            self.video.CreateVideoProcessorInputView(from, &self.plan, &about, Some(&mut seen))?;
            let onto = D3D11_VIDEO_PROCESSOR_OUTPUT_VIEW_DESC {
                ViewDimension: D3D11_VPOV_DIMENSION_TEXTURE2D,
                ..Default::default()
            };
            self.video.CreateVideoProcessorOutputView(&self.sheet, &self.plan, &onto, Some(&mut drawn))?;
            let mut stream = D3D11_VIDEO_PROCESSOR_STREAM {
                Enable: true.into(),
                pInputSurface: ManuallyDrop::new(seen),
                ..Default::default()
            };
            let drawn = drawn.as_ref().context("nothing to draw on");
            let mixed = drawn.and_then(|drawn| {
                Ok(self.context.VideoProcessorBlt(&self.mixer, drawn, 0, slice::from_ref(&stream))?)
            });
            ManuallyDrop::drop(&mut stream.pInputSurface);
            mixed?;
            let context: ID3D11DeviceContext = self.context.cast()?;
            context.CopyResource(&self.copy, &self.sheet);
            let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
            context.Map(&self.copy, 0, D3D11_MAP_READ, 0, Some(&mut mapped))?;
            for row in 0..tall {
                let row = (mapped.pData as *const u8).add(row * mapped.RowPitch as usize);
                bgra.extend_from_slice(slice::from_raw_parts(row, wide));
            }
            context.Unmap(&self.copy, 0);
        }
        Ok(Picture { width: self.size.0, height: self.size.1, bgra })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        graphics::{Press, device, tests::painted},
        screen::Rung,
    };
    use std::time::{Duration, Instant};

    #[test]
    #[ignore = "needs a graphics card"]
    fn the_card_shows_what_it_printed() {
        started().unwrap();
        let device = device().unwrap();
        for (size, wanted) in [((1920, 1080), (1920, 1080)), ((2560, 1440), (2560, 1440)), ((1366, 768), (1366, 768))] {
            let mut press = Press::new(&device, size, Rung { widest: 2560, bitrate: 12_000_000, pace: 60 }).unwrap();
            let mut reader = Reader::new().unwrap();
            let picture = painted(&device, size, 0);
            let (mut shown, mut spent, mut count) = (None, Duration::ZERO, 0);
            for n in 0..60 {
                press.draw(&picture).unwrap();
                let Some((printed, _)) = press.print(n == 0).unwrap() else { continue };
                let began = Instant::now();
                let read = reader.read(&printed, true).unwrap();
                (spent, count) = (spent + began.elapsed(), count + 1);
                shown = read.or(shown);
            }
            let shown = shown.unwrap();
            println!("{}x{}: {:?} each", shown.width, shown.height, spent / count);
            assert_eq!((shown.width, shown.height), wanted);
            for (share, wanted) in [(0.2, [30, 40, 220]), (0.8, [200, 60, 20])] {
                let at = (shown.height / 2 * shown.width) as usize + (f64::from(shown.width) * share) as usize;
                let seen = &shown.bgra[at * 4..at * 4 + 3];
                assert!(seen.iter().zip(wanted).all(|(a, b): (&u8, u8)| a.abs_diff(b) < 14), "{seen:?} for {wanted:?}");
            }
        }
    }
}
