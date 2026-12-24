use crate::app::Root;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashMap, sync::Arc};
use tincan_core::{EndpointId, Place, View};

const SIDE: Pixels = px(340.);

#[derive(Default)]
pub struct Screens(HashMap<EndpointId, (View, Option<Arc<RenderImage>>)>);

impl Screens {
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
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
}

impl Root {
    pub fn fill(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.filling = on;
        if window.is_fullscreen() != on {
            window.toggle_fullscreen();
        }
        cx.notify();
    }

    fn pictures(&self) -> Div {
        let images = self.screens.0.values().filter_map(|(_, image)| image.clone());
        let images = images.map(|image| {
            let picture = img(ImageSource::Render(image)).size_full().object_fit(ObjectFit::Contain);
            div().flex_1().min_w_0().h_full().child(picture)
        });
        div().size_full().flex().gap(px(8.)).children(images)
    }

    pub fn beside_screens(&self, place: Place, talk: Div, window: &Window, cx: &mut Context<Self>) -> Div {
        let whole = div().flex_1().min_h_0().flex();
        if self.screens.is_empty() || self.people.on_call != Some(place) {
            return whole.child(talk.flex_1().min_w_0().h_full());
        }
        let colors = palette(cx);
        let grow = icon_button("grow", "maximize", "Fill the screen", cx)
            .bg(colors.paper)
            .shadow_md()
            .on_click(cx.listener(|root, _, window, cx| root.fill(true, window, cx)));
        let pictures = div()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .p(px(12.))
            .bg(colors.sunk)
            .child(self.pictures())
            .child(div().absolute().right(px(20.)).bottom(px(20.)).child(grow));
        match compact(window) {
            true => whole.flex_col().child(pictures).child(talk.h(relative(0.45)).w_full()),
            false => whole.child(pictures).child(talk.w(SIDE).flex_none().h_full()),
        }
    }

    pub fn filled(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.people.on_call.filter(|_| self.filling && !self.screens.is_empty())?;
        let colors = palette(cx);
        let shrink = icon_button("shrink", "minimize", "Back to the window", cx)
            .on_click(cx.listener(|root, _, window, cx| root.fill(false, window, cx)));
        let controls = div()
            .flex()
            .gap(px(6.))
            .p(px(8.))
            .rounded(px(18.))
            .bg(colors.paper)
            .shadow_lg()
            .child(self.call_controls(place, cx))
            .child(shrink);
        let bottom = div()
            .absolute()
            .bottom(px(24.) + edges(window).bottom)
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(controls);
        Some(div().id("filled").occlude().absolute().inset_0().bg(colors.sunk).child(self.pictures()).child(bottom))
    }
}
