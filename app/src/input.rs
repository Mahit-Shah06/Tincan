use crate::theme::palette;
use gpui::{
    App, AvailableSpace, Bounds, ClipboardEntry, ClipboardItem, Context, CursorStyle, ElementId, ElementInputHandler,
    Entity, EntityInputHandler, EventEmitter, FocusHandle, Focusable, GlobalElementId, InspectorElementId, KeyBinding,
    LayoutId, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PaintQuad, Pixels, Point, Role, ScrollHandle,
    SharedString, Style, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window, WrappedLine, actions, div, fill,
    point, prelude::*, px, relative, size,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

const DOT: &str = "•";
const TALL: Pixels = px(26.);
const MOST_LINES: f32 = 6.;
const MOST_STEPS: usize = 200;

actions!(
    text_field,
    [
        Backspace,
        Delete,
        Left,
        Right,
        Up,
        Down,
        SelectLeft,
        SelectRight,
        SelectUp,
        SelectDown,
        SelectAll,
        WordLeft,
        WordRight,
        SelectWordLeft,
        SelectWordRight,
        DeleteWordLeft,
        DeleteWordRight,
        DeleteToHome,
        Home,
        End,
        SelectHome,
        SelectEnd,
        Top,
        Bottom,
        SelectTop,
        SelectBottom,
        Undo,
        Redo,
        Paste,
        Cut,
        Copy,
        Submit,
        NewLine
    ]
);

macro_rules! command {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("cmd-", $key) } else { concat!("ctrl-", $key) }
    };
}
pub(crate) use command;

macro_rules! by_word {
    ($key:literal) => {
        if cfg!(target_os = "macos") { concat!("alt-", $key) } else { concat!("ctrl-", $key) }
    };
}

pub fn bind_keys(cx: &mut App) {
    let field = Some("TextField");
    cx.bind_keys([
        KeyBinding::new("backspace", Backspace, field),
        KeyBinding::new("delete", Delete, field),
        KeyBinding::new("left", Left, field),
        KeyBinding::new("right", Right, field),
        KeyBinding::new("up", Up, field),
        KeyBinding::new("down", Down, field),
        KeyBinding::new("shift-up", SelectUp, field),
        KeyBinding::new("shift-down", SelectDown, field),
        KeyBinding::new("shift-left", SelectLeft, field),
        KeyBinding::new("shift-right", SelectRight, field),
        KeyBinding::new(command!("a"), SelectAll, field),
        KeyBinding::new(command!("v"), Paste, field),
        KeyBinding::new(command!("c"), Copy, field),
        KeyBinding::new(command!("x"), Cut, field),
        KeyBinding::new("shift-insert", Paste, field),
        KeyBinding::new("ctrl-insert", Copy, field),
        KeyBinding::new("shift-delete", Cut, field),
        KeyBinding::new("shift-backspace", Backspace, field),
        KeyBinding::new("home", Home, field),
        KeyBinding::new("end", End, field),
        KeyBinding::new("shift-home", SelectHome, field),
        KeyBinding::new("shift-end", SelectEnd, field),
        KeyBinding::new(command!("home"), Top, field),
        KeyBinding::new(command!("end"), Bottom, field),
        KeyBinding::new(command!("shift-home"), SelectTop, field),
        KeyBinding::new(command!("shift-end"), SelectBottom, field),
        KeyBinding::new(command!("z"), Undo, field),
        KeyBinding::new(command!("shift-z"), Redo, field),
        KeyBinding::new(command!("y"), Redo, field),
        KeyBinding::new(by_word!("left"), WordLeft, field),
        KeyBinding::new(by_word!("right"), WordRight, field),
        KeyBinding::new(by_word!("shift-left"), SelectWordLeft, field),
        KeyBinding::new(by_word!("shift-right"), SelectWordRight, field),
        KeyBinding::new(by_word!("backspace"), DeleteWordLeft, field),
        KeyBinding::new(by_word!("delete"), DeleteWordRight, field),
        KeyBinding::new("enter", Submit, field),
        KeyBinding::new("shift-enter", NewLine, field),
    ]);
    #[cfg(target_os = "macos")]
    cx.bind_keys([
        KeyBinding::new("cmd-left", Home, field),
        KeyBinding::new("cmd-right", End, field),
        KeyBinding::new("cmd-up", Top, field),
        KeyBinding::new("cmd-down", Bottom, field),
        KeyBinding::new("cmd-shift-left", SelectHome, field),
        KeyBinding::new("cmd-shift-right", SelectEnd, field),
        KeyBinding::new("cmd-shift-up", SelectTop, field),
        KeyBinding::new("cmd-shift-down", SelectBottom, field),
        KeyBinding::new("cmd-backspace", DeleteToHome, field),
    ]);
}

