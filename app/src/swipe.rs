use crate::app::{Draft, Root};
use crate::people::What;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};
use tincan_core::Place;

const FAR: f32 = 52.;
const FARTHEST: f32 = 76.;
const BEGINS: f32 = 8.;
const STILL: Duration = Duration::from_millis(180);
const RESTS: Duration = Duration::from_millis(500);

fn inward(along: Pixels, mine: bool) -> f32 {
    if mine { -f32::from(along) } else { f32::from(along) }
}

pub struct Swipe {
    mark: u64,
    mine: bool,
    held: Option<Point<Pixels>>,
    by: f32,
    moved: bool,
    times: u64,
    ended: Option<Instant>,
    letting_go: Task<()>,
}

impl Swipe {
    fn new(before: Option<&Self>, mark: u64, mine: bool, held: Option<Point<Pixels>>) -> Self {
        let times = before.filter(|before| before.mark == mark).map_or(0, |before| before.times);
        Self { mark, mine, held, by: 0., moved: false, times, ended: None, letting_go: Task::ready(()) }
    }

    fn drag(&mut self, by: f32) {
        self.times += u64::from(!self.moved);
        self.moved = true;
        self.by = by.clamp(0., FARTHEST);
    }
}

impl Root {
    pub fn was_swiped(&self, mark: u64) -> bool {
        self.swipe.as_ref().is_some_and(|swipe| swipe.mark == mark && swipe.moved)
    }

    fn hold(&mut self, mark: u64, mine: bool, at: Point<Pixels>) {
        self.swipe = Some(Swipe::new(self.swipe.as_ref(), mark, mine, Some(at)));
    }

    pub fn drag_message(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(swipe) = &mut self.swipe else { return };
        let Some(from) = swipe.held else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            return self.let_go(window, cx);
        }
        let (along, aside) =
            (inward(event.position.x - from.x, swipe.mine), f32::from(event.position.y - from.y).abs());
        if swipe.moved || (along > BEGINS && along > aside) {
            swipe.drag(along);
            cx.notify();
        }
    }

    fn scroll_message(
        &mut self,
        mark: u64,
        mine: bool,
        event: &ScrollEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let delta = event.delta.pixel_delta(px(20.));
        let (along, aside) = (inward(delta.x, mine), f32::from(delta.y).abs());
        let going = self.swipe.as_ref().is_some_and(|swipe| swipe.mark == mark && swipe.moved && swipe.ended.is_none());
        let rests = self.swipe.as_ref().and_then(|swipe| swipe.ended).is_some_and(|ended| ended.elapsed() < RESTS);
        if event.touch_phase == TouchPhase::Ended && going {
            return self.let_go(window, cx);
        }
        if rests || along.abs() <= aside || (!going && along <= 0.) {
            return;
        }
        if !going {
            self.swipe = Some(Swipe::new(self.swipe.as_ref(), mark, mine, None));
        }
        let Some(swipe) = &mut self.swipe else { return };
        swipe.drag(swipe.by + along);
        swipe.letting_go = cx.spawn_in(window, async move |this, cx| {
            cx.background_executor().timer(STILL).await;
            this.update_in(cx, |root, window, cx| root.let_go(window, cx)).ok();
        });
        cx.stop_propagation();
        cx.notify();
    }

    pub fn let_go(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(swipe) = self.swipe.as_mut().filter(|swipe| swipe.ended.is_none()) else { return };
        let answers = swipe.by >= FAR;
        let mark = swipe.mark;
        (swipe.held, swipe.by, swipe.ended) = (None, 0., Some(Instant::now()));
        if answers {
            self.start_draft(Draft::Reply(mark), window, cx);
        }
        cx.notify();
    }

    pub fn swiping(
        &self,
        place: Place,
        what: &What,
        mine: bool,
        row: Stateful<Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let Some(mark) = what.mark() else { return row };
        if !self.can_write(place) {
            return row;
        }
        row.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |root, event: &MouseDownEvent, _, _| root.hold(mark, mine, event.position)),
        )
        .on_scroll(cx.listener(move |root, event, window, cx| root.scroll_message(mark, mine, event, window, cx)))
    }

    pub fn swiped(&self, what: &What, content: Div, cx: &App) -> AnyElement {
        let swipe = self.swipe.as_ref().filter(|swipe| what.mark() == Some(swipe.mark));
        let Some(swipe) = swipe.filter(|swipe| swipe.times > 0) else { return content.into_any_element() };
        let colors = palette(cx);
        let ready = swipe.by >= FAR;
        let (ground, ink) = if ready { (colors.thread, colors.on_thread) } else { (colors.paper, colors.ink) };
        let mine = swipe.mine;
        let sign = move |by: f32| {
            div()
                .absolute()
                .map(|el| if mine { el.right(px(-40.)) } else { el.left(px(-40.)) })
                .top(px(5.))
                .size(px(30.))
                .rounded(px(15.))
                .flex()
                .items_center()
                .justify_center()
                .bg(ground)
                .opacity((by / FAR).clamp(0., 1.))
                .child(icon("reply", 16., ink))
        };
        content
            .relative()
            .with_spring(
                ("swipe", swipe.mark.wrapping_add(swipe.times)),
                SpringAnimation::new(lively()).to(swipe.by).from(0.),
                move |el, by: f32| el.left(px(if mine { -by } else { by })).child(sign(by)),
            )
            .into_any_element()
    }
}
