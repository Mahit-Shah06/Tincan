use crate::app::Root;
use crate::input::{FieldEvent, TextField};
use crate::sticker::{Sticker, forget};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::sync::LazyLock;

const ACROSS: usize = 9;
const TILE: f32 = 40.;
const TALL: f32 = 300.;
const EVERYWHERE: Pixels = px(20_000.);

type Emoji = (&'static str, &'static str);

static ALL: LazyLock<Vec<(&str, Vec<Emoji>)>> = LazyLock::new(|| {
    let mut groups: Vec<(&str, Vec<Emoji>)> = Vec::new();
    for line in include_str!("../assets/emoji.txt").lines() {
        match (line.strip_prefix("# "), groups.last_mut()) {
            (Some(heading), _) => groups.push((heading, Vec::new())),
            (None, Some((_, emojis))) => emojis.extend(line.split_once(' ')),
            (None, None) => {}
        }
    }
    groups
});

#[derive(Clone)]
enum Row {
    Heading(&'static str),
    Emojis(Vec<Emoji>),
}

pub struct Tray {
    find: Entity<TextField>,
    rows: Vec<Row>,
    scroll: UniformListScrollHandle,
    sticks: bool,
    pub stickers: Vec<Sticker>,
    _found: Subscription,
}

fn rows(find: &str) -> Vec<Row> {
    let words: Vec<_> = find.split_whitespace().map(str::to_lowercase).collect();
    let mut rows = Vec::new();
    for (heading, emojis) in ALL.iter() {
        let fits = |(_, name): &&Emoji| words.iter().all(|word| name.to_lowercase().contains(word));
        let found: Vec<_> = emojis.iter().filter(fits).copied().collect();
        if !found.is_empty() {
            rows.push(Row::Heading(heading));
            rows.extend(found.chunks(ACROSS).map(|row| Row::Emojis(row.to_vec())));
        }
    }
    rows
}

impl Root {
    pub fn emojis(&self, cx: &mut Context<Self>) -> Div {
        let open = icon_button("emojis", "smile", "Emojis and stickers", cx)
            .on_click(cx.listener(|root, _, window, cx| root.open_tray(window, cx)));
        div().relative().flex_none().child(open).children(self.tray.as_ref().map(|tray| {
            let behind = div()
                .id("close-tray")
                .occlude()
                .size(EVERYWHERE)
                .on_click(cx.listener(|root, _, window, cx| root.close_tray(window, cx)));
            let behind = anchored().position(point(Pixels::ZERO, Pixels::ZERO)).child(behind);
            let tray = anchored()
                .anchor(Anchor::BottomRight)
                .snap_to_window_with_margin(px(10.))
                .child(div().pb(px(16.)).child(self.laid_out(tray, cx)));
            div()
                .absolute()
                .top_0()
                .right_0()
                .child(deferred(behind).with_priority(1))
                .child(deferred(tray).with_priority(2))
        }))
    }

    fn laid_out(&self, tray: &Tray, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let (rows, root) = (tray.rows.clone(), cx.entity());
        let nothing = rows.is_empty().then(|| {
            let says = div().text_color(colors.soft).child("No emoji is called that.");
            div().absolute().inset_0().flex().items_center().justify_center().child(says)
        });
        let list = uniform_list("tray", rows.len(), move |shown, _, cx| {
            shown.map(|ix| root.update(cx, |root, cx| root.row_of_emojis(&rows[ix], cx))).collect()
        });
        let page = |label: &'static str, sticks: bool| {
            chip(label, label, tray.sticks == sticks, cx).on_click(cx.listener(move |root, _, _, cx| {
                if let Some(tray) = &mut root.tray {
                    tray.sticks = sticks;
                }
                cx.notify();
            }))
        };
        div()
            .occlude()
            .w(px(TILE * ACROSS as f32 + 22.))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(16.))
            .bg(colors.paper)
            .border_1()
            .border_color(colors.ink.opacity(0.18))
            .text_color(colors.ink)
            .shadow_lg()
            .child(div().flex().gap(px(6.)).child(page("Emojis", false)).child(page("Stickers", true)))
            .map(|el| match tray.sticks {
                true => el.child(div().h(px(TALL + 48.)).child(self.stickers(&tray.stickers, cx))),
                false => {
                    let field = div().px(px(12.)).py(px(8.)).rounded(RADIUS).bg(colors.ink.opacity(0.08));
                    let list = list.track_scroll(&tray.scroll).size_full();
                    el.child(field.child(tray.find.clone()))
                        .child(div().relative().h(px(TALL)).child(list).children(nothing))
                }
            })
            .with_spring("tray", SpringAnimation::new(lively()).to(1.).from(0.), |el, shown: f32| {
                el.relative().top(px((1. - shown) * 22.)).opacity(shown.clamp(0., 1.))
            })
    }

    fn row_of_emojis(&self, row: &Row, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let line = div().h(px(TILE)).flex().items_center();
        match row {
            Row::Heading(heading) => line
                .px(px(6.))
                .items_end()
                .pb(px(6.))
                .text_color(colors.soft)
                .child(div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(*heading)),
            Row::Emojis(emojis) => line.children(emojis.iter().copied().map(|(emoji, name)| {
                pressable(div().id(name), name, cx)
                    .size(px(TILE))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(RADIUS)
                    .text_size(px(24.))
                    .line_height(px(30.))
                    .hover(move |s| s.bg(colors.ink.opacity(0.14)))
                    .active(|s| s.opacity(0.6))
                    .tooltip(move |_, cx| cx.new(|_| Tip(name)).into())
                    .child(emoji)
                    .on_click(cx.listener(move |root, _, window, cx| {
                        root.composer.update(cx, |field, cx| field.insert(emoji, window, cx));
                    }))
            })),
        }
    }

    fn open_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let find = cx.new(|cx| TextField::new("Find an emoji", cx));
        let found = cx.subscribe_in(&find, window, |root, field, event, window, cx| {
            let Some(tray) = &mut root.tray else { return };
            tray.rows = rows(field.read(cx).text());
            tray.scroll.scroll_to_item(0, ScrollStrategy::Top);
            let first = tray.rows.iter().find_map(|row| match row {
                Row::Emojis(emojis) => emojis.first().copied(),
                Row::Heading(_) => None,
            });
            if let (FieldEvent::Submitted, Some((emoji, _))) = (event, first) {
                root.composer.update(cx, |field, cx| field.insert(emoji, window, cx));
                root.close_tray(window, cx);
            }
            cx.notify();
        });
        window.focus(&find.focus_handle(cx), cx);
        let scroll = UniformListScrollHandle::new();
        self.tray = Some(Tray { find, rows: rows(""), scroll, sticks: false, stickers: Vec::new(), _found: found });
        self.load_stickers(cx);
        cx.notify();
    }

    pub fn drop_tray(&mut self, cx: &mut App) -> bool {
        let Some(tray) = self.tray.take() else { return false };
        forget(tray.stickers, cx);
        true
    }

    pub fn close_tray(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drop_tray(cx) {
            window.focus(&self.composer.focus_handle(cx), cx);
            cx.notify();
        }
    }
}
