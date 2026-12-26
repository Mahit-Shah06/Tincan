use crate::app::Root;
use crate::links::{links, open_link};
use crate::people::What;
use crate::photo;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::Frame;
use std::{collections::HashMap, sync::Arc};
use tincan_core::{Command, Look, Peek, Place};

const MOST_SHOWN: usize = 3;
const MOST_KEPT: usize = 60;
const WIDE: f32 = 400.;
const EDGE: f32 = 14.;
const TALLEST: f32 = 300.;

#[derive(Clone)]
pub struct Shown {
    link: SharedString,
    peek: Arc<Peek>,
    picture: Option<Arc<RenderImage>>,
}

#[derive(Default)]
pub struct Peeks(HashMap<String, Option<Shown>>);

impl Peeks {
    pub fn tidy(&mut self, cx: &mut App) {
        self.0.retain(|_, shown| shown.is_some());
        if self.0.len() > MOST_KEPT {
            let pictures = self.0.drain().filter_map(|(_, shown)| shown?.picture);
            pictures.for_each(|picture| cx.drop_image(picture, None));
        }
    }
}

impl Root {
    pub fn peeks(&mut self, place: Place, ix: usize) -> Vec<Shown> {
        if self.people.saved.plain_links {
            return Vec::new();
        }
        let entry = self.people.talks.get(&place).and_then(|talk| talk.entries.get(ix));
        let Some(What::Text(_, text)) = entry.map(|entry| &entry.what) else { return Vec::new() };
        let mut wanted: Vec<&str> = Vec::new();
        for at in links(text) {
            if wanted.len() < MOST_SHOWN && !wanted.contains(&&text[at.clone()]) {
                wanted.push(&text[at]);
            }
        }
        let mut shown = Vec::new();
        for link in wanted {
            match self.peeks.0.get(link) {
                Some(peek) => shown.extend(peek.clone()),
                None if self.people.saved.online => {
                    self.peeks.0.insert(link.to_owned(), None);
                    self.handle.tell(Command::Peek(link.to_owned()));
                }
                None => {}
            }
        }
        shown
    }

    pub fn peeked(&mut self, link: String, peek: Arc<Peek>, cx: &mut Context<Self>) {
        let seen = peek.clone();
        let made = cx.background_spawn(async move {
            let picture = photo::read(seen.picture.as_deref()?);
            picture.inspect_err(|error| log::info!("the picture of a link is not shown: {error:#}")).ok()
        });
        cx.spawn(async move |this, cx| {
            let picture = made.await.map(|picture| Arc::new(RenderImage::new(vec![Frame::new(picture)])));
            this.update(cx, |root, cx| {
                if picture.is_none() && peek.title.is_empty() {
                    return;
                }
                let shown = Shown { link: link.clone().into(), peek, picture };
                if let Some(Some(Shown { picture: Some(old), .. })) = root.peeks.0.insert(link, Some(shown)) {
                    cx.drop_image(old, None);
                }
                if let Some(place) = root.page {
                    root.people.talk(place).list.remeasure();
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn peek_card(&self, mark: u64, shown: Shown, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let Shown { link, peek, picture } = shown;
        let bare = peek.title.is_empty();
        let wide = WIDE - 2. * EDGE;
        let is_small = peek.look == Look::Small;
        let framed = |picture: Arc<RenderImage>, fit| {
            img(ImageSource::Render(picture)).object_fit(fit).rounded(px(8.)).absolute().inset_0().size_full()
        };
        let (beside, below) = match picture {
            Some(picture) if is_small => {
                let small = div().relative().flex_none().size(px(76.)).child(framed(picture, ObjectFit::Cover));
                (Some(small), None)
            }
            Some(picture) => {
                let size = picture.size(0);
                let is_film = peek.look == Look::Film;
                let tall = if is_film { 9. / 16. } else { size.height.0 as f32 / size.width.0.max(1) as f32 };
                let fit = if bare { ObjectFit::Contain } else { ObjectFit::Cover };
                let play = is_film.then(|| {
                    let sign = div().flex().items_center().justify_center().size(px(52.)).rounded(px(26.));
                    let sign = sign.bg(colors.thread).shadow_md().child(icon("play", 22., colors.on_thread));
                    div().absolute().inset_0().flex().items_center().justify_center().child(sign)
                });
                let large = div().relative().w_full().h(px((wide * tall).min(TALLEST)));
                (None, Some(large.child(framed(picture, fit)).children(play)))
            }
            None => (None, None),
        };
        let words = (!bare).then(|| {
            let small = || div().text_size(px(13.)).line_height(px(18.)).text_color(colors.soft);
            let about = (!peek.about.is_empty()).then(|| small().line_clamp(3).child(peek.about.clone()));
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(3.))
                .child(small().truncate().child(peek.site.clone()))
                .child(div().font_weight(FontWeight::SEMIBOLD).line_clamp(2).child(peek.title.clone()))
                .children(about)
        });
        let label = if bare { peek.site.clone() } else { format!("{}: {}", peek.site, peek.title) };
        let card = felt(EDGE, cx).id(ElementId::Name(format!("peek-{mark}-{link}").into()));
        pressable(card, label, cx)
            .w(px(WIDE))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(EDGE))
            .children(words.map(|words| div().flex().items_start().gap(px(12.)).child(words).children(beside)))
            .children(below)
            .on_click(cx.listener(move |root, _, _, cx| {
                if root.was_swiped(mark) {
                    return;
                }
                cx.stop_propagation();
                open_link(&link, cx);
            }))
    }
}
