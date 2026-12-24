use crate::stitch::{self, felt};
use gpui::{App, Global, Hsla, WindowAppearance, rgb};
use tincan_core::EndpointId;

#[derive(Clone, Copy, PartialEq)]
pub struct Palette {
    pub ground: Hsla,
    pub paper: Hsla,
    pub sunk: Hsla,
    pub ink: Hsla,
    pub soft: Hsla,
    pub thread: Hsla,
    pub fibre: Hsla,
    pub on_thread: Hsla,
    pub good: Hsla,
    pub dozing: Hsla,
    pub tin: Hsla,
    pub on_tin: Hsla,
    pub stage: Hsla,
    pub dark: bool,
}

impl Global for Palette {}

#[derive(Clone, Copy)]
pub struct Paint {
    pub fill: Hsla,
    pub trim: Hsla,
    pub ink: Hsla,
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn light() -> Palette {
    Palette {
        ground: color(0xFAE086),
        paper: color(0xFCFBFF),
        sunk: color(0xE4E2F2),
        ink: color(0x14204A),
        soft: color(0x5A5474),
        thread: color(0xD42A2E),
        fibre: color(0xFF9A86),
        on_thread: color(0xFFFFFF),
        good: color(0x1A683E),
        dozing: color(0xA85F00),
        tin: color(0x1D3F94),
        on_tin: color(0xFFF1BE),
        stage: color(0x0B0F24),
        dark: false,
    }
}

fn dark() -> Palette {
    Palette {
        ground: color(0x202B5B),
        paper: color(0x2F3D78),
        sunk: color(0x18214A),
        ink: color(0xFFEFBC),
        soft: color(0xB9C0E6),
        thread: color(0xF2483F),
        fibre: color(0xFFA899),
        on_thread: color(0xFFFFFF),
        good: color(0x93DE97),
        dozing: color(0xFFC04D),
        tin: color(0x0E1535),
        on_tin: color(0xFFEFBC),
        stage: color(0x060918),
        dark: true,
    }
}

pub fn night() -> Palette {
    dark()
}

pub fn palette(cx: &App) -> Palette {
    *cx.global::<Palette>()
}

pub fn follow_system(system: WindowAppearance, cx: &mut App) {
    let asked = std::env::var("TINCAN_LOOK").ok();
    let is_dark = match asked.as_deref() {
        Some(look) => look == "dark",
        None => matches!(system, WindowAppearance::Dark | WindowAppearance::VibrantDark),
    };
    #[cfg(target_os = "android")]
    crate::android::system_bars(is_dark);
    cx.set_global(if is_dark { dark() } else { light() });
}

pub fn paint(id: EndpointId) -> Paint {
    let (fill, trim) = felt(id.as_bytes());
    let [r, g, b] = stitch::rgb(fill).map(|part| part.powf(2.2));
    let light = r * 0.21 + g * 0.72 + b * 0.07;
    let ink = if light > 0.25 { 0x1B1730 } else { 0xFFFFFF };
    Paint { fill: color(fill), trim: color(trim), ink: color(ink) }
}
