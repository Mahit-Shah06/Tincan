use crate::app::Root;
use crate::clock;
use crate::input::{FieldEvent, TextField};
use crate::linen::patch;
use crate::sheet::{Search, SearchHere};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Command, Place, Shown};

const SHORTEST: usize = 2;

pub struct Hunt {
    field: Entity<TextField>,
    hits: Option<Vec<Shown>>,
    _typing: Subscription,
}

impl Root {
    pub fn search_here(&mut self, _: &SearchHere, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.is_none() {
            return self.search(&Search, window, cx);
        }
        self.close_sheet(cx);
        let hunt = self.hunt.get_or_insert_with(|| {
            let field = cx.new(|cx| TextField::new("Search in this chat", cx));
            let typing = cx.subscribe(&field, |root: &mut Self, _, event, cx| {
                if matches!(event, FieldEvent::Changed) {
                    root.seek_here(cx);
                }
            });
            Hunt { field, hits: None, _typing: typing }
        });
        window.focus(&hunt.field.focus_handle(cx), cx);
        cx.notify();
    }

    fn sought_here(&self, cx: &App) -> Option<String> {
        let text = self.hunt.as_ref()?.field.read(cx).text().trim().to_owned();
        (text.chars().count() >= SHORTEST).then_some(text)
    }

    fn seek_here(&mut self, cx: &mut Context<Self>) {
        match (self.page, self.sought_here(cx)) {
            (Some(place), Some(text)) => self.handle.tell(Command::Seek(place, text)),
            _ => self.hunt.iter_mut().for_each(|hunt| hunt.hits = None),
        }
        cx.notify();
    }

    pub fn hits(&mut self, place: Place, sought: &str, shown: &[Shown], cx: &App) {
        let is_asked = self.page == Some(place) && self.sought_here(cx).as_deref() == Some(sought);
        if let Some(hunt) = self.hunt.as_mut().filter(|_| is_asked) {
            hunt.hits = Some(shown.to_vec());
        }
    }

    pub fn end_hunt(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunt = None;
        window.focus(&self.resting(cx), cx);
        cx.notify();
    }

    pub fn jump(&mut self, place: Place, mark: u64) {
        let talk = self.people.talk(place);
        let Some(ix) = talk.place_of(mark) else {
            self.wanted = Some(mark);
            return self.handle.tell(Command::Back(place, Some(mark)));
        };
        self.wanted = None;
        self.glide = None;
        self.picked = Some(mark);
        talk.list.remeasure();
        talk.list.scroll_to(ListOffset { item_ix: ix, offset_in_item: Pixels::ZERO });
    }

    pub fn hunting(&self, cx: &mut Context<Self>) -> Option<Div> {
        let hunt = self.hunt.as_ref()?;
        let close = icon_button("end-hunt", "x", "Close the search", cx)
            .on_click(cx.listener(|root, _, window, cx| root.end_hunt(window, cx)));
        let bar = felt(16., cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .mx(px(12.))
            .mt(px(10.))
            .py(px(6.))
            .pl(px(16.))
            .pr(px(6.))
            .child(icon("search", 18., palette(cx).soft))
            .child(div().flex_1().min_w_0().child(hunt.field.clone()))
            .child(close);
        Some(bar)
    }

    pub fn found_here(&self, place: Place, cx: &mut Context<Self>) -> Option<AnyElement> {
        let hits = self.hunt.as_ref()?.hits.as_ref()?;
        let colors = palette(cx);
        if hits.is_empty() {
            let nothing = div().size_full().flex().items_center().justify_center().p(px(30.));
            return Some(nothing.text_color(colors.soft).child("Nothing here says that.").into_any_element());
        }
        let hits: Vec<_> = hits.iter().map(|hit| self.hit(place, hit, cx)).collect();
        let within = div().w_full().max_w(px(720.)).flex().flex_col().gap(px(2.)).children(hits);
        let hits = div().id("hits").size_full().overflow_y_scroll().p(px(14.)).flex().flex_col().items_center();
        Some(hits.child(within).into_any_element())
    }

    fn hit(&self, place: Place, hit: &Shown, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let (mark, from, text) = match hit {
            Shown::Said(said) => (said.mark, said.from, said.text.clone()),
            Shown::Files(transfer) => {
                let from = self.me.filter(|_| transfer.mine).unwrap_or(transfer.key.peer);
                let text = match transfer.voice() {
                    Some(lasted) => format!("Voice message, {}", clock::lasted(lasted)),
                    None if transfer.is_sticker() => "Sticker".into(),
                    None => transfer.names.join(", "),
                };
                (transfer.key.id, from, text)
            }
        };
        let who = if self.me == Some(from) { "You".into() } else { self.people.face(from).name };
        let day = clock::day(hit.at()).map(clock::day_name).unwrap_or_default();
        let heading = div()
            .flex()
            .gap(px(8.))
            .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(who.clone()))
            .child(
                div()
                    .flex_none()
                    .text_size(px(13.))
                    .text_color(colors.soft)
                    .child(format!("{day}, {}", clock::time(hit.at()))),
            );
        pressable(div().id(("hit", mark)), format!("{who}, {day}: {text}"), cx)
            .w_full()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(12.))
            .p(px(10.))
            .rounded(RADIUS)
            .hover(move |s| s.bg(colors.ink.opacity(0.08)))
            .child(patch(from, 36.))
            .child(div().flex_1().min_w_0().child(heading).child(div().line_clamp(2).child(text)))
            .on_click(cx.listener(move |root, _, window, cx| {
                root.jump(place, mark);
                root.end_hunt(window, cx);
            }))
    }
}
