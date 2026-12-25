use crate::app::{Root, cluster};
use crate::linen::{patch, seam};
use crate::pane::kept;
use crate::people::Face;
use crate::sheet::{Search, Sheet};
use crate::theme::{Palette, night, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Command, Mood, Place, Reach, is_username};

const WIDE: Pixels = px(272.);
const FIGURE: f32 = 36.;
const ROOM_WITH_SCREENS: Pixels = px(1500.);
pub const MOODS: [(Mood, &str, &str, &str); 3] = [
    (Mood::Ready, "circle-check", "Online", "Friends see that you are here."),
    (Mood::Away, "moon", "Away", "Friends see that you may answer later."),
    (Mood::Busy, "bell-off", "Busy", "Friends see it, and nothing pops up over what you do."),
];

impl Root {
    pub fn sought(&self, cx: &App) -> Option<String> {
        let text = self.find_field.read(cx).text().trim().trim_start_matches('@').to_lowercase();
        (!text.is_empty()).then_some(text)
    }

    pub fn may_have_side(&self, window: &Window) -> bool {
        let watching = self.page.is_some_and(|place| self.is_watching(place));
        let needed = if watching { ROOM_WITH_SCREENS } else { NARROWEST + WIDE };
        self.page.is_some() && window.viewport_size().width >= needed
    }

    fn has_side(&self, window: &Window) -> bool {
        self.may_have_side(window) && !self.people.saved.folded
    }

    pub fn fold_button(&self, ink: Hsla, cx: &mut Context<Self>) -> Stateful<Div> {
        let folded = self.people.saved.folded;
        let label = if folded { "Show the list" } else { "Hide the list" };
        pressable(div().id("fold"), label, cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(30.))
            .rounded(px(9.))
            .hover(move |s| s.bg(ink.opacity(0.16)))
            .active(|s| s.opacity(0.6))
            .tooltip(move |_, cx| cx.new(|_| Tip(label)).into())
            .child(icon("panel-left", 17., ink))
            .on_click(cx.listener(move |root, _, _, cx| {
                root.people.saved.folded = !folded;
                root.handle.tell(Command::Fold(!folded));
                cx.notify();
            }))
    }

    pub fn tuck_away(&self, away: Vec<Face>, sought: bool) -> Vec<Face> {
        let stays = |face: &Face| {
            let place = Place::Peer(face.id);
            self.page == Some(place) || self.people.unread(place) > 0
        };
        away.into_iter().filter(|face| sought || !self.people.saved.tucked || stays(face)).collect()
    }

