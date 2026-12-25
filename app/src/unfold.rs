use crate::app::Root;
use crate::sheet::{TABS, Tab};
use crate::theme::{Palette, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::f32::consts::PI;

const PATCH: f32 = 64.;
const ROW: f32 = 58.;
const HEM: f32 = 10.;

struct Patch {
    icon: &'static str,
    about: &'static str,
    ground: Hsla,
    ink: Hsla,
}

fn patch(tab: Tab, colors: &Palette) -> Patch {
    let (icon, about, ground, ink) = match tab {
        Tab::You => ("user", "Your name, photo and account", colors.thread, colors.on_thread),
        Tab::Sound => ("volume-2", "Microphone, speaker, sounds", colors.dozing, colors.paper),
        Tab::Files => ("folder", "Where they are saved", colors.good, colors.paper),
        Tab::Network => ("link", "How others find you", colors.ink, colors.paper),
        Tab::App => ("heart-handshake", "Starting and updates", colors.soft, colors.paper),
        #[cfg(any(windows, target_os = "linux"))]
        Tab::Shortcuts => ("keyboard", "Keys for any window", colors.tin, colors.on_tin),
    };
    Patch { icon, about, ground, ink }
}

fn sign(tab: Tab, name: &'static str, narrow: bool, cx: &App) -> Div {
    let colors = palette(cx);
    let Patch { icon: sign, about, ground, ink } = patch(tab, &colors);
    let tile = div().relative().flex().flex_none().items_center().justify_center().size(px(38.)).rounded(px(11.));
    let words = div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
        .when(!narrow, |el| {
            el.child(div().truncate().text_size(px(13.)).line_height(px(17.)).text_color(colors.soft).child(about))
        });
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .gap(px(12.))
        .child(tile.bg(ground).child(crate::linen::seam(8., ink.opacity(0.4))).child(icon(sign, 19., ink)))
        .child(words)
}

impl Root {
    pub fn fold(&mut self, cx: &mut Context<Self>) {
        self.unfolded = false;
        cx.notify();
    }

    pub fn contents(&self, open: Tab, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (narrow, unfolded) = (compact(window), self.unfolded);
        let name = TABS.iter().find(|(tab, _)| *tab == open).map_or("", |(_, name)| name);
        let part = if unfolded { 1. } else { 0. };
        let turn = SpringAnimation::new(lively()).to(part);
        let arrow = icon("chevron-down", 20., colors.soft).with_spring("arrow", turn, |el, part: f32| {
            el.with_transformation(Transformation::rotate(radians(part * PI)))
        });
        let head = pressable(div().id("contents"), "Sections", cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(12.))
            .h(px(PATCH))
            .pl(px(12.))
            .pr(px(18.))
            .rounded(px(16.))
            .child(sign(open, name, narrow, cx))
            .child(arrow)
            .on_click(cx.listener(|root, _, _, cx| {
                root.unfolded = !root.unfolded;
                cx.notify();
            }));
        let others: Vec<_> = TABS
            .iter()
            .enumerate()
            .filter(|(_, (tab, _))| *tab != open)
            .map(|(ix, (tab, name))| {
                pressable(div().id(("section", ix)), *name, cx)
                    .flex()
                    .flex_none()
                    .items_center()
                    .w(relative(0.5))
                    .h(px(ROW))
                    .px(px(10.))
                    .rounded(px(13.))
                    .hover(move |s| s.bg(colors.ink.opacity(0.08)))
                    .active(|s| s.opacity(0.75))
                    .child(sign(*tab, name, narrow, cx))
                    .on_click(cx.listener(|root, _, _, cx| root.turn_to(*tab, cx)))
            })
            .collect();
        let within = others.len().div_ceil(2) as f32 * ROW + HEM * 2.;
        let rest = div()
            .flex()
            .flex_none()
            .flex_wrap()
            .h(px(within))
            .mx(px(12.))
            .py(px(HEM))
            .border_t_1()
            .border_dashed()
            .border_color(colors.ink.opacity(0.3))
            .children(others);
        let cloth = felt(16., cx)
            .id("cloth")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .flex()
            .flex_col()
            .overflow_hidden()
            .bg(colors.paper.blend(colors.ink.opacity(0.05)))
            .when(unfolded, |el| el.shadow_lg().on_mouse_down_out(cx.listener(|root, _, _, cx| root.fold(cx))))
            .child(head)
            .with_spring("unfold", SpringAnimation::new(gentle()).to(part), move |el, part: f32| {
                let part = part.max(0.);
                el.h(px(PATCH + within * part)).when(part > 0.01, |el| el.child(rest.opacity(part.min(1.))))
            });
        div().relative().flex_none().w_full().h(px(PATCH)).child(deferred(cloth))
    }
}
