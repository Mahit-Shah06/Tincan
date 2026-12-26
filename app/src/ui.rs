use crate::linen::{seam, sewn};
use crate::theme::palette;
use gpui::{prelude::*, *};
use std::{sync::LazyLock, time::Duration};

pub const TITLEBAR: Pixels = px(36.);
pub const RADIUS: Pixels = px(12.);
pub const NARROWEST: Pixels = px(820.);
pub const GAP: Pixels = px(10.);
pub const PANE: Pixels = px(16.);
const RING: Pixels = px(8.);

pub fn wants_own_frame() -> bool {
    static ASKED: LazyLock<bool> = LazyLock::new(|| std::env::var("TINCAN_FRAME").is_ok_and(|frame| frame == "own"));
    cfg!(target_os = "windows") || *ASKED
}

pub fn has_titlebar(window: &Window) -> bool {
    let left_to_us = cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. });
    (wants_own_frame() || left_to_us) && !window.is_fullscreen()
}

pub fn edges(window: &Window) -> Edges<Pixels> {
    window.insets().effective()
}

pub fn compact(window: &Window) -> bool {
    window.viewport_size().width < NARROWEST
}

pub fn above_pane(above: Pixels, window: &Window) -> Pixels {
    if has_titlebar(window) { RING } else { GAP + above }
}

pub fn round_off(ground: Hsla) -> Div {
    div().absolute().inset(-RING).border(RING).border_color(ground).rounded(PANE + RING)
}

pub fn lively() -> SpringConfig {
    SpringConfig::new(320., 22., 1.)
}

pub fn swift() -> SpringConfig {
    SpringConfig::new(900., 60., 1.)
}

pub fn gentle() -> SpringConfig {
    SpringConfig::new(210., 26., 1.)
}

pub fn icon(name: &'static str, size: f32, color: Hsla) -> Svg {
    svg().path(name).size(px(size)).flex_none().text_color(color)
}

