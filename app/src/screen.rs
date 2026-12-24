use crate::app::Root;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tincan_core::{EndpointId, Place, View};

const SIDE: Pixels = px(372.);
const GAP: Pixels = px(12.);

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

    pub fn draw(&mut self, id: EndpointId, window: &mut Window, cx: &mut App) {
        let Some((view, shown)) = self.0.get_mut(&id) else { return };
        let picture = view.take().and_then(|picture| RgbaImage::from_raw(picture.width, picture.height, picture.bgra));
        let Some(picture) = picture else { return };
        if let Some(old) = shown.replace(Arc::new(RenderImage::new(vec![Frame::new(picture)]))) {
            cx.drop_image(old, Some(window));
        }
    }

    fn height(&self, area: Size<Pixels>) -> Pixels {
        let tall = self.0.values().filter_map(|(_, image)| image.as_ref()).map(|image| {
            let size = image.size(0);
            size.height.0 as f32 / size.width.0.max(1) as f32
        });
        let tall = tall.reduce(f32::max).unwrap_or(0.5625) / self.0.len().max(1) as f32;
        (area.width * tall).min(area.height * 0.45)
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

    fn pictures(&self, rim: Pixels) -> Div {
        let images = self.screens.0.values().filter_map(|(_, image)| image.clone());
        let images = images.map(|image| {
            let picture = img(ImageSource::Render(image)).object_fit(ObjectFit::Contain).rounded(rim);
            div().relative().flex_1().min_w_0().child(picture.absolute().inset_0().size_full())
        });
        div().absolute().inset(rim).flex().gap(px(4.)).children(images)
    }

    fn is_watching(&self, place: Place) -> bool {
        !self.screens.is_empty() && self.people.on_call == Some(place)
    }

    pub fn has_panels(&self, place: Place, window: &Window) -> bool {
        self.is_watching(place) && !compact(window)
    }

    pub fn beside_screens(&self, place: Place, talk: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = div().flex_1().min_h_0().flex();
        if !self.is_watching(place) {
            return whole.child(talk.flex_1().min_w_0());
        }
        let colors = palette(cx);
        let stage = pressable(div().id("stage"), "Fill the screen", cx)
            .relative()
            .bg(colors.stage)
            .on_click(cx.listener(|root, _, window, cx| root.fill(true, window, cx)));
        if compact(window) {
            let stage = stage.border_0().flex_none().w_full().h(self.screens.height(window.viewport_size()));
            return whole
                .flex_col()
                .child(stage.child(self.pictures(Pixels::ZERO)))
                .child(talk.flex_1().min_h_0().w_full());
        }
        let edge = colors.ink.opacity(0.25);
        let stage = stage.flex_1().min_w_0().rounded(px(16.)).border_2().border_color(edge);
        let talk = talk
            .flex_none()
            .w(SIDE)
            .rounded(px(16.))
            .border_2()
            .border_color(edge)
            .bg(colors.stage.opacity(if colors.dark { 0.35 } else { 0.06 }));
        whole.gap(GAP).px(GAP).pb(GAP + edges(window).bottom).child(stage.child(self.pictures(px(8.)))).child(talk)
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
            .child(self.pictures(Pixels::ZERO))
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
