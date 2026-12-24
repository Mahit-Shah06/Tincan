use crate::app::Root;
use crate::linen::patch;
use crate::talk::Voice;
use crate::theme::night;
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::MOST_MEMBERS;

const LINE: f32 = 38.;

pub struct Small {
    voices: Vec<Voice>,
    _root: Subscription,
}

impl Small {
    pub fn options() -> WindowOptions {
        let size = size(px(230.), px(LINE * MOST_MEMBERS as f32));
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::new(point(px(16.), px(16.)), size))),
            titlebar: None,
            focus: false,
            kind: WindowKind::PopUp,
            is_movable: false,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        }
    }

    pub fn new(root: Entity<Root>, voices: Vec<Voice>, cx: &mut Context<Self>) -> Self {
        let watching = cx.observe(&root, |small, root, cx| {
            let root = root.read(cx);
            let voices = root.people.on_call.map(|place| root.voices(place)).unwrap_or_default();
            if small.voices != voices {
                small.voices = voices;
                cx.notify();
            }
        });
        Self { voices, _root: watching }
    }
}

impl Render for Small {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let night = night();
        let lines = self.voices.iter().map(|voice| {
            div()
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(8.))
                .h(px(LINE - 4.))
                .pl(px(3.))
                .pr(px(12.))
                .rounded(px(17.))
                .border_2()
                .border_color(if voice.speaking { night.good } else { transparent_black() })
                .bg(night.tin.opacity(if voice.speaking { 0.9 } else { 0.6 }))
                .child(patch(voice.id, 26.))
                .child(div().min_w_0().truncate().child(voice.name.clone()))
                .when(voice.muted, |el| el.child(icon("mic-off", 14., night.soft)))
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_start()
            .gap(px(4.))
            .font_family("Instrument Sans")
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(14.))
            .text_color(night.ink)
            .children(lines)
    }
}
