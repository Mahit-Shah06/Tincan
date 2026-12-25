use crate::app::Root;
use crate::linen::patch;
use crate::pane::kept;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashMap, sync::Arc, time::Duration};
use tincan_core::{Command, EndpointId, Place, Preview, View};

const SIDE: Pixels = px(372.);
const RIM: Pixels = px(8.);
const MOST_POPS: usize = 3;
const POPS_FOR: Duration = Duration::from_secs(6);

type Shown = (View, Option<Arc<RenderImage>>);

#[derive(Default)]
pub struct Screens {
    others: HashMap<EndpointId, Shown>,
    own: Option<Shown>,
}

pub struct Pop {
    number: usize,
    place: Place,
    from: EndpointId,
    title: String,
    text: String,
}

fn renew((view, shown): &mut Shown, window: &mut Window, cx: &mut App) {
    let picture = view.take().and_then(|new| RgbaImage::from_raw(new.width, new.height, new.bgra));
    let Some(picture) = picture else { return };
    if let Some(old) = shown.replace(Arc::new(RenderImage::new(vec![Frame::new(picture)]))) {
        cx.drop_image(old, Some(window));
    }
}

impl Screens {
    fn open(&self) -> impl Iterator<Item = (EndpointId, Option<&Arc<RenderImage>>)> {
        self.others.iter().filter(|(_, (view, _))| !view.is_closed()).map(|(id, (_, image))| (*id, image.as_ref()))
    }

    fn closed(&self) -> impl Iterator<Item = EndpointId> {
        self.others.iter().filter(|(_, (view, _))| view.is_closed()).map(|(id, _)| *id)
    }

    pub fn is_empty(&self) -> bool {
        self.open().next().is_none()
    }

    pub fn any(&self) -> bool {
        self.own.is_some() || !self.is_empty()
    }

    pub fn has(&self, id: EndpointId) -> bool {
        self.open().any(|(open, _)| open == id)
    }

    fn close(&mut self, id: EndpointId, closed: bool, cx: &mut App) {
        let Some((view, image)) = self.others.get_mut(&id) else { return };
        view.close(closed);
        if let Some(image) = image.take() {
            cx.drop_image(image, None);
        }
    }

    pub fn change(&mut self, id: EndpointId, view: Option<View>, cx: &mut App) {
        let old = match view {
            Some(view) => self.others.insert(id, (view, None)),
            None => self.others.remove(&id),
        };
        if let Some((_, Some(image))) = old {
            cx.drop_image(image, None);
        }
    }

    pub fn change_own(&mut self, view: Option<View>, cx: &mut App) {
        let old = std::mem::replace(&mut self.own, view.map(|view| (view, None)));
        if let Some((_, Some(image))) = old {
            cx.drop_image(image, None);
        }
    }

    fn refresh(&mut self, window: &mut Window, cx: &mut App) -> bool {
        let before = self.shape();
        self.others.values_mut().for_each(|shown| renew(shown, window, cx));
        self.shape() != before
    }

    fn shape(&self) -> f32 {
        let tall = self.open().filter_map(|(_, image)| image).map(|image| {
            let size = image.size(0);
            size.height.0 as f32 / size.width.0.max(1) as f32
        });
        tall.reduce(f32::max).unwrap_or(0.5625) / self.open().count().max(1) as f32
    }

    fn height(&self, wide: Pixels, most: Pixels) -> Pixels {
        ((wide - RIM * 2.) * self.shape() + RIM * 2.).min(most)
    }
}

impl Root {
    pub fn fill(&mut self, on: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.filling = on;
        self.own_fills &= on;
        if window.is_fullscreen() != on {
            window.toggle_fullscreen();
        }
        #[cfg(target_os = "android")]
        crate::android::turn(on);
        if !on {
            self.pops.clear();
        }
        if let Some(place) = self.page.filter(|_| !on && window.is_window_active()) {
            self.people.talk(place).unread = 0;
        }
        self.preview_own(window);
        self.show_controls(cx);
        cx.notify();
    }

