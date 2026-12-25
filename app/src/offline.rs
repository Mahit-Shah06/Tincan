use crate::app::Root;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::time::Duration;
use tincan_core::{Command, Reach};

const PATIENCE: Duration = Duration::from_secs(5);
const TALL: f32 = 40.;

#[derive(Default)]
pub struct Drift {
    adrift: bool,
    trying: bool,
    waiting: Option<Task<()>>,
}

impl Root {
    pub fn drift_room(&self) -> Pixels {
        if self.drift.adrift { px(TALL) } else { Pixels::ZERO }
    }

    pub fn reached(&mut self, reach: Reach, cx: &mut Context<Self>) {
        match reach {
            Reach::Trying if self.drift.adrift || self.drift.waiting.is_some() => {}
            Reach::Trying => self.wait_for_reach(cx),
            Reach::Online if self.drift.adrift => {
                self.drift = Drift::default();
                self.say("You are connected again.", cx);
            }
            _ => self.drift = Drift::default(),
        }
    }

    fn wait_for_reach(&mut self, cx: &mut Context<Self>) {
        let waiting = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PATIENCE).await;
            this.update(cx, |root, cx| {
                root.drift.adrift = root.people.online == Reach::Trying;
                root.drift.trying = false;
                root.drift.waiting = None;
                cx.notify();
            })
            .ok();
        });
        self.drift.waiting = Some(waiting);
    }

    pub fn drift_bar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let ink = colors.on_thread;
        let above = if has_titlebar(window) { Pixels::ZERO } else { edges(window).top };
        let text = match compact(window) {
            true => "Not connected",
            false => "Not connected. What you write waits here, and goes out when you are back.",
        };
        let label = if self.drift.trying { "Trying" } else { "Try now" };
        let retry = pressable(div().id("retry"), label, cx)
            .flex_none()
            .px(px(12.))
            .rounded(px(9.))
            .bg(ink.opacity(0.18))
            .hover(move |s| s.bg(ink.opacity(0.28)))
            .active(|s| s.opacity(0.6))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .on_click(cx.listener(|root, _, _, cx| {
                root.drift.trying = true;
                root.handle.tell(Command::Retry);
                root.wait_for_reach(cx);
                cx.notify();
            }));
        let bar = self.drift.adrift.then(|| {
            div()
                .id("not-connected")
                .role(Role::Status)
                .aria_label(text)
                .flex()
                .items_center()
                .justify_center()
                .gap(px(12.))
                .h(px(TALL))
                .px(px(14.))
                .text_size(px(14.))
                .child(icon("wifi-off", 16., ink))
                .child(div().min_w_0().truncate().child(text))
                .child(retry)
        });
        let to = if bar.is_some() { 1. } else { 0. };
        let strip = div().flex().flex_none().flex_col().justify_end().w_full().overflow_hidden();
        strip.bg(colors.thread).text_color(ink).children(bar).with_spring(
            "drift",
            SpringAnimation::new(gentle()).to(to),
            move |el, open: f32| el.h((px(TALL) + above) * open.max(0.)),
        )
    }
}
