use crate::app::Root;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};
use tincan_core::Place;

pub const BELOW: Pixels = px(8.);
const LINE: Pixels = px(20.);
const AWAY: Pixels = px(160.);
const LONGEST_FRAME: Duration = Duration::from_millis(50);
const SCREENS: f32 = 1.5;
const CLOSE: f32 = 0.5;

pub struct Glide {
    left: SpringState,
    to_end: bool,
    at: Instant,
}

impl Glide {
    fn new(to_end: bool) -> Self {
        Self { left: SpringState { position: 0., velocity: 0. }, to_end, at: Instant::now() }
    }
}

fn end(list: &ListState) -> Pixels {
    list.max_offset_for_scrollbar().y + BELOW
}

fn top(list: &ListState) -> Pixels {
    match list.logical_scroll_top().item_ix < list.item_count() {
        true => -list.scroll_px_offset_for_scrollbar().y,
        false => end(list),
    }
}

fn move_to(list: &ListState, top: Pixels) {
    list.set_offset_from_scrollbar(point(Pixels::ZERO, -top));
}

impl Root {
    pub fn glide(&mut self, list: &ListState, window: &Window) {
        let Some(glide) = &mut self.glide else { return };
        let passed = std::mem::replace(&mut glide.at, Instant::now()).elapsed().min(LONGEST_FRAME);
        let spring = if glide.to_end { gentle() } else { swift() };
        if glide.to_end {
            glide.left.position = f32::from(top(list) - end(list));
        }
        let before = glide.left.position;
        glide.left = spring.step(glide.left, 0., passed.as_secs_f32());
        move_to(list, top(list) + px(glide.left.position - before));
        if !spring.is_settled(glide.left, 0., CLOSE) {
            return window.request_animation_frame();
        }
        if glide.to_end {
            list.scroll_to_end();
        }
        self.glide = None;
    }

    pub fn wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let by = event.delta.pixel_delta(LINE);
        if by.y.abs() <= by.x.abs() {
            return;
        }
        let steps = !event.delta.precise() || cfg!(target_os = "linux");
        if !steps || event.source == ScrollSource::Touch || cx.reduce_motion() {
            self.glide = None;
            return;
        }
        cx.stop_propagation();
        self.put_away(cx);
        let by = f32::from(by.y);
        let goes_on = |glide: &Glide| !glide.to_end && glide.left.position * by >= 0.;
        let mut glide = self.glide.take().filter(goes_on).unwrap_or_else(|| Glide::new(false));
        glide.left.position += by;
        self.glide = Some(glide);
        self.lines_pane.update(cx, |_, cx| cx.notify());
    }

    fn go_down(&mut self, place: Place, cx: &mut Context<Self>) {
        let list = self.people.talk(place).list.clone();
        if cx.reduce_motion() {
            self.glide = None;
            list.scroll_to_end();
        } else {
            let far = list.viewport_bounds().size.height * SCREENS;
            if end(&list) - top(&list) > far {
                move_to(&list, end(&list) - far);
            }
            self.glide = Some(Glide::new(true));
        }
        self.lines_pane.update(cx, |_, cx| cx.notify());
    }

    pub fn down(&self, place: Place, list: &ListState, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let goes_down = self.glide.as_ref().is_some_and(|glide| glide.to_end);
        let is_away = !goes_down && end(list) - top(list) > AWAY;
        let down = icon_button("down", "chevron-down", "Go to the newest message", cx)
            .rounded(px(20.))
            .bg(colors.paper)
            .border_color(colors.ink.opacity(0.18))
            .shadow_md()
            .on_click(cx.listener(move |root, _, _, cx| {
                cx.stop_propagation();
                root.go_down(place, cx);
            }));
        let key = match place {
            Place::Peer(id) => format!("down-{id}"),
            Place::Group(id) => format!("down-{id}"),
        };
        div().absolute().right(px(18.)).child(down).with_spring(
            ElementId::Name(key.into()),
            SpringAnimation::new(lively()).to(if is_away { 1. } else { 0. }),
            |el, shown: f32| {
                let el = el.bottom(px(14. - (1. - shown) * 22.)).opacity(shown.clamp(0., 1.));
                if shown < 0.05 { el.invisible() } else { el }
            },
        )
    }
}
