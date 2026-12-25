use crate::app::Root;
use crate::linen::patch;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::ops::Range;
use tincan_core::{EndpointId, Place};

const MOST: usize = 6;

pub struct Mention {
    place: Place,
    range: Range<usize>,
    fits: Vec<(EndpointId, String)>,
    chosen: usize,
}

fn starts(text: &str) -> impl DoubleEndedIterator<Item = usize> {
    let opens = |before: &str| before.chars().next_back().is_none_or(|last| !last.is_alphanumeric() && last != '/');
    text.match_indices('@').map(|(at, _)| at).filter(move |at| opens(&text[..*at]))
}

fn reach(text: &str, name: &str) -> Option<usize> {
    let mut letters = text.char_indices();
    for wanted in name.chars() {
        let (_, letter) = letters.next()?;
        if !letter.to_lowercase().eq(wanted.to_lowercase()) {
            return None;
        }
    }
    let rest = letters.as_str();
    (!name.is_empty() && !rest.starts_with(char::is_alphanumeric)).then(|| text.len() - rest.len())
}

pub fn mentions(text: &str, names: &[String]) -> Vec<(Range<usize>, usize)> {
    let mut found: Vec<(Range<usize>, usize)> = Vec::new();
    for at in starts(text) {
        let reached = names.iter().enumerate().filter_map(|(ix, name)| Some((reach(&text[at + 1..], name)?, ix)));
        if let Some((long, ix)) = reached.max_by_key(|(long, ix)| (*long, usize::MAX - ix)) {
            found.push((at..at + 1 + long, ix));
        }
    }
    found
}

impl Root {
    pub fn callable(&self, place: Place) -> Vec<String> {
        let Place::Group(_) = place else { return Vec::new() };
        let others = self.people.others(place).into_iter().map(|face| self.people.own_name(face.id));
        [self.people.saved.name.clone()].into_iter().chain(others).collect()
    }

    pub fn mentions_me(&self, place: Place, text: &str) -> bool {
        mentions(text, &self.callable(place)).iter().any(|(_, ix)| *ix == 0)
    }

    pub fn look_for_mention(&mut self, cx: &mut Context<Self>) {
        self.mention = self.page.and_then(|place| self.mention_at_cursor(place, cx));
        let steers = self.mention.is_some();
        self.composer.update(cx, |field, _| field.steers = steers);
    }

    fn mention_at_cursor(&self, place: Place, cx: &App) -> Option<Mention> {
        let Place::Group(_) = place else { return None };
        let field = self.composer.read(cx);
        let before = &field.text()[..field.cursor()];
        let at = starts(before).next_back()?;
        let sought = before[at + 1..].to_lowercase();
        let mut fits = Vec::new();
        for face in self.people.others(place) {
            let name = self.people.own_name(face.id);
            if sought.strip_suffix(' ') == Some(&name.to_lowercase()) {
                return None;
            }
            let names = [&name, &face.name].map(|name| name.to_lowercase());
            let starts = |name: &String| name.starts_with(&sought) || name.contains(&format!(" {sought}"));
            if names.iter().any(starts) {
                fits.push((face.id, name));
            }
        }
        fits.sort_by_cached_key(|(_, name)| name.to_lowercase());
        fits.truncate(MOST);
        (!fits.is_empty()).then_some(Mention { place, range: at..before.len(), fits, chosen: 0 })
    }

    pub fn steer_mention(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(mention) = &mut self.mention {
            mention.chosen = mention.chosen.saturating_add_signed(by).min(mention.fits.len() - 1);
            cx.notify();
        }
    }

    pub fn drop_mention(&mut self, cx: &mut Context<Self>) -> bool {
        self.composer.update(cx, |field, _| field.steers = false);
        self.mention.take().is_some()
    }

    pub fn put_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(mut mention) = self.mention.take() else { return false };
        let (_, name) = mention.fits.swap_remove(mention.chosen);
        self.composer.update(cx, |field, cx| field.replace(mention.range, &format!("@{name} "), window, cx));
        window.focus(&self.composer.focus_handle(cx), cx);
        true
    }

    pub fn mention_list(&self, place: Place, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let colors = palette(cx);
        let mention = self.mention.as_ref().filter(|mention| mention.place == place)?;
        let rows = mention.fits.iter().enumerate().map(|(ix, (id, name))| {
            let shown = self.people.face(*id).name;
            let nick = (shown != *name).then(|| div().text_color(colors.soft).truncate().child(shown));
            pressable(div().id(("mention", ix)), name.clone(), cx)
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(10.))
                .py(px(6.))
                .rounded(RADIUS)
                .when(ix == mention.chosen, |el| el.bg(colors.ink.opacity(0.1)))
                .hover(move |el| el.bg(colors.ink.opacity(0.14)))
                .child(patch(*id, 26.))
                .child(div().min_w_0().truncate().font_weight(FontWeight::SEMIBOLD).child(name.clone()))
                .children(nick)
                .on_click(cx.listener(move |root, _, window, cx| {
                    if let Some(mention) = &mut root.mention {
                        mention.chosen = ix;
                    }
                    root.put_mention(window, cx);
                }))
        });
        let list = div()
            .occlude()
            .w(px(280.))
            .p(px(6.))
            .flex()
            .flex_col()
            .rounded(px(14.))
            .bg(colors.paper)
            .border_1()
            .border_color(colors.ink.opacity(0.18))
            .text_color(colors.ink)
            .shadow_lg()
            .children(rows);
        let list = arriving("mentions", list);
        let above = anchored().anchor(Anchor::BottomLeft).snap_to_window_with_margin(px(10.));
        let above = above.child(div().pb(px(18.)).child(list));
        Some(div().absolute().top_0().left_0().child(deferred(above).with_priority(1)))
    }
}

#[cfg(test)]
mod tests {
    use super::mentions;

    #[test]
    fn finds_the_longest_name_and_whole_words_only() {
        let names = ["Sam", "Sam Smith", "Élodie"].map(String::from);
        let found = |text: &str| mentions(text, &names).into_iter().map(|(at, ix)| (text[at].to_owned(), ix)).collect();
        let found = |text: &str| -> Vec<(String, usize)> { found(text) };
        assert_eq!(found("hey @sam smith, and (@ÉLODIE)"), [("@sam smith".into(), 1), ("@ÉLODIE".into(), 2)]);
        assert_eq!(found("@Sam: look"), [("@Sam".into(), 0)]);
        assert!(found("@Samuel me@sam https://x.example/@sam @").is_empty());
    }
}
