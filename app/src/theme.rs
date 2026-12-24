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
    pub dark: bool,
}

impl Global for Palette {}

#[derive(Clone, Copy)]
pub struct Paint {
    pub fill: Hsla,
    pub trim: Hsla,
    pub ink: Hsla,
}

pub struct Tin {
    pub body: Hsla,
    pub rim: Hsla,
    pub inside: Hsla,
}

fn color(hex: u32) -> Hsla {
    rgb(hex).into()
}

fn light() -> Palette {
    Palette {
        ground: color(0xD3DCE2),
        paper: color(0xF2F6F8),
        sunk: color(0xBAC7D0),
        ink: color(0x13232F),
        soft: color(0x4B5F6D),
        thread: color(0xD9301F),
        fibre: color(0xFF8A75),
        on_thread: color(0xFFFFFF),
        good: color(0x2C7A45),
        dark: false,
    }
}

fn dark() -> Palette {
    Palette {
        ground: color(0x1B2A36),
        paper: color(0x283B4A),
        sunk: color(0x111C25),
        ink: color(0xEAF1F5),
        soft: color(0x9DB1BF),
        thread: color(0xE8402E),
        fibre: color(0xFF9C8A),
        on_thread: color(0xFFFFFF),
        good: color(0x6CC58A),
        dark: true,
    }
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
    const PAINTS: [(u32, u32, u32); 8] = [
        (0xC8321F, 0xFFD9A0, 0xFFFFFF),
        (0xE9A91B, 0x7A3E12, 0x2B1A08),
        (0x3E7F3A, 0xF3E27A, 0xFFFFFF),
        (0x1F62AC, 0xA9DCF5, 0xFFFFFF),
        (0x8D2A5C, 0xF6B7CF, 0xFFFFFF),
        (0xE8743B, 0x5A1F2E, 0x2A0F08),
        (0x5F4030, 0xE9C79B, 0xFFFFFF),
        (0x147A74, 0xFFC857, 0xFFFFFF),
    ];
    let (fill, trim, ink) = PAINTS[id.as_bytes()[0] as usize % PAINTS.len()];
    Paint { fill: color(fill), trim: color(trim), ink: color(ink) }
}

pub fn tin(colors: Palette) -> Tin {
    match colors.dark {
        false => Tin { body: color(0xAEBBC4), rim: color(0xE9EFF2), inside: color(0x72828D) },
        true => Tin { body: color(0x8596A2), rim: color(0xC3CED5), inside: color(0x3A4A56) },
    }
}
