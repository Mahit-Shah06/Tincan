use crate::app::Root;
use crate::pane::kept;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tincan_core::{EndpointId, Place, View};

const SIDE: Pixels = px(372.);
const RIM: Pixels = px(8.);

#[derive(Default)]
pub struct Screens(HashMap<EndpointId, (View, Option<Arc<RenderImage>>)>);

impl Screens {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn has(&self, id: EndpointId) -> bool {
        self.0.contains_key(&id)
    }

    pub fn change(&mut self, id: EndpointId, view: Option<View>, cx: &mut App) {
        let old = match view {
            Some(view) => self.0.insert(id, (view, None)),
            None => self.0.remove(&id),
        };
        if let Some((_, Some(image))) = old {
            cx.drop_image(image, None);
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let before = self.shape();
        for (view, shown) in self.0.values_mut() {
            let picture = view.take();
            let picture = picture.and_then(|new| RgbaImage::from_raw(new.width, new.height, new.bgra));
            let Some(picture) = picture else { continue };
            if let Some(old) = shown.replace(Arc::new(RenderImage::new(vec![Frame::new(picture)]))) {
                cx.drop_image(old, Some(window));
            }
        }
        self.shape() != before
    }

    fn shape(&self) -> f32 {
        let tall = self.0.values().filter_map(|(_, image)| image.as_ref()).map(|image| {
            let size = image.size(0);
            size.height.0 as f32 / size.width.0.max(1) as f32
        });
        tall.reduce(f32::max).unwrap_or(0.5625) / self.0.len().max(1) as f32
    }

    fn height(&self, wide: Pixels, most: Pixels) -> Pixels {
        ((wide - RIM * 2.) * self.shape() + RIM * 2.).min(most)
    }
}

impl Root {
    pub fn fill(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.filling = on;
        if window.is_fullscreen() != on {
            window.toggle_fullscreen();
        }
        #[cfg(target_os = "android")]
        crate::android::turn(on);
        self.show_controls(cx);
        cx.notify();
    }

    fn show_controls(&mut self, cx: &mut Context<Self>) {
        if !self.controls {
            self.controls = true;
            cx.notify();
        }
        self.hiding = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(3)).await;
            this.update(cx, |root, cx| {
                root.controls = false;
                cx.notify();
            })
            .ok();
        });
    }

    pub fn pictures(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        if self.screens.refresh(window, cx) {
            let root = cx.weak_entity();
            window.on_next_frame(move |_, cx| drop(root.update(cx, |_, cx| cx.notify())));
        }
        let rim = if self.filling { Pixels::ZERO } else { RIM };
        let images = self.screens.0.values().filter_map(|(_, image)| image.clone());
        let images = images.map(|image| {
            let picture = img(ImageSource::Render(image)).object_fit(ObjectFit::Contain).rounded(rim);
            div().relative().flex_1().min_w_0().child(picture.absolute().inset_0().size_full())
        });
        div().absolute().inset(rim).flex().gap(px(4.)).children(images)
    }

    pub fn is_watching(&self, place: Place) -> bool {
        !self.screens.is_empty() && self.people.on_call == Some(place)
    }

    pub fn beside_screens(&self, place: Place, talk: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = div().flex_1().min_h_0().flex();
        if !self.is_watching(place) {
            return whole.child(talk.flex_1().min_w_0());
        }
        let colors = palette(cx);
        let edge = colors.ink.opacity(0.25);
        let stage = pressable(div().id("stage"), "Fill the screen", cx)
            .relative()
            .flex_none()
            .rounded(PANE)
            .border_color(edge)
            .bg(colors.stage)
            .when(!self.filling, |el| el.child(div().absolute().inset_0().child(kept(&self.pictures_pane, window))))
            .on_click(cx.listener(|root, _, window, cx| root.fill(true, window, cx)));
        let talk = talk
            .flex_none()
            .rounded(PANE)
            .border_2()
            .border_color(edge)
            .bg(colors.stage.opacity(if colors.dark { 0.35 } else { 0.06 }));
        let edges = edges(window);
        let whole = whole.gap(GAP).px(GAP);
        if compact(window) {
            let area = window.viewport_size();
            let most = (area.height - edges.top - edges.bottom) * 0.45;
            let stage = stage.w_full().h(self.screens.height(area.width - GAP * 2., most));
            return whole.flex_col().pb(GAP + edges.bottom).child(stage).child(talk.flex_1().min_h_0().w_full());
        }
        whole.pb(GAP).child(stage.flex_1().min_w_0()).child(talk.w(SIDE))
    }

    pub fn filled(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.people.on_call.filter(|_| self.filling && !self.screens.is_empty())?;
        let controls = self.controls.then(|| {
            let controls =
                felt(18., cx).id("filled-controls").occlude().p(px(10.)).child(self.call_controls(place, cx));
            div()
                .absolute()
                .bottom(px(24.) + edges(window).bottom)
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .child(arriving("controls-in", controls))
        });
        let stage = div()
            .id("filled")
            .occlude()
            .absolute()
            .inset_0()
            .bg(palette(cx).stage)
            .child(div().absolute().inset_0().child(kept(&self.pictures_pane, window)))
            .on_mouse_move(cx.listener(|root, _, _, cx| root.show_controls(cx)))
            .on_click(cx.listener(|root, _, _, cx| {
                if root.controls && cfg!(target_os = "android") {
                    root.controls = false;
                    cx.notify();
                } else {
                    root.show_controls(cx);
                }
            }));
        Some(stage.children(controls))
    }
}
