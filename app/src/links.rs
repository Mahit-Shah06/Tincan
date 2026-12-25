use crate::mention::mentions;
use gpui::{prelude::*, *};
use std::ops::Range;

pub fn links(text: &str) -> Vec<Range<usize>> {
    let ends = |letter: char| letter.is_whitespace() || matches!(letter, '<' | '>' | '"');
    let mut found = Vec::new();
    let mut from = 0;
    for word in text.split_inclusive(ends) {
        let opening = |letter: char| ends(letter) || matches!(letter, '(' | '[' | '{' | '\'');
        let start = from + word.len() - word.trim_start_matches(opening).len();
        let link = without_the_end(word.trim_matches(opening));
        let rest = link.strip_prefix("https://").or_else(|| link.strip_prefix("http://"));
        if rest.is_some_and(|rest| rest.starts_with(char::is_alphanumeric)) {
            found.push(start..start + link.len());
        }
        from += word.len();
    }
    found
}

fn without_the_end(mut link: &str) -> &str {
    while let Some(last) = link.chars().last() {
        let opened = |open: char| link.matches(open).count() >= link.matches(last).count();
        let stays = match last {
            ')' => opened('('),
            ']' => opened('['),
            '}' => opened('{'),
            '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*' => false,
            _ => true,
        };
        if stays {
            break;
        }
        link = &link[..link.len() - last.len_utf8()];
    }
    link
}

pub fn linked(mark: u64, text: SharedString, names: &[String], ink: Hsla) -> AnyElement {
    let found = links(&text);
    let mut called = mentions(&text, names);
    called.retain(|(at, _)| found.iter().all(|link| link.end <= at.start || at.end <= link.start));
    if found.is_empty() && called.is_empty() {
        return text.into_any_element();
    }
    let urls: Vec<_> = found.iter().map(|at| text[at.clone()].to_owned()).collect();
    let line = UnderlineStyle { thickness: px(1.), ..Default::default() };
    let line = HighlightStyle { underline: Some(line), ..Default::default() };
    let mut lines: Vec<_> = found.iter().map(|at| (at.clone(), line)).collect();
    lines.extend(called.into_iter().map(|(at, who)| {
        let ground = (who == 0).then(|| ink.opacity(0.16));
        let name =
            HighlightStyle { font_weight: Some(FontWeight::BOLD), background_color: ground, ..Default::default() };
        (at, name)
    }));
    lines.sort_by_key(|(at, _)| at.start);
    InteractiveText::new(("links", mark), StyledText::new(text).with_highlights(lines))
        .on_click(found, move |ix, _, cx| {
            cx.stop_propagation();
            open_link(&urls[ix], cx);
        })
        .into_any_element()
}

#[cfg(not(target_os = "android"))]
pub fn open_link(url: &str, cx: &App) {
    cx.open_url(url);
}

#[cfg(target_os = "android")]
pub fn open_link(url: &str, _: &App) {
    crate::android::open_link(url);
}

#[cfg(test)]
mod tests {
    use super::links;

    fn found(text: &str) -> Vec<&str> {
        links(text).into_iter().map(|at| &text[at]).collect()
    }

    #[test]
    fn finds_links_and_leaves_what_is_around_them() {
        assert_eq!(
            found("see https://a.example/x?y=1, or http://b.example."),
            ["https://a.example/x?y=1", "http://b.example"]
        );
        assert_eq!(found("(https://a.example/of_(thing))"), ["https://a.example/of_(thing)"]);
        assert_eq!(found("één\nhttps://ä.example/ü <https://c.example>"), ["https://ä.example/ü", "https://c.example"]);
        assert!(found("https:// file:///etc javascript:x http nothttps://a.example").is_empty());
    }
}
