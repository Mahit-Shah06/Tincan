use crate::app::Root;
use crate::photo;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::{path::PathBuf, sync::Arc};
use tincan_core::TransferKey;

const CLOSEST: f32 = 12.;
const TWICE: f32 = 2.5;
const STEP: f32 = 1.4;
const STILL: f32 = 4.;
const MARGIN: f32 = 28.;
const LIFT: f32 = 36.;

pub struct Gaze {
    key: TransferKey,
    path: PathBuf,
    name: SharedString,
    small: Option<Arc<RenderImage>>,
    whole: Option<Arc<RenderImage>>,
    broken: bool,
    zoom: f32,
    off: Point<f32>,
    held: Option<Held>,
}

struct Held {
    at: Point<Pixels>,
    far: f32,
}

impl Gaze {
    fn shown(&self) -> Option<&Arc<RenderImage>> {
        self.whole.as_ref().or(self.small.as_ref())
    }

    fn fitting(&self, window: &Window) -> Option<Size<f32>> {
        let sides = self.shown()?.size(0);
        let (wide, tall) = (sides.width.0.max(1) as f32, sides.height.0.max(1) as f32);
        let room = room(window);
        let least = if self.whole.is_some() { 1. / window.scale_factor() } else { f32::MAX };
        let share = (room.width / wide).min(room.height / tall).min(least);
        Some(size(wide * share, tall * share))
    }

    fn settle(&mut self, window: &Window) {
        let Some(sides) = self.fitting(window) else { return };
        let area = window.viewport_size();
        let most = |side: f32, area: Pixels| ((side * self.zoom - f32::from(area)) / 2.).max(0.);
        let (across, down) = (most(sides.width, area.width), most(sides.height, area.height - px(LIFT * 2.)));
        self.off = point(self.off.x.clamp(-across, across), self.off.y.clamp(-down, down));
    }

    fn zoom_to(&mut self, zoom: f32, at: Point<Pixels>, window: &Window) {
        let before = self.zoom;
        self.zoom = zoom.clamp(1., CLOSEST);
        let (middle, grown) = (middle(window), self.zoom / before);
        let from = point(f32::from(at.x - middle.x), f32::from(at.y - middle.y));
        self.off = point(from.x - (from.x - self.off.x) * grown, from.y - (from.y - self.off.y) * grown);
        self.settle(window);
    }
}

fn middle(window: &Window) -> Point<Pixels> {
    let area = window.viewport_size();
    point(area.width / 2., area.height / 2. - px(LIFT))
}

fn room(window: &Window) -> Size<f32> {
    let (area, edges) = (window.viewport_size(), edges(window));
    let side = |side: Pixels, taken: Pixels| (f32::from(side - taken) - MARGIN * 2.).max(80.);
    size(side(area.width, px(0.)), side(area.height, edges.top + edges.bottom + px(LIFT * 2.)))
}

