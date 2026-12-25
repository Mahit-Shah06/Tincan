use crate::app::Root;
use crate::card::acts;
use crate::photo;
use crate::sheet::{Sheet, Tab};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{DynamicImage, Frame};
use std::sync::Arc;
use tincan_core::{Command, Profile};

const FRAME: f32 = 300.;
const SMALL: f32 = 72.;
const CLOSEST: f32 = 6.;

pub struct Crop {
    whole: Arc<DynamicImage>,
    shown: Arc<RenderImage>,
    zoom: f32,
    middle: Point<f32>,
    held: Option<Point<Pixels>>,
}

impl Crop {
    fn new(whole: DynamicImage) -> Self {
        let shown = Arc::new(RenderImage::new(vec![Frame::new(photo::small(&whole))]));
        let middle = point(0.5, 0.5);
        Self { whole: Arc::new(whole), shown, zoom: 1., middle, held: None }
    }

    fn sides(&self) -> Size<f32> {
        let (wide, tall) = (self.whole.width() as f32, self.whole.height() as f32);
        let side = wide.min(tall) / self.zoom;
        size(side / wide, side / tall)
    }

    fn settle(&mut self) {
        let sides = self.sides();
        self.middle.x = self.middle.x.clamp(sides.width / 2., 1. - sides.width / 2.);
        self.middle.y = self.middle.y.clamp(sides.height / 2., 1. - sides.height / 2.);
    }

    fn zoom_by(&mut self, by: f32) {
        self.zoom = (self.zoom * by).clamp(1., CLOSEST);
        self.settle();
    }

    fn pull(&mut self, to: Point<Pixels>) {
        let Some(from) = self.held.replace(to) else { return };
        let sides = self.sides();
        self.middle.x -= f32::from(to.x - from.x) / FRAME * sides.width;
        self.middle.y -= f32::from(to.y - from.y) / FRAME * sides.height;
        self.settle();
    }

    fn view(&self, side: f32) -> Div {
        let sides = self.sides();
        let (wide, tall) = (side / sides.width, side / sides.height);
        let picture = img(ImageSource::Render(self.shown.clone()))
            .absolute()
            .left(px(side / 2. - self.middle.x * wide))
            .top(px(side / 2. - self.middle.y * tall))
            .w(px(wide))
            .h(px(tall))
            .object_fit(ObjectFit::Fill);
        div().relative().flex_none().size(px(side)).overflow_hidden().child(picture)
    }
}

impl Root {
    pub fn choose_photo(&self, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Use".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = chosen.await else { return };
            let Some(path) = paths.into_iter().next() else { return };
            let made = cx.background_executor().spawn(async move { photo::open(&path).map(Crop::new) }).await;
            this.update(cx, |root, cx| match made {
                Ok(crop) => root.show_sheet(Sheet::Photo(crop), cx),
                Err(error) => root.say(format!("This picture cannot be used. {error:#}"), cx),
            })
            .ok();
        })
        .detach();
    }

    fn change_crop(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut Crop)) {
        if let Some(Sheet::Photo(crop)) = &mut self.sheet {
            change(crop);
            cx.notify();
        }
    }

    fn use_photo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Sheet::Photo(crop)) = &self.sheet else { return };
        let (whole, middle, sides) = (crop.whole.clone(), crop.middle, crop.sides());
        self.open_settings(Tab::You, window, cx);
        cx.spawn(async move |this, cx| {
            let photo = cx.background_executor().spawn(async move { photo::cut(&whole, middle, sides) }).await;
            this.update(cx, |root, cx| match photo {
                Ok(photo) => root.handle.tell(Command::Profile(Profile { photo, ..root.my_profile() })),
                Err(error) => root.say(format!("This picture cannot be used. {error:#}"), cx),
            })
            .ok();
        })
        .detach();
    }

    pub fn crop(&self, crop: &Crop, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let frame = crop
            .view(FRAME)
            .id("crop")
            .cursor(if crop.held.is_some() { CursorStyle::ClosedHand } else { CursorStyle::OpenHand })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|root, event: &MouseDownEvent, _, cx| {
                    root.change_crop(cx, |crop| crop.held = Some(event.position));
                }),
            )
            .on_mouse_move(cx.listener(|root, event: &MouseMoveEvent, _, cx| {
                if matches!(&root.sheet, Some(Sheet::Photo(Crop { held: Some(_), .. }))) {
                    root.change_crop(cx, |crop| match event.pressed_button {
                        Some(MouseButton::Left) => crop.pull(event.position),
                        _ => crop.held = None,
                    });
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|root, _, _, cx| root.change_crop(cx, |crop| crop.held = None)))
            .on_scroll(cx.listener(|root, event: &ScrollEvent, _, cx| {
                let up = f32::from(event.delta.pixel_delta(px(20.)).y);
                root.change_crop(cx, |crop| crop.zoom_by((up / 240.).exp()));
                cx.stop_propagation();
            }))
            .on_pinch(cx.listener(|root, event: &PinchEvent, _, cx| {
                root.change_crop(cx, |crop| crop.zoom_by(1. + event.delta));
            }));
        let zoom = |name: &'static str, label: &'static str, by: f32| {
            icon_button(name, name, label, cx)
                .on_click(cx.listener(move |root, _, _, cx| root.change_crop(cx, |crop| crop.zoom_by(by))))
        };
        let beside = div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.))
            .child(crop.view(SMALL))
            .child(div().flex().child(zoom("minus", "Smaller", 0.8)).child(zoom("plus", "Larger", 1.25)));
        let save = button("use-photo", "Use it", Tone::Thread, cx)
            .on_click(cx.listener(|root, _, window, cx| root.use_photo(window, cx)));
        let other = button("other-photo", "Another one", Tone::Quiet, cx)
            .on_click(cx.listener(|root, _, _, cx| root.choose_photo(cx)));
        let back = button("no-crop", "Back", Tone::Quiet, cx)
            .on_click(cx.listener(|root, _, window, cx| root.open_settings(Tab::You, window, cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .text_color(colors.soft)
                    .child("Drag the picture to move it, and scroll to come closer. Your friends see it at once."),
            )
            .child(div().flex().flex_wrap().items_center().justify_center().gap(px(24.)).child(frame).child(beside))
            .child(acts().child(save).child(other).child(back))
    }

    pub fn drop_crop(crop: Crop, cx: &mut Context<Self>) {
        cx.drop_image(crop.shown, None);
    }
}