pub enum FieldEvent {
    Changed,
    Submitted,
    Steered(isize),
    Recalled,
    Pasted(ClipboardItem),
}

#[derive(Default)]
struct Laid(Vec<WrappedLine>);

impl Laid {
    fn tall(&self) -> Pixels {
        self.0.iter().map(|line| line.size(TALL).height).sum()
    }

    fn place_of(&self, ix: usize) -> Point<Pixels> {
        let (mut start, mut top) = (0, Pixels::ZERO);
        for line in &self.0 {
            if ix <= start + line.len() {
                let at = line.position_for_index(ix - start, TALL).unwrap_or_default();
                return point(at.x, top + at.y);
            }
            start += line.len() + 1;
            top += line.size(TALL).height;
        }
        Point::default()
    }

    fn index_at(&self, at: Point<Pixels>) -> usize {
        let (mut start, mut top) = (0, Pixels::ZERO);
        for (n, line) in self.0.iter().enumerate() {
            let below = top + line.size(TALL).height;
            if at.y < below || n + 1 == self.0.len() {
                let most = line.size(TALL).height - px(1.);
                let within = point(at.x, (at.y - top).max(Pixels::ZERO).min(most));
                return start + line.closest_index_for_position(within, TALL).unwrap_or_else(|end| end);
            }
            start += line.len() + 1;
            top = below;
        }
        0
    }

    fn covers(&self, range: Range<usize>, wide: Pixels) -> Vec<Bounds<Pixels>> {
        let (from, to) = (self.place_of(range.start), self.place_of(range.end));
        let mut rows = Vec::new();
        let mut top = from.y;
        while top <= to.y {
            let left = if top == from.y { from.x } else { Pixels::ZERO };
            let right = if top == to.y { to.x } else { wide };
            rows.push(Bounds::new(point(left, top), size(right - left, TALL)));
            top += TALL;
        }
        rows
    }
}

#[derive(PartialEq)]
enum Piece {
    Space,
    Line,
    Word,
    Sign,
}

fn piece(text: &str) -> Piece {
    match text {
        _ if text.contains('\n') => Piece::Line,
        _ if text.trim().is_empty() => Piece::Space,
        _ if text.contains(char::is_alphanumeric) => Piece::Word,
        _ => Piece::Sign,
    }
}

fn reach<'a>(pieces: impl Iterator<Item = &'a str>) -> usize {
    let mut pieces = pieces.map(|text| (piece(text), text.len())).peekable();
    let mut far = 0;
    while let Some((_, len)) = pieces.next_if(|(kind, _)| *kind == Piece::Space) {
        far += len;
    }
    let Some((first, len)) = pieces.next() else { return far };
    if first == Piece::Line && far > 0 {
        return far;
    }
    far += len;
    while let Some((_, len)) = pieces.next_if(|(kind, _)| first == Piece::Sign && *kind == Piece::Sign) {
        far += len;
    }
    far
}

fn word_before(text: &str, at: usize) -> usize {
    at - reach(text[..at].split_word_bounds().rev())
}

fn word_after(text: &str, at: usize) -> usize {
    at + reach(text[at..].split_word_bounds())
}

fn word_around(text: &str, at: usize) -> Range<usize> {
    let mut words = text.split_word_bound_indices().map(|(ix, word)| ix..ix + word.len());
    words.find(|word| at < word.end).unwrap_or(text.len()..text.len())
}

struct Step {
    content: SharedString,
    cursor: usize,
}