impl Root {
    pub fn gaze_at(&mut self, key: TransferKey, path: PathBuf, cx: &mut Context<Self>) {
        self.look_away(cx);
        let small = self.preview(key, &path, cx);
        let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
        let (name, opened) = (name.into(), path.clone());
        let (zoom, off) = (1., point(0., 0.));
        self.gaze = Some(Gaze { key, path, name, small, whole: None, broken: false, zoom, off, held: None });
        cx.notify();
        let made = cx.background_spawn(async move { photo::whole(&opened) });
        cx.spawn(async move |this, cx| {
            let made = made.await;
            this.update(cx, |root, cx| {
                let Some(gaze) = root.gaze.as_mut().filter(|gaze| gaze.key == key) else { return };
                match made {
                    Ok(frames) => gaze.whole = Some(Arc::new(RenderImage::new(frames))),
                    Err(error) => {
                        gaze.broken = true;
                        log::info!("a picture is not shown whole: {error:#}");
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn look_away(&mut self, cx: &mut Context<Self>) {
        if let Some(whole) = self.gaze.take().and_then(|gaze| gaze.whole) {
            cx.drop_image(whole, None);
        }
        cx.notify();
    }

    fn change_gaze(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Gaze)) {
        if let Some(gaze) = &mut self.gaze {
            change(gaze);
            cx.notify();
        }
    }

    pub fn gazing(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let gaze = self.gaze.as_ref()?;
        let colors = palette(cx);
        let centre = middle(window);
        let picture = gaze.shown().cloned().zip(gaze.fitting(window)).map(|(image, sides)| {
            let (wide, tall) = (px(sides.width * gaze.zoom), px(sides.height * gaze.zoom));
            img(ImageSource::Render(image))
                .id("whole")
                .absolute()
                .left(centre.x - wide / 2. + px(gaze.off.x))
                .top(centre.y - tall / 2. + px(gaze.off.y))
                .w(wide)
                .h(tall)
                .object_fit(ObjectFit::Fill)
        });
        let words = match gaze.shown() {
            Some(_) => None,
            None if gaze.broken => Some("This picture cannot be shown."),
            None => Some("Opening…"),
        };
        let zoom = |name: &'static str, label: &'static str, by: f32| {
            icon_button(name, name, label, cx).on_click(cx.listener(move |root, _, window, cx| {
                root.change_gaze(cx, |gaze| gaze.zoom_to(gaze.zoom * by, centre, window));
            }))
        };
        let (opened, shown) = (gaze.path.clone(), gaze.path.clone());
        let phone = cfg!(target_os = "android");
        let folder = icon_button("in-folder", "folder", if phone { "Open downloads" } else { "Show in folder" }, cx)
            .on_click(move |_, _, cx| crate::talk::reveal(&shown, cx));
        let outside = (!phone).then(|| {
            icon_button("outside", "maximize", "Open in another app", cx)
                .on_click(move |_, _, cx| cx.open_with_system(&opened))
        });
        let close =
            icon_button("look-away", "x", "Close", cx).on_click(cx.listener(|root, _, _, cx| root.look_away(cx)));
        let bar = felt(18., cx)
            .id("gaze-controls")
            .occlude()
            .flex()
            .items_center()
            .max_w_full()
            .gap(px(4.))
            .p(px(8.))
            .pl(px(16.))
            .child(
                div().min_w_0().max_w(px(260.)).truncate().pr(px(8.)).text_color(colors.ink).child(gaze.name.clone()),
            )
            .child(zoom("minus", "Smaller", 1. / STEP))
            .child(
                div()
                    .w(px(48.))
                    .text_center()
                    .text_size(px(13.))
                    .text_color(colors.soft)
                    .child(format!("{:.0}%", gaze.zoom * 100.)),
            )
            .child(zoom("plus", "Larger", STEP))
            .child(folder)
            .children(outside)
            .child(close);
        let bar = div()
            .absolute()
            .bottom(px(20.) + edges(window).bottom)
            .left_0()
            .right_0()
            .px(px(12.))
            .flex()
            .justify_center()
            .child(arriving("gaze-in", bar));
        let near = gaze.zoom > 1.;
        let cursor = match &gaze.held {
            Some(_) if near => CursorStyle::ClosedHand,
            _ if near => CursorStyle::OpenHand,
            _ => CursorStyle::Arrow,
        };
        Some(
            div()
                .id("gaze")
                .occlude()
                .absolute()
                .inset_0()
                .overflow_hidden()
                .bg(colors.stage.opacity(0.94))
                .text_color(rgb(0xffffff))
                .cursor(cursor)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|root, event: &MouseDownEvent, window, cx| {
                        root.change_gaze(cx, |gaze| {
                            if event.click_count == 2 {
                                let zoom = if gaze.zoom > 1. { 1. } else { TWICE };
                                gaze.zoom_to(zoom, event.position, window);
                            }
                            gaze.held = Some(Held { at: event.position, far: 0. });
                        });
                    }),
                )
                .on_mouse_move(cx.listener(|root, event: &MouseMoveEvent, window, cx| {
                    if root.gaze.as_ref().is_none_or(|gaze| gaze.held.is_none()) {
                        return;
                    }
                    root.change_gaze(cx, |gaze| {
                        let held = gaze.held.take().filter(|_| event.pressed_button == Some(MouseButton::Left));
                        let Some(held) = held else { return };
                        let moved = event.position - held.at;
                        let (across, down) = (f32::from(moved.x), f32::from(moved.y));
                        gaze.off = point(gaze.off.x + across, gaze.off.y + down);
                        gaze.held = Some(Held { at: event.position, far: held.far + across.abs() + down.abs() });
                        gaze.settle(window);
                    });
                }))
                .on_mouse_up(
                    MouseButton::Left,
                    cx.listener(|root, event: &MouseUpEvent, window, cx| {
                        let Some(gaze) = &mut root.gaze else { return };
                        let still = gaze.held.take().is_some_and(|held| held.far < STILL);
                        let beside = gaze.fitting(window).is_none_or(|sides| {
                            let from = event.position - middle(window);
                            let far = |from: Pixels, off: f32| (f32::from(from) - off).abs() * 2.;
                            far(from.x, gaze.off.x) > sides.width * gaze.zoom
                                || far(from.y, gaze.off.y) > sides.height * gaze.zoom
                        });
                        match still && beside && event.click_count == 1 {
                            true => root.look_away(cx),
                            false => cx.notify(),
                        }
                    }),
                )
                .on_scroll(cx.listener(|root, event: &ScrollEvent, window, cx| {
                    let up = f32::from(event.delta.pixel_delta(px(20.)).y);
                    let at = event.position;
                    root.change_gaze(cx, |gaze| gaze.zoom_to(gaze.zoom * (up / 260.).exp(), at, window));
                    cx.stop_propagation();
                }))
                .on_pinch(cx.listener(|root, event: &PinchEvent, window, cx| {
                    let at = event.position;
                    root.change_gaze(cx, |gaze| gaze.zoom_to(gaze.zoom * (1. + event.delta), at, window));
                }))
                .children(picture)
                .children(
                    words.map(|words| div().absolute().inset_0().flex().items_center().justify_center().child(words)),
                )
                .child(bar),
        )
    }
}