    pub fn fill_own(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.own_fills, self.unseen) = (true, false);
        self.fill(true, window, cx);
    }

    pub fn stop_filling_nothing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let shows = if self.own_fills { self.screens.own.is_some() } else { !self.screens.is_empty() };
        if self.filling && !shows {
            self.fill(false, window, cx);
        }
    }

    pub fn pop(&mut self, place: Place, from: EndpointId, name: String, text: &str, cx: &mut Context<Self>) {
        if !self.filling || self.is_busy() {
            return;
        }
        let title = match place {
            Place::Peer(_) => name,
            Place::Group(_) => format!("{name} in {}", self.people.title(place)),
        };
        let text = text.chars().take(160).collect::<String>().replace(['\r', '\n'], " ");
        self.popped += 1;
        let number = self.popped;
        self.pops.push(Pop { number, place, from, title, text });
        if self.pops.len() > MOST_POPS {
            self.pops.remove(0);
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(POPS_FOR).await;
            this.update(cx, |root, cx| {
                root.pops.retain(|pop| pop.number != number);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn preview_own(&self, window: &Window) {
        self.handle.tell(Command::Preview(match self.sharing {
            Some(_) if self.own_fills => Preview::Whole,
            Some(_) if !self.unseen && window.is_window_active() => Preview::Small,
            _ => Preview::Off,
        }));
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
        let shows_close = !self.filling || self.controls;
        let images = self.screens.open().enumerate().map(|(n, (id, image))| {
            let picture = image.map(|image| {
                let picture = img(ImageSource::Render(image.clone())).object_fit(ObjectFit::Contain).rounded(rim);
                picture.absolute().inset_0().size_full()
            });
            let close = shows_close.then(|| {
                icon_button(("close-screen", n), "x", "Close this screen", cx)
                    .occlude()
                    .absolute()
                    .top(px(6.))
                    .left(px(6.))
                    .size(px(30.))
                    .bg(palette(cx).paper)
                    .on_click(cx.listener(move |root, _, window, cx| root.close_screen(id, true, window, cx)))
            });
            div().relative().flex_1().min_w_0().children(picture).children(close)
        });
        let images: Vec<_> = images.collect();
        div().absolute().inset(rim).flex().gap(px(4.)).children(images)
    }

    fn close_screen(&mut self, id: EndpointId, closed: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.screens.close(id, closed, cx);
        self.stop_filling_nothing(window, cx);
        cx.notify();
    }

    pub fn closed_screens(&self, place: Place, cx: &mut Context<Self>) -> Vec<Div> {
        if self.people.on_call != Some(place) {
            return Vec::new();
        }
        let cards = self.screens.closed().enumerate().map(|(n, id)| {
            let title = format!("{} is sharing", self.people.title(Place::Peer(id)));
            let watch = button(("watch-screen", n), "Watch", Tone::Quiet, cx)
                .on_click(cx.listener(move |root, _, window, cx| root.close_screen(id, false, window, cx)));
            let card = felt(16., cx).flex_none().mx(px(12.)).mb(px(10.)).p(px(10.)).flex().gap(px(14.)).items_center();
            card.child(about(title, "You closed the picture and its sound. The call goes on.", cx)).child(watch)
        });
        cards.collect()
    }

    pub fn own_picture(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let shown = self.screens.own.as_mut().and_then(|own| {
            renew(own, window, cx);
            own.1.clone()
        });
        let round = if self.own_fills { Pixels::ZERO } else { px(8.) };
        let picture = shown.map(|image| img(ImageSource::Render(image)).object_fit(ObjectFit::Contain).rounded(round));
        div().relative().size_full().children(picture.map(|picture| picture.absolute().inset_0().size_full()))
    }

    fn mirror(&self, wide: f32, window: &Window, cx: &App) -> Option<Div> {
        self.screens.own.as_ref().filter(|_| !self.unseen)?;
        let colors = palette(cx);
        let paused = (!window.is_window_active()).then(|| {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(8.))
                .bg(black().opacity(0.6))
                .text_color(white())
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .child("Paused")
        });
        let mirror = div()
            .relative()
            .flex_none()
            .w(px(wide))
            .h(px(wide * 0.5625))
            .rounded(px(8.))
            .bg(colors.stage)
            .child(div().absolute().inset_0().child(kept(&self.own_pane, window)))
            .children(paused);
        Some(mirror)
    }

    fn hide_own(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.unseen = true;
        self.preview_own(window);
        cx.notify();
    }

    pub fn own_screen(&self, place: Place, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        if self.filling || self.people.on_call != Some(place) || !self.screens.is_empty() {
            return None;
        }
        let mirror = pressable(div().id("fill-own"), "Fill the screen with yours", cx)
            .flex_none()
            .rounded(px(10.))
            .child(self.mirror(160., window, cx)?)
            .on_click(cx.listener(|root, _, window, cx| root.fill_own(window, cx)));
        let hide = button("hide-own", "Hide", Tone::Quiet, cx)
            .on_click(cx.listener(|root, _, window, cx| root.hide_own(window, cx)));
        let text = "What others see. This picture rests while you are in another window, theirs goes on.";
        let about = about("Your screen", text, cx);
        let felt = felt(16., cx).flex_none().mx(px(12.)).mb(px(10.)).p(px(10.)).flex().gap(px(14.)).items_center();
        Some(felt.child(mirror).child(about).child(hide))
    }

    fn own_tile(&self, window: &Window, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let mirror = self.mirror(200., window, cx)?;
        let hide = icon_button("hide-own", "x", "Hide your screen", cx)
            .absolute()
            .top(px(4.))
            .right(px(4.))
            .size(px(30.))
            .bg(palette(cx).paper)
            .occlude()
            .on_click(cx.listener(|root, _, window, cx| root.hide_own(window, cx)));
        let tile = pressable(div().id("own-screen"), "Fill the screen with yours", cx)
            .occlude()
            .absolute()
            .rounded(px(10.))
            .border_2()
            .border_color(white().opacity(0.35))
            .shadow_lg()
            .child(mirror)
            .child(hide)
            .on_click(cx.listener(|root, _, window, cx| root.fill_own(window, cx)));
        Some(tile)
    }

    fn popups(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let edges = edges(window);
        let wide = px(340.).min(window.viewport_size().width - px(48.));
        let pops = self.pops.iter().map(|pop| {
            let place = pop.place;
            let title = div().truncate().font_weight(FontWeight::SEMIBOLD).child(pop.title.clone());
            let text = div().truncate().text_size(px(14.)).text_color(colors.soft).child(pop.text.clone());
            let words = div().flex_1().min_w_0().child(title).when(!pop.text.is_empty(), |el| el.child(text));
            let label = format!("{}: {}", pop.title, pop.text);
            let pop_up = pressable(felt(16., cx).id(("pop", pop.number)), label, cx)
                .occlude()
                .w(wide)
                .p(px(12.))
                .flex()
                .items_center()
                .gap(px(12.))
                .child(patch(pop.from, 38.))
                .child(words)
                .on_click(cx.listener(move |root, _, window, cx| {
                    root.go(Some(place), window, cx);
                    root.fill(false, window, cx);
                }));
            arriving(("pop-in", pop.number), pop_up)
        });
        let pops: Vec<_> = pops.collect();
        let top = px(24.) + edges.top;
        div().absolute().top(top).left(px(24.) + edges.left).flex().flex_col().gap(px(8.)).children(pops)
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
        let own = if self.filling { None } else { self.own_tile(window, cx) };
        let stage = pressable(div().id("stage"), "Fill the screen", cx)
            .relative()
            .flex_none()
            .rounded(PANE)
            .border_color(edge)
            .bg(colors.stage)
            .when(!self.filling, |el| el.child(div().absolute().inset_0().child(kept(&self.pictures_pane, window))))
            .children(own.map(|own| own.bottom(px(14.)).right(px(14.))))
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
        let place = self.people.on_call.filter(|_| self.filling && (self.own_fills || !self.screens.is_empty()))?;
        let pane = if self.own_fills { &self.own_pane } else { &self.pictures_pane };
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
        let own = if self.controls && !self.own_fills { self.own_tile(window, cx) } else { None };
        let own = own.map(|own| own.top(px(24.) + edges(window).top).right(px(24.) + edges(window).right));
        let stage = div()
            .id("filled")
            .occlude()
            .absolute()
            .inset_0()
            .bg(palette(cx).stage)
            .child(div().absolute().inset_0().child(kept(pane, window)))
            .on_mouse_move(cx.listener(|root, _, _, cx| root.show_controls(cx)))
            .on_click(cx.listener(|root, _, _, cx| {
                if root.controls && cfg!(target_os = "android") {
                    root.controls = false;
                    cx.notify();
                } else {
                    root.show_controls(cx);
                }
            }));
        Some(stage.children(own).children(controls).child(self.popups(window, cx)))
    }
}
