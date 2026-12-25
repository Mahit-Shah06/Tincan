use anyhow::{Context, Result, ensure};
use libloading::Library;
use std::{
    ffi::{CStr, c_char, c_int, c_uint, c_void},
    ptr::null_mut,
};

pub type Id = c_uint;
pub type Display = *mut c_void;

pub const NOTHING: Id = u32::MAX;
pub const PROFILE_NONE: c_int = -1;
pub const PROFILE_H264: c_int = 13;
pub const ENTRY_ENCODE: c_int = 6;
pub const ENTRY_VIDEO: c_int = 10;
pub const ATTRIBUTE_FORMAT: c_int = 0;
pub const ATTRIBUTE_RATE: c_int = 5;
pub const ATTRIBUTE_HEADERS: c_int = 10;
pub const HEADERS: u32 = 7;
pub const HEADER_SEQUENCE: u32 = 1;
pub const HEADER_PICTURE: u32 = 2;
pub const HEADER_SLICE: u32 = 3;
pub const RATE_CONSTANT: u32 = 2;
pub const RATE_VARIABLE: u32 = 4;
pub const FORMAT_YUV420: u32 = 1;
pub const FORMAT_RGB32: u32 = 0x20000;
pub const RGBX: u32 = 0x5842_4752;
pub const NV12: u32 = 0x3231_564E;
pub const PROGRESSIVE: c_int = 1;
pub const SLICES: c_int = 24;
pub const PICTURE: c_int = 23;
pub const SEQUENCE: c_int = 22;
pub const CODED: c_int = 21;
pub const HEADER: c_int = 25;
pub const HEADER_BYTES: c_int = 26;
pub const MISC: c_int = 27;
pub const PIPELINE: c_int = 41;
pub const MISC_PACE: u32 = 0;
pub const MISC_RATE: u32 = 1;
pub const MISC_BUFFER: u32 = 5;
pub const COLOURS_BT601: c_int = 1;
pub const REDUCED: u8 = 1;
pub const FULL: u8 = 2;
pub const UNUSED: u32 = 1;
pub const SHORT_TERM: u32 = 8;
pub const OVERFLOWED: u32 = 0x200;
const PIXEL_FORMAT: c_int = 1;
const SETTABLE: u32 = 2;
const INTEGER: c_int = 1;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Attribute {
    pub kind: c_int,
    pub value: u32,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct SurfaceAttribute {
    pub kind: c_int,
    pub flags: u32,
    pub value_kind: c_int,
    pub value: u64,
}

impl SurfaceAttribute {
    pub fn pixels(fourcc: u32) -> Self {
        Self { kind: PIXEL_FORMAT, flags: SETTABLE, value_kind: INTEGER, value: u64::from(fourcc) }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct ImageFormat {
    pub fourcc: u32,
    pub byte_order: u32,
    pub bits_per_pixel: u32,
    pub depth: u32,
    pub red: u32,
    pub green: u32,
    pub blue: u32,
    pub alpha: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Image {
    pub id: Id,
    pub format: ImageFormat,
    pub buffer: Id,
    pub width: u16,
    pub height: u16,
    pub data_size: u32,
    pub planes: u32,
    pub pitches: [u32; 3],
    pub offsets: [u32; 3],
    pub palette_entries: i32,
    pub entry_bytes: i32,
    pub component_order: [i8; 4],
    pub reserved: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Region {
    pub x: i16,
    pub y: i16,
    pub width: u16,
    pub height: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Colours {
    pub chroma_location: u8,
    pub range: u8,
    pub primaries: u8,
    pub transfer: u8,
    pub matrix: u8,
    pub reserved: [u8; 3],
}

#[repr(C)]
pub struct Pipeline {
    pub surface: Id,
    pub surface_region: *const Region,
    pub surface_colours: c_int,
    pub output_region: *const Region,
    pub background: u32,
    pub output_colours: c_int,
    pub pipeline_flags: u32,
    pub filter_flags: u32,
    pub filters: *mut Id,
    pub filter_count: u32,
    pub forward: *mut Id,
    pub forward_count: u32,
    pub backward: *mut Id,
    pub backward_count: u32,
    pub rotation: u32,
    pub blend: *const c_void,
    pub mirror: u32,
    pub more_outputs: *mut Id,
    pub more_output_count: u32,
    pub input_flag: u32,
    pub output_flag: u32,
    pub input: Colours,
    pub output: Colours,
    pub mode: c_int,
    pub metadata: *mut c_void,
    pub reserved: [u32; 16],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Reference {
    pub surface: Id,
    pub frame: u32,
    pub flags: u32,
    pub top: i32,
    pub bottom: i32,
    pub reserved: [u32; 4],
}

impl Reference {
    pub const NONE: Self = Self { surface: NOTHING, frame: 0, flags: UNUSED, top: 0, bottom: 0, reserved: [0; 4] };

    pub fn new(surface: Id, frame: u32, order: i32) -> Self {
        Self { surface, frame, flags: SHORT_TERM, top: order, bottom: order, reserved: [0; 4] }
    }
}

#[repr(C)]
pub struct Sequence {
    pub id: u8,
    pub level: u8,
    pub intra_period: u32,
    pub idr_period: u32,
    pub ip_period: u32,
    pub bitrate: u32,
    pub references: u32,
    pub wide: u16,
    pub tall: u16,
    pub fields: u32,
    pub luma_depth: u8,
    pub chroma_depth: u8,
    pub order_cycle: u8,
    pub order_offsets: [i32; 2],
    pub order_frames: [i32; 256],
    pub crops: u8,
    pub crop_left: u32,
    pub crop_right: u32,
    pub crop_top: u32,
    pub crop_bottom: u32,
    pub describes: u8,
    pub description: u32,
    pub aspect: u8,
    pub aspect_wide: u32,
    pub aspect_tall: u32,
    pub tick: u32,
    pub time_scale: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct PictureParameters {
    pub current: Reference,
    pub references: [Reference; 16],
    pub coded: Id,
    pub id: u8,
    pub sequence: u8,
    pub last: u8,
    pub frame: u16,
    pub quantizer: u8,
    pub more_forward: u8,
    pub more_backward: u8,
    pub chroma_offset: i8,
    pub second_chroma_offset: i8,
    pub fields: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Slice {
    pub first: u32,
    pub blocks: u32,
    pub block_info: Id,
    pub kind: u8,
    pub picture: u8,
    pub idr: u16,
    pub order: u16,
    pub order_bottom: i32,
    pub order_delta: [i32; 2],
    pub direct: u8,
    pub overrides: u8,
    pub more_forward: u8,
    pub more_backward: u8,
    pub forward: [Reference; 32],
    pub backward: [Reference; 32],
    pub weights: Weights,
    pub cabac: u8,
    pub quantizer: i8,
    pub deblocking: u8,
    pub alpha: i8,
    pub beta: i8,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Weights {
    pub denominators: [u8; 2],
    pub luma_forward: u8,
    pub luma_forward_weights: [[i16; 32]; 2],
    pub chroma_forward: u8,
    pub chroma_forward_weights: [[i16; 64]; 2],
    pub luma_backward: u8,
    pub luma_backward_weights: [[i16; 32]; 2],
    pub chroma_backward: u8,
    pub chroma_backward_weights: [[i16; 64]; 2],
}

#[repr(C)]
pub struct Rate {
    pub kind: u32,
    pub bitrate: u32,
    pub percentage: u32,
    pub window: u32,
    pub first_quantizer: u32,
    pub least_quantizer: u32,
    pub unit: u32,
    pub flags: u32,
    pub quality: u32,
    pub most_quantizer: u32,
    pub factor: u32,
    pub frame_size: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Heading {
    pub kind: u32,
    pub bits: u32,
    pub escaped: u8,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Pace {
    pub kind: u32,
    pub pace: u32,
    pub flags: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Buffered {
    pub kind: u32,
    pub first: u32,
    pub size: u32,
    pub reserved: [u32; 4],
}

#[repr(C)]
pub struct Segment {
    pub size: u32,
    pub bit_offset: u32,
    pub status: u32,
    pub reserved: u32,
    pub bytes: *const u8,
    pub next: *const Segment,
    pub more: [u32; 4],
}

macro_rules! calls {
    ($($name:ident = $symbol:literal: fn($($kind:ty),*) -> $gives:ty;)*) => {
        pub struct Calls {
            $(pub $name: unsafe extern "C" fn($($kind),*) -> $gives,)*
            open: unsafe extern "C" fn(c_int) -> Display,
            _libraries: [Library; 2],
        }

        impl Calls {
            pub fn load() -> Result<Self> {
                unsafe {
                    let va = Library::new("libva.so.2").context("libva is not installed")?;
                    let drm = Library::new("libva-drm.so.2").context("libva-drm is not installed")?;
                    Ok(Self {
                        $($name: *va.get(concat!($symbol, "\0").as_bytes())?,)*
                        open: *drm.get(b"vaGetDisplayDRM\0")?,
                        _libraries: [va, drm],
                    })
                }
            }
        }
    };
}

type Told = Option<unsafe extern "C" fn(*mut c_void, *const c_char)>;

calls! {
    begin = "vaInitialize": fn(Display, *mut c_int, *mut c_int) -> c_int;
    end = "vaTerminate": fn(Display) -> c_int;
    explain = "vaErrorStr": fn(c_int) -> *const c_char;
    tell_news = "vaSetInfoCallback": fn(Display, Told, *mut c_void) -> Told;
    tell_errors = "vaSetErrorCallback": fn(Display, Told, *mut c_void) -> Told;
    attributes = "vaGetConfigAttributes": fn(Display, c_int, c_int, *mut Attribute, c_int) -> c_int;
    create_config = "vaCreateConfig": fn(Display, c_int, c_int, *mut Attribute, c_int, *mut Id) -> c_int;
    destroy_config = "vaDestroyConfig": fn(Display, Id) -> c_int;
    create_surfaces = "vaCreateSurfaces":
        fn(Display, c_uint, c_uint, c_uint, *mut Id, c_uint, *mut SurfaceAttribute, c_uint) -> c_int;
    destroy_surfaces = "vaDestroySurfaces": fn(Display, *mut Id, c_int) -> c_int;
    create_context = "vaCreateContext": fn(Display, Id, c_int, c_int, c_int, *mut Id, c_int, *mut Id) -> c_int;
    destroy_context = "vaDestroyContext": fn(Display, Id) -> c_int;
    create_buffer = "vaCreateBuffer": fn(Display, Id, c_int, c_uint, c_uint, *mut c_void, *mut Id) -> c_int;
    destroy_buffer = "vaDestroyBuffer": fn(Display, Id) -> c_int;
    map = "vaMapBuffer": fn(Display, Id, *mut *mut c_void) -> c_int;
    unmap = "vaUnmapBuffer": fn(Display, Id) -> c_int;
    begin_picture = "vaBeginPicture": fn(Display, Id, Id) -> c_int;
    render_picture = "vaRenderPicture": fn(Display, Id, *mut Id, c_int) -> c_int;
    end_picture = "vaEndPicture": fn(Display, Id) -> c_int;
    sync = "vaSyncSurface": fn(Display, Id) -> c_int;
    create_image = "vaCreateImage": fn(Display, *mut ImageFormat, c_int, c_int, *mut Image) -> c_int;
    destroy_image = "vaDestroyImage": fn(Display, Id) -> c_int;
    put_image = "vaPutImage":
        fn(Display, Id, Id, c_int, c_int, c_uint, c_uint, c_int, c_int, c_uint, c_uint) -> c_int;
}

impl Calls {
    pub fn check(&self, status: c_int) -> Result<()> {
        if status != 0 {
            let why = unsafe { CStr::from_ptr((self.explain)(status)) };
            anyhow::bail!("{}", why.to_string_lossy());
        }
        Ok(())
    }

    pub fn display(&self, card: c_int) -> Result<Display> {
        unsafe {
            let display = (self.open)(card);
            ensure!(!display.is_null(), "it does not open");
            (self.tell_news)(display, None, null_mut());
            (self.tell_errors)(display, None, null_mut());
            self.check((self.begin)(display, &mut 0, &mut 0))?;
            Ok(display)
        }
    }
}

pub fn blank<T>() -> T {
    unsafe { std::mem::zeroed() }
}