    pub fn tuck_button(&self, name: AnyElement, ink: Hsla, many: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let tucked = self.people.saved.tucked;
        let label = if tucked { "Show who is offline" } else { "Hide who is offline" };
        pressable(div().id("tuck"), label, cx)
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(9.))
            .hover(|s| s.opacity(0.8))
            .active(|s| s.opacity(0.6))
            .child(name)
            .child(div().text_size(px(13.)).text_color(ink).child(many.to_string()))
            .child(icon(if tucked { "chevron-right" } else { "chevron-down" }, 16., ink))
            .on_click(cx.listener(move |root, _, _, cx| {
                root.people.saved.tucked = !tucked;
                root.handle.tell(Command::Tuck(!tucked));
                cx.notify();
            }))
    }

    pub fn search(&mut self, _: &Search, window: &mut Window, cx: &mut Context<Self>) {
        if self.page.is_some() && !self.has_side(window) {
            self.go(None, window, cx);
        }
        self.close_sheet(cx);
        window.focus(&self.find_field.focus_handle(cx), cx);
        cx.notify();
    }

    pub fn side(&self, window: &Window) -> Option<impl IntoElement + use<>> {
        if !self.may_have_side(window) {
            return None;
        }
        let shown =
            self.has_side(window).then(|| div().flex_none().w(WIDE).h_full().child(kept(&self.side_pane, window)));
        let width = if shown.is_some() { 1. } else { 0. };
        let opening = SpringAnimation::new(gentle()).to(width);
        let side = div().flex().flex_none().justify_end().h_full().overflow_hidden().children(shown);
        Some(side.with_spring("side", opening, |el, open: f32| el.w(GAP + (WIDE - GAP) * open.max(0.))))
    }

    pub fn list_pane(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let night = night();
        let sought = self.sought(cx);
        let is_sought = |face: &Face| sought.as_ref().is_none_or(|sought| face.is_called(sought));
        let mut faces: Vec<_> = self.people.faces().into_iter().filter(is_sought).collect();
        faces.sort_by_key(|face| std::cmp::Reverse(self.people.last_at(Place::Peer(face.id))));
        let (here, gone): (Vec<_>, Vec<_>) = faces.into_iter().partition(Face::is_here);
        let groups = self.people.saved.groups.iter();
        let groups = groups.filter(|group| sought.as_ref().is_none_or(|sought| group.is_called(sought)));
        let groups: Vec<_> = groups.map(|group| self.group_line(Place::Group(group.id), cx)).collect();
        let here: Vec<_> = here.into_iter().map(|face| self.person_line(face, cx)).collect();
        let nobody = groups.is_empty() && here.is_empty() && gone.is_empty();
        let many = gone.len();
        let gone = self.tuck_away(gone, sought.is_some());
        let gone: Vec<_> = gone.into_iter().map(|face| self.person_line(face, cx)).collect();
        let named = |name: &'static str| {
            let name = div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(night.soft).child(name);
            name.into_any_element()
        };
        let offline = (many > 0).then(|| {
            let heading = match sought.is_some() {
                true => div().px(px(10.)).pb(px(4.)).child(named("Offline")),
                false => {
                    div().flex().px(px(8.)).pb(px(2.)).child(self.tuck_button(named("Offline"), night.soft, many, cx))
                }
            };
            div().flex().flex_col().gap(px(1.)).child(heading).children(gone)
        });
        let part = |name: &'static str, lines: Vec<Stateful<Div>>| {
            let heading = div().px(px(10.)).pb(px(4.)).child(named(name));
            (!lines.is_empty()).then(|| div().flex().flex_col().gap(px(1.)).child(heading).children(lines))
        };
        let look_up = sought.filter(|name| is_username(name) && self.people.online == Reach::Online).map(|name| {
            let label = format!("Look up @{name}");
            pressable(div().id("look-up"), label.clone(), cx)
                .flex()
                .items_center()
                .gap(px(10.))
                .p(px(10.))
                .rounded(RADIUS)
                .hover(move |s| s.bg(night.ink.opacity(0.1)))
                .child(icon("search", 18., night.ink))
                .child(div().min_w_0().truncate().child(label))
                .on_click(cx.listener(move |root, _, window, cx| root.find(&format!("@{name}"), window, cx)))
        });
        let field = felt(RADIUS.into(), cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(8.))
            .h(px(42.))
            .px(px(12.))
            .text_color(palette(cx).ink)
            .child(icon("search", 17., palette(cx).soft))
            .child(div().flex_1().min_w_0().child(self.find_field.clone()));
        let lines = div()
            .id("side-lines")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(16.))
            .children(part("Groups", groups))
            .children(part("Online", here))
            .children(offline)
            .when(nobody, |el| el.child(div().px(px(10.)).text_color(night.soft).child("Nobody here is called that.")))
            .children(look_up);
        div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(14.))
            .relative()
            .w(WIDE - GAP * 2.)
            .mx(GAP)
            .mt(above_pane(self.above(window), window))
            .mb(GAP + edges(window).bottom)
            .p(px(10.))
            .rounded(PANE)
            .bg(night.ink.opacity(0.12))
            .text_color(night.ink)
            .child(seam(12., night.ink.opacity(0.35)))
            .child(field)
            .child(lines)
            .child(self.own_line(cx))
    }

    fn person_line(&self, face: Face, cx: &mut Context<Self>) -> Stateful<Div> {
        let night = night();
        let place = Place::Peer(face.id);
        let going_on = self.people.going_on(place);
        let color = if going_on.is_some() { night.good } else { night.soft };
        let status = going_on.unwrap_or_else(|| face.status().into());
        let figure = div()
            .relative()
            .flex_none()
            .child(patch(face.id, FIGURE))
            .children(presence(&face, 13., palette(cx).tin, night))
            .when(!face.is_here(), |el| el.opacity(0.55));
        self.line_to(place, face.name, figure, status, color, cx)
    }

    fn group_line(&self, place: Place, cx: &mut Context<Self>) -> Stateful<Div> {
        let night = night();
        let faces = self.people.others(place);
        let there = faces.iter().filter(|face| face.is_here()).count();
        let going_on = self.people.going_on(place);
        let color = if going_on.is_some() { night.good } else { night.soft };
        let status = going_on.unwrap_or_else(|| format!("{there} of {} online", faces.len()));
        let figure = div().flex().flex_none().justify_center().w(px(FIGURE)).child(cluster(&faces, FIGURE * 0.7));
        self.line_to(place, self.people.title(place), figure, status, color, cx)
    }

    fn line_to(
        &self,
        place: Place,
        name: String,
        figure: Div,
        status: String,
        color: Hsla,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ink = night().ink;
        let (open, unread) = (self.page == Some(place), self.people.unread(place));
        let label = match unread {
            0 => format!("{name}, {status}"),
            unread => format!("{name}, {status}, {unread} new"),
        };
        let id = match place {
            Place::Peer(id) => format!("line-{id}"),
            Place::Group(id) => format!("line-{id}"),
        };
        pressable(div().id(ElementId::Name(id.into())), label, cx)
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(8.))
            .py(px(5.))
            .rounded(RADIUS)
            .when(open, |el| el.bg(ink.opacity(0.17)))
            .hover(move |s| s.bg(ink.opacity(if open { 0.2 } else { 0.1 })))
            .child(figure)
            .child(two_lines(name, status, color))
            .when(self.people.is_quiet(place), |el| el.child(icon("bell-off", 15., night().soft)))
            .when(unread > 0, |el| el.child(badge(unread, cx).flex_none()))
            .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)))
            .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, window, cx| {
                root.go(Some(place), window, cx);
                root.send(place, paths.paths().to_vec(), cx);
            }))
    }

    fn own_line(&self, cx: &mut Context<Self>) -> Div {
        let night = night();
        let saved = &self.people.saved;
        let mood = pressable(div().id("mood"), "Change how friends see you", cx)
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(10.))
            .p(px(6.))
            .rounded(RADIUS)
            .hover(move |s| s.bg(night.ink.opacity(0.1)))
            .children(self.me.map(|me| patch(me, FIGURE)))
            .child(two_lines(saved.name.clone(), self.mood_name().into(), mood_color(saved.mood, night)))
            .on_click(cx.listener(|root, _, _, cx| root.show_sheet(Sheet::Mood, cx)));
        let settings = pressable(div().id("side-settings"), "Settings", cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(RADIUS)
            .hover(move |s| s.bg(night.ink.opacity(0.14)))
            .tooltip(|_, cx| cx.new(|_| Tip("Settings")).into())
            .child(icon("settings", 19., night.ink))
            .on_click(cx.listener(|root, _, window, cx| root.open_settings(window, cx)));
        div().flex().flex_none().items_center().gap(px(4.)).child(mood).child(settings)
    }

    pub fn mood_name(&self) -> &'static str {
        let mood = self.people.saved.mood;
        match self.people.online {
            Reach::Off if mood == Mood::Ready => "Only on this network",
            Reach::Trying if mood == Mood::Ready => "Getting online",
            _ => MOODS.iter().find(|(name, ..)| *name == mood).map_or("", |mood| mood.2),
        }
    }

    pub fn moods(&self, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choices = MOODS.map(|(mood, name, label, text)| {
            let on = self.people.saved.mood == mood;
            pressable(div().id(label), label, cx)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .flex()
                .items_center()
                .gap(px(14.))
                .p(px(12.))
                .rounded(RADIUS)
                .when(on, |el| el.bg(colors.ink.opacity(0.09)))
                .hover(move |s| s.bg(colors.ink.opacity(0.13)))
                .child(icon(name, 22., colors.ink))
                .child(about(label, text, cx))
                .when(on, |el| el.child(icon("check", 20., colors.thread)))
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.handle.tell(Command::Mood(mood));
                    root.close_sheet(cx);
                }))
        });
        div().flex().flex_col().gap(px(4.)).children(choices)
    }
}

fn two_lines(name: String, status: String, color: Hsla) -> Div {
    div()
        .flex_1()
        .min_w_0()
        .child(div().truncate().line_height(px(19.)).font_weight(FontWeight::SEMIBOLD).child(name))
        .child(div().truncate().text_size(px(13.)).line_height(px(17.)).text_color(color).child(status))
}

fn mood_color(mood: Mood, colors: Palette) -> Hsla {
    match mood {
        Mood::Ready => colors.good,
        Mood::Away => colors.dozing,
        Mood::Busy => colors.thread,
    }
}

pub fn presence(face: &Face, size: f32, ground: Hsla, colors: Palette) -> Option<Div> {
    let color = mood_color(face.mood, colors);
    let dot = div().absolute().right(px(-2.)).bottom(px(-2.)).size(px(size)).rounded(px(size / 2.)).bg(ground);
    let within = div().size_full().rounded(px(size / 2.)).border_color(color);
    let within = if face.is_open() { within.bg(color) } else { within.border_2() };
    face.is_here().then(|| dot.p(px(2.)).child(within))
}