pub struct TextField {
    focus: FocusHandle,
    content: SharedString,
    placeholder: SharedString,
    selection: Range<usize>,
    reversed: bool,
    marked: Option<Range<usize>>,
    done: Vec<Step>,
    undone: Vec<Step>,
    typing: bool,
    laid: Laid,
    bounds: Option<Bounds<Pixels>>,
    selecting: bool,
    secret: bool,
    long: bool,
    scroll: ScrollHandle,
    follows: bool,
    pub steers: bool,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle().tab_stop(true),
            content: SharedString::default(),
            placeholder: placeholder.into(),
            selection: 0..0,
            reversed: false,
            marked: None,
            done: Vec::new(),
            undone: Vec::new(),
            typing: false,
            laid: Laid::default(),
            bounds: None,
            selecting: false,
            secret: false,
            long: false,
            scroll: ScrollHandle::new(),
            follows: false,
            steers: false,
        }
    }

    pub fn secret(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self { secret: true, ..Self::new(placeholder, cx) }
    }

    pub fn long(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self { long: true, ..Self::new(placeholder, cx) }
    }

    fn lay(&self, wide: Option<Pixels>, window: &Window, cx: &App) -> Laid {
        let colors = palette(cx);
        let style = window.text_style();
        let (text, color) = if self.content.is_empty() {
            (self.placeholder.clone(), colors.soft)
        } else {
            (self.visible(), colors.ink)
        };
        let run = |len, underline| TextRun {
            len,
            font: style.font(),
            color,
            background_color: None,
            underline,
            strikethrough: None,
        };
        let composing = UnderlineStyle { color: Some(color), thickness: px(1.), wavy: false };
        let mut runs = match &self.marked {
            Some(marked) => {
                let (start, end) = (self.masked(marked.start), self.masked(marked.end));
                vec![run(start, None), run(end - start, Some(composing)), run(text.len() - end, None)]
            }
            None => vec![run(text.len(), None)],
        };
        runs.retain(|run| run.len > 0);
        let font_size = style.font_size.to_pixels(window.rem_size());
        let wide = wide.filter(|_| self.long && !self.content.is_empty());
        let lines = window.text_system().shape_text(text, font_size, &runs, wide, None);
        Laid(lines.map(|lines| lines.into_vec()).unwrap_or_default())
    }

    fn visible(&self) -> SharedString {
        if self.secret { DOT.repeat(self.content.chars().count()).into() } else { self.content.clone() }
    }

    fn masked(&self, ix: usize) -> usize {
        if self.secret { self.content[..ix].chars().count() * DOT.len() } else { ix }
    }

    fn unmasked(&self, ix: usize) -> usize {
        if !self.secret {
            return ix;
        }
        self.content.char_indices().nth(ix / DOT.len()).map_or(self.content.len(), |(ix, _)| ix)
    }

    pub fn text(&self) -> &str {
        &self.content
    }

    pub fn set_text(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        self.content = text.into();
        self.selection = self.content.len()..self.content.len();
        self.reversed = false;
        self.marked = None;
        self.done.clear();
        self.undone.clear();
        self.follows = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    pub fn insert(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, text, window, cx);
    }

    pub fn replace(&mut self, range: Range<usize>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = range;
        self.reversed = false;
        self.marked = None;
        self.insert(text, window, cx);
    }

    pub fn hint(&mut self, placeholder: SharedString, cx: &mut Context<Self>) {
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    pub fn select_everything(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
        self.select_to(self.content.len(), window, cx);
    }

    pub fn cursor(&self) -> usize {
        if self.reversed { self.selection.start } else { self.selection.end }
    }

    fn move_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.selection = offset..offset;
        self.reversed = false;
        self.typing = false;
        self.follows = true;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, window: &Window, cx: &mut Context<Self>) {
        self.follows = true;
        self.typing = false;
        if self.reversed {
            self.selection.start = offset;
        } else {
            self.selection.end = offset;
        }
        if self.selection.end < self.selection.start {
            self.reversed = !self.reversed;
            self.selection = self.selection.end..self.selection.start;
        }
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn previous(&self, offset: usize) -> usize {
        self.content.grapheme_indices(true).rev().find_map(|(ix, _)| (ix < offset).then_some(ix)).unwrap_or(0)
    }

    fn next(&self, offset: usize) -> usize {
        self.content
            .grapheme_indices(true)
            .find_map(|(ix, _)| (ix > offset).then_some(ix))
            .unwrap_or(self.content.len())
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let Some(bounds) = self.bounds.filter(|_| !self.content.is_empty()) else { return 0 };
        self.unmasked(self.laid.index_at(position - bounds.origin)).min(self.content.len())
    }

    fn beside(&self, lines: f32) -> usize {
        let at = self.laid.place_of(self.cursor());
        let to = at.y + TALL * lines;
        match to {
            _ if self.content.is_empty() || to < Pixels::ZERO => 0,
            _ if to >= self.laid.tall() => self.content.len(),
            _ => self.laid.index_at(point(at.x, to + TALL / 2.)).min(self.content.len()),
        }
    }

    fn up(&mut self, _: &Up, window: &mut Window, cx: &mut Context<Self>) {
        if self.steers {
            return cx.emit(FieldEvent::Steered(-1));
        }
        if self.long && self.text().is_empty() {
            return cx.emit(FieldEvent::Recalled);
        }
        if self.long { self.move_to(self.beside(-1.), window, cx) } else { cx.propagate() }
    }

    fn down(&mut self, _: &Down, window: &mut Window, cx: &mut Context<Self>) {
        if self.steers {
            return cx.emit(FieldEvent::Steered(1));
        }
        if self.long { self.move_to(self.beside(1.), window, cx) } else { cx.propagate() }
    }

    fn select_up(&mut self, _: &SelectUp, window: &mut Window, cx: &mut Context<Self>) {
        if self.long { self.select_to(self.beside(-1.), window, cx) } else { cx.propagate() }
    }

    fn select_down(&mut self, _: &SelectDown, window: &mut Window, cx: &mut Context<Self>) {
        if self.long { self.select_to(self.beside(1.), window, cx) } else { cx.propagate() }
    }

    fn left(&mut self, _: &Left, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.previous(self.cursor()) } else { self.selection.start };
        self.move_to(to, window, cx);
    }

    fn right(&mut self, _: &Right, window: &mut Window, cx: &mut Context<Self>) {
        let to = if self.selection.is_empty() { self.next(self.cursor()) } else { self.selection.end };
        self.move_to(to, window, cx);
    }

    fn select_left(&mut self, _: &SelectLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.previous(self.cursor()), window, cx);
    }

    fn select_right(&mut self, _: &SelectRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.next(self.cursor()), window, cx);
    }

    fn select_all(&mut self, _: &SelectAll, window: &mut Window, cx: &mut Context<Self>) {
        self.select_everything(window, cx);
    }

    fn word_before(&self) -> usize {
        if self.secret { 0 } else { word_before(&self.content, self.cursor()) }
    }

    fn word_after(&self) -> usize {
        if self.secret { self.content.len() } else { word_after(&self.content, self.cursor()) }
    }

    fn word_left(&mut self, _: &WordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_before(), window, cx);
    }

    fn word_right(&mut self, _: &WordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.word_after(), window, cx);
    }

    fn select_word_left(&mut self, _: &SelectWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_before(), window, cx);
    }

    fn select_word_right(&mut self, _: &SelectWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.word_after(), window, cx);
    }

    fn line_start(&self) -> usize {
        self.content[..self.cursor()].rfind('\n').map_or(0, |end| end + 1)
    }

    fn line_end(&self) -> usize {
        let from = self.cursor();
        self.content[from..].find('\n').map_or(self.content.len(), |end| from + end)
    }

    fn home(&mut self, _: &Home, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_start(), window, cx);
    }

    fn end(&mut self, _: &End, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.line_end(), window, cx);
    }

    fn select_home(&mut self, _: &SelectHome, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_start(), window, cx);
    }

    fn select_end(&mut self, _: &SelectEnd, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.line_end(), window, cx);
    }

    fn top(&mut self, _: &Top, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(0, window, cx);
    }

    fn bottom(&mut self, _: &Bottom, window: &mut Window, cx: &mut Context<Self>) {
        self.move_to(self.content.len(), window, cx);
    }

    fn select_top(&mut self, _: &SelectTop, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(0, window, cx);
    }

    fn select_bottom(&mut self, _: &SelectBottom, window: &mut Window, cx: &mut Context<Self>) {
        self.select_to(self.content.len(), window, cx);
    }

    fn delete_to(&mut self, offset: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.selection.is_empty() && self.marked.is_none() {
            if offset == self.cursor() {
                return;
            }
            self.select_to(offset, window, cx);
        }
        self.replace_text_in_range(None, "", window, cx);
    }

    fn backspace(&mut self, _: &Backspace, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.previous(self.cursor()), window, cx);
    }

    fn delete(&mut self, _: &Delete, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.next(self.cursor()), window, cx);
    }

    fn delete_word_left(&mut self, _: &DeleteWordLeft, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.word_before(), window, cx);
    }

    fn delete_word_right(&mut self, _: &DeleteWordRight, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.word_after(), window, cx);
    }

    fn delete_to_home(&mut self, _: &DeleteToHome, window: &mut Window, cx: &mut Context<Self>) {
        self.delete_to(self.line_start(), window, cx);
    }

    fn paste(&mut self, _: &Paste, window: &mut Window, cx: &mut Context<Self>) {
        let Some(item) = cx.read_from_clipboard() else { return };
        let has_text = item.entries().iter().any(|entry| matches!(entry, ClipboardEntry::String(_)));
        if self.long && !has_text {
            return cx.emit(FieldEvent::Pasted(item));
        }
        if let Some(text) = item.text() {
            self.put(None, &text.replace("\r\n", "\n"), window, cx);
        }
    }

    fn new_line(&mut self, _: &NewLine, window: &mut Window, cx: &mut Context<Self>) {
        if self.long {
            self.put(None, "\n", window, cx);
        }
    }

    fn put(&mut self, range: Option<Range<usize>>, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = if self.long { text.to_owned() } else { text.replace(['\r', '\n'], " ") };
        let typed = range.is_none() && text.chars().count() == 1;
        if self.marked.is_none() && !(typed && self.typing && self.selection.is_empty()) {
            self.remember();
        }
        self.typing = typed && !text.trim().is_empty();
        let end = self.splice(range, &text) + text.len();
        self.selection = end..end;
        self.marked = None;
        self.follows = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn step(&self) -> Step {
        Step { content: self.content.clone(), cursor: self.selection.end }
    }

    fn remember(&mut self) {
        if self.secret {
            return;
        }
        if self.done.len() == MOST_STEPS {
            self.done.remove(0);
        }
        self.done.push(self.step());
        self.undone.clear();
    }

    fn go_back(&mut self, step: Step, window: &mut Window, cx: &mut Context<Self>) {
        self.content = step.content;
        self.marked = None;
        self.move_to(step.cursor, window, cx);
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
    }

    fn undo(&mut self, _: &Undo, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.done.pop() else { return };
        self.undone.push(self.step());
        self.go_back(step, window, cx);
    }

    fn redo(&mut self, _: &Redo, window: &mut Window, cx: &mut Context<Self>) {
        let Some(step) = self.undone.pop() else { return };
        self.done.push(self.step());
        self.go_back(step, window, cx);
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selection.is_empty() && !self.secret {
            cx.write_to_clipboard(ClipboardItem::new_string(self.content[self.selection.clone()].to_string()));
        }
    }

    fn cut(&mut self, _: &Cut, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(&Copy, window, cx);
        if !self.selection.is_empty() {
            self.replace_text_in_range(None, "", window, cx);
        }
    }

    fn submit(&mut self, _: &Submit, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FieldEvent::Submitted);
    }

    fn mouse_down(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        let at = self.index_at(event.position);
        self.selecting = event.click_count < 2;
        if event.modifiers.shift {
            return self.select_to(at, window, cx);
        }
        self.move_to(at, window, cx);
        let chosen = match event.click_count {
            0 | 1 => return,
            _ if self.secret => 0..self.content.len(),
            2 => word_around(&self.content, at),
            _ => self.line_start()..self.line_end(),
        };
        self.move_to(chosen.start, window, cx);
        self.select_to(chosen.end, window, cx);
    }

    fn mouse_up(&mut self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        self.selecting = false;
    }

    fn mouse_move(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            self.select_to(self.index_at(event.position), window, cx);
        }
    }

    fn offset_from_utf16(&self, offset: usize) -> usize {
        let mut units = 0;
        let mut bytes = 0;
        for c in self.content.chars() {
            if units >= offset {
                break;
            }
            units += c.len_utf16();
            bytes += c.len_utf8();
        }
        bytes
    }

    fn offset_to_utf16(&self, offset: usize) -> usize {
        self.content.char_indices().take_while(|(ix, _)| *ix < offset).map(|(_, c)| c.len_utf16()).sum()
    }

    fn range_from_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_from_utf16(range.start)..self.offset_from_utf16(range.end)
    }

    fn range_to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        self.offset_to_utf16(range.start)..self.offset_to_utf16(range.end)
    }

    fn rows(&self, range: Range<usize>, wide: Pixels) -> Vec<Bounds<Pixels>> {
        if self.content.is_empty() {
            return self.laid.covers(0..0, wide);
        }
        self.laid.covers(self.masked(range.start)..self.masked(range.end), wide)
    }

    fn splice(&mut self, range: Option<Range<usize>>, text: &str) -> usize {
        let range = range
            .map(|range| self.range_from_utf16(&range))
            .or_else(|| self.marked.clone())
            .unwrap_or_else(|| self.selection.clone());
        self.content = format!("{}{text}{}", &self.content[..range.start], &self.content[range.end..]).into();
        self.reversed = false;
        range.start
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.range_from_utf16(&range);
        actual.replace(self.range_to_utf16(&range));
        Some(self.content[range].to_string())
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        Some(UTF16Selection { range: self.range_to_utf16(&self.selection), reversed: self.reversed })
    }

    fn set_selected_text_range(&mut self, range: Range<usize>, window: &mut Window, cx: &mut Context<Self>) {
        self.selection = self.range_from_utf16(&range);
        self.reversed = false;
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.content.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.range_to_utf16(range))
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.put(range, text.trim_end_matches('\n'), window, cx);
        if text.ends_with('\n') {
            cx.emit(FieldEvent::Submitted);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.marked.is_none() {
            self.remember();
        }
        self.typing = false;
        let start = self.splice(range, text);
        self.marked = (!text.is_empty()).then(|| start..start + text.len());
        let start_utf16 = self.offset_to_utf16(start);
        let length = text.encode_utf16().count();
        self.selection = match selected {
            Some(range) => {
                self.range_from_utf16(&(start_utf16 + range.start.min(length)..start_utf16 + range.end.min(length)))
            }
            None => start + text.len()..start + text.len(),
        };
        self.follows = true;
        window.notify_text_input_changed(&self.focus);
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = self.range_from_utf16(&range);
        let row = self.rows(range, bounds.size.width).into_iter().next()?;
        Some(Bounds::new(bounds.origin + row.origin, row.size))
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let rows = self.rows(self.range_from_utf16(&range), bounds.size.width).into_iter();
        rows.map(|row| Bounds::new(bounds.origin + row.origin, row.size)).collect()
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.bounds?.localize(&point)?;
        Some(self.offset_to_utf16(self.index_at(point)))
    }
}