pub fn pressable(el: Stateful<Div>, label: impl Into<SharedString>, cx: &App) -> Stateful<Div> {
    let ink = palette(cx).ink;
    el.role(Role::Button)
        .aria_label(label)
        .tab_index(0)
        .cursor_pointer()
        .border_2()
        .border_color(transparent_black())
        .focus_visible(move |s| s.border_color(ink))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tone {
    Thread,
    Quiet,
}

pub fn button(id: impl Into<ElementId>, label: impl Into<SharedString>, tone: Tone, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let label = label.into();
    let (ground, ink) = match tone {
        Tone::Thread => (colors.thread, colors.on_thread),
        Tone::Quiet => (colors.ink.opacity(0.09), colors.ink),
    };
    pressable(div().id(id), label.clone(), cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .relative()
        .h(px(44.))
        .px(px(20.))
        .rounded(RADIUS)
        .bg(ground)
        .text_color(ink)
        .font_weight(FontWeight::SEMIBOLD)
        .hover(move |s| s.bg(ground.blend(colors.ink.opacity(0.1))))
        .active(|s| s.opacity(0.75))
        .child(seam(7., ink.opacity(0.5)))
        .child(label)
}

pub fn icon_button(id: impl Into<ElementId>, name: &'static str, label: &'static str, cx: &App) -> Stateful<Div> {
    let ink = palette(cx).ink;
    pressable(div().id(id), label, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(40.))
        .rounded(RADIUS)
        .hover(move |s| s.bg(ink.opacity(0.14)))
        .active(|s| s.opacity(0.6))
        .tooltip(move |_, cx| cx.new(|_| Tip(label)).into())
        .child(icon(name, 20., ink))
}

pub fn raised_button(id: impl Into<ElementId>, name: &'static str, label: &'static str, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let edge = colors.thread.blend(black().opacity(0.45));
    let light = div().absolute().top(px(1.)).left(px(6.)).right(px(6.)).h(px(1.5)).rounded(px(1.)).bg(colors.fibre);
    pressable(div().id(id), label, cx)
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(40.))
        .rounded(RADIUS)
        .bg(colors.thread)
        .shadow(vec![BoxShadow::new(Pixels::ZERO, px(3.), edge)])
        .hover(|s| s.opacity(0.88))
        .active(|s| s.top(px(2.)).shadow_none())
        .tooltip(move |_, cx| cx.new(|_| Tip(label)).into())
        .child(light)
        .child(icon(name, 20., colors.on_thread))
}

pub fn switch(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let knob = div().size(px(22.)).rounded(px(8.)).bg(colors.on_thread).with_spring(
        "knob",
        SpringAnimation::new(lively()).to(if on { 20. } else { 0. }),
        |el, x: f32| el.ml(px(x.max(0.))),
    );
    pressable(div().id(id), label, cx)
        .role(Role::Switch)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex_none()
        .w(px(50.))
        .h(px(30.))
        .p(px(2.))
        .rounded(px(12.))
        .bg(if on { colors.thread } else { colors.ink.opacity(0.3) })
        .child(knob)
}

pub fn about(heading: impl Into<SharedString>, text: impl Into<SharedString>, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex_1()
        .min_w_0()
        .child(div().font_weight(FontWeight::SEMIBOLD).child(heading.into()))
        .child(div().text_color(colors.soft).text_size(px(14.)).line_height(px(20.)).child(text.into()))
}

pub fn row(about: Div, control: impl IntoElement) -> Div {
    div().flex().items_center().gap(px(16.)).child(about).child(control)
}

pub fn chip(id: impl Into<ElementId>, label: impl Into<SharedString>, on: bool, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    let label = label.into();
    let (ground, ink) = if on { (colors.thread, colors.on_thread) } else { (colors.ink.opacity(0.1), colors.ink) };
    pressable(div().id(id), label.clone(), cx)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_none()
        .items_center()
        .h(px(34.))
        .px(px(14.))
        .rounded(px(17.))
        .bg(ground)
        .text_color(ink)
        .text_size(px(14.))
        .font_weight(FontWeight::MEDIUM)
        .hover(move |s| s.bg(ground.blend(colors.ink.opacity(0.1))))
        .active(|s| s.opacity(0.75))
        .child(label)
}

pub fn signal(strength: u8, cx: &App) -> Div {
    let colors = palette(cx);
    let full = if strength > 2 { colors.good } else { colors.thread };
    let bars = (1..=4).map(|bar| {
        let ground = if bar <= strength { full } else { colors.ink.opacity(0.2) };
        div().w(px(3.)).h(px(f32::from(bar) * 3.)).rounded(px(1.5)).bg(ground)
    });
    div().flex().flex_none().items_end().gap(px(2.)).children(bars)
}

pub fn way(relayed: impl IntoIterator<Item = bool>, cx: &App) -> Option<Stateful<Div>> {
    let relayed: Vec<_> = relayed.into_iter().collect();
    let colors = palette(cx);
    let (label, says, ink) = match (relayed.contains(&true), relayed.contains(&false)) {
        (true, true) => {
            ("Relay and direct", "A relay passes on what goes to some of them, and cannot read it", colors.ink)
        }
        (true, false) => ("Relay", "A relay passes everything on, and cannot read it", colors.thread),
        (false, true) => ("Direct", "Straight from one device to the other", colors.good),
        (false, false) => return None,
    };
    let way = div()
        .id("way")
        .flex()
        .flex_none()
        .items_center()
        .h(px(20.))
        .px(px(8.))
        .rounded(px(10.))
        .bg(ink.opacity(0.16))
        .text_color(ink)
        .text_size(px(12.))
        .line_height(px(16.))
        .font_weight(FontWeight::SEMIBOLD)
        .tooltip(move |_, cx| cx.new(|_| Tip(says)).into())
        .child(label);
    Some(way)
}

pub fn badge(count: usize, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .flex()
        .items_center()
        .justify_center()
        .min_w(px(22.))
        .h(px(22.))
        .px(px(6.))
        .rounded(px(11.))
        .bg(colors.thread)
        .text_color(colors.on_thread)
        .text_size(px(12.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(count.min(99).to_string())
}

pub struct Tip(pub &'static str);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        div()
            .px(px(10.))
            .py(px(5.))
            .rounded(px(8.))
            .bg(colors.ink)
            .text_color(colors.ground)
            .font_family("Instrument Sans")
            .text_size(px(13.))
            .child(self.0)
    }
}

pub fn title(text: impl Into<SharedString>, size: f32) -> Div {
    div()
        .font_family("Gabarito")
        .font_weight(FontWeight::EXTRA_BOLD)
        .text_size(px(size))
        .line_height(px(size * 1.12))
        .child(text.into())
}

pub fn felt(radius: f32, cx: &App) -> Div {
    let colors = palette(cx);
    div()
        .relative()
        .rounded(px(radius))
        .bg(colors.paper)
        .shadow_md()
        .child(seam(radius - 4., colors.ink.opacity(if colors.dark { 0.35 } else { 0.28 })))
}

pub fn heading(text: impl Into<SharedString>, cx: &App) -> AnyElement {
    let colors = palette(cx);
    sewn(text, 3.5, if colors.dark { colors.ink } else { colors.tin })
}

pub fn well(child: impl IntoElement, cx: &App) -> Div {
    let colors = palette(cx);
    div().flex().items_center().h(px(44.)).px(px(14.)).rounded(RADIUS).bg(colors.sunk).child(child)
}

pub fn arriving<E: IntoElement + Styled + 'static>(id: impl Into<ElementId>, el: E) -> SpringAnimationElement<E> {
    el.with_spring(id, SpringAnimation::new(lively()).to(1.).from(0.), |el, shown: f32| {
        el.relative().top(px((1. - shown) * 22.)).opacity(shown.clamp(0., 1.))
    })
}

pub fn size_text(bytes: u64) -> String {
    let mut size = bytes as f64;
    let units = ["B", "KB", "MB", "GB", "TB"];
    let mut unit = 0;
    while size >= 999.5 && unit < units.len() - 1 {
        size /= 1000.;
        unit += 1;
    }
    let places = if unit == 0 || size >= 99.95 { 0 } else { 1 };
    format!("{size:.places$} {}", units[unit])
}

pub fn left_text(left: Duration) -> String {
    match left.as_secs() {
        0..=1 => "almost there".into(),
        seconds @ 2..=89 => format!("{seconds} s left"),
        seconds @ 90..=5399 => format!("{} min left", (seconds + 30) / 60),
        seconds => format!("{} h left", (seconds + 1800) / 3600),
    }
}