struct Line(Entity<TextField>);

struct Painted {
    laid: Laid,
    cursor: Option<PaintQuad>,
    selection: Vec<PaintQuad>,
}

impl Element for Line {
    type RequestLayoutState = ();
    type PrepaintState = Painted;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        if !self.0.read(cx).long {
            style.size.height = TALL.into();
            return (window.request_layout(style, [], cx), ());
        }
        let field = self.0.clone();
        let layout = window.request_measured_layout(style, move |known, available, window, cx| {
            let wide = known.width.or(match available.width {
                AvailableSpace::Definite(wide) => Some(wide),
                _ => None,
            });
            size(wide.unwrap_or_default(), field.read(cx).lay(wide, window, cx).tall().max(TALL))
        });
        (layout, ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Painted {
        let thread = palette(cx).thread;
        let field = self.0.read(cx);
        let laid = field.lay(Some(bounds.size.width), window, cx);
        let empty = field.content.is_empty();
        let at = if empty { Point::default() } else { laid.place_of(field.masked(field.cursor())) };
        let selection = match field.selection.is_empty() {
            true => Vec::new(),
            false => {
                let (start, end) = (field.masked(field.selection.start), field.masked(field.selection.end));
                let rows = laid.covers(start..end, bounds.size.width).into_iter();
                rows.map(|row| fill(Bounds::new(bounds.origin + row.origin, row.size), thread.opacity(0.35))).collect()
            }
        };
        let cursor = selection.is_empty().then(|| {
            let origin = bounds.origin + at + point(px(0.), px(3.));
            fill(Bounds::new(origin, size(px(2.), TALL - px(6.))), thread)
        });
        if field.follows {
            let (scroll, seen) = (field.scroll.clone(), field.scroll.bounds());
            let mut offset = scroll.offset();
            if at.y + offset.y < Pixels::ZERO {
                offset.y = -at.y;
            } else if at.y + TALL + offset.y > seen.size.height && seen.size.height >= TALL {
                offset.y = seen.size.height - TALL - at.y;
            }
            let moved = offset != scroll.offset();
            self.0.update(cx, |field, _| {
                field.follows = moved;
            });
            if moved {
                scroll.set_offset(offset);
                let field = self.0.downgrade();
                window.on_next_frame(move |_, cx| drop(field.update(cx, |_, cx| cx.notify())));
            }
        }
        Painted { laid, cursor, selection }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        painted: &mut Painted,
        window: &mut Window,
        cx: &mut App,
    ) {
        let focus = self.0.read(cx).focus.clone();
        window.handle_input(&focus, ElementInputHandler::new(bounds, self.0.clone()), cx);
        painted.selection.drain(..).for_each(|row| window.paint_quad(row));
        let mut origin = bounds.origin;
        for line in &painted.laid.0 {
            line.paint(origin, TALL, TextAlign::Left, None, window, cx).ok();
            origin.y += line.size(TALL).height;
        }
        if focus.is_focused(window)
            && let Some(cursor) = painted.cursor.take()
        {
            window.paint_quad(cursor);
        }
        let laid = std::mem::take(&mut painted.laid);
        self.0.update(cx, |field, _| {
            field.laid = laid;
            field.bounds = Some(bounds);
        });
    }
}

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("field")
            .role(Role::TextInput)
            .aria_label(self.placeholder.clone())
            .aria_value(self.visible())
            .key_context("TextField")
            .track_focus(&self.focus)
            .cursor(CursorStyle::IBeam)
            .on_action(cx.listener(Self::backspace))
            .on_action(cx.listener(Self::delete))
            .on_action(cx.listener(Self::left))
            .on_action(cx.listener(Self::right))
            .on_action(cx.listener(Self::up))
            .on_action(cx.listener(Self::down))
            .on_action(cx.listener(Self::select_up))
            .on_action(cx.listener(Self::select_down))
            .on_action(cx.listener(Self::new_line))
            .on_action(cx.listener(Self::select_left))
            .on_action(cx.listener(Self::select_right))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::home))
            .on_action(cx.listener(Self::end))
            .on_action(cx.listener(Self::word_left))
            .on_action(cx.listener(Self::word_right))
            .on_action(cx.listener(Self::select_word_left))
            .on_action(cx.listener(Self::select_word_right))
            .on_action(cx.listener(Self::delete_word_left))
            .on_action(cx.listener(Self::delete_word_right))
            .on_action(cx.listener(Self::delete_to_home))
            .on_action(cx.listener(Self::select_home))
            .on_action(cx.listener(Self::select_end))
            .on_action(cx.listener(Self::top))
            .on_action(cx.listener(Self::bottom))
            .on_action(cx.listener(Self::select_top))
            .on_action(cx.listener(Self::select_bottom))
            .on_action(cx.listener(Self::undo))
            .on_action(cx.listener(Self::redo))
            .on_action(cx.listener(Self::paste))
            .on_action(cx.listener(Self::cut))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::submit))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .flex_1()
            .min_w_0()
            .line_height(TALL)
            .text_size(px(16.))
            .map(|el| match self.long {
                true => el.max_h(TALL * MOST_LINES).overflow_y_scroll().track_scroll(&self.scroll),
                false => el.overflow_hidden(),
            })
            .child(Line(cx.entity()))
    }
}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::{word_after, word_around, word_before};

    #[test]
    fn words_end_where_people_expect() {
        for (text, before) in [
            ("hello world", 6),
            ("hello world  ", 6),
            ("can't", 0),
            ("wait...", 4),
            ("one\n", 3),
            ("one\n  ", 4),
            ("नमस्ते दोस्त", "नमस्ते ".len()),
            ("  ", 0),
            ("", 0),
        ] {
            assert_eq!(word_before(text, text.len()), before, "{text:?}");
        }
        assert_eq!(word_after("hello world", 0), 5);
        assert_eq!(word_after("hello world", 5), 11);
        assert_eq!(word_after("one\ntwo", 3), 4);
        assert_eq!(word_around("hello world", 8), 6..11);
        assert_eq!(word_around("hello", 5), 5..5);
    }
}
