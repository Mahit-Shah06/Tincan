use crate::app::{Root, cluster};
use crate::linen::{cloth, patch, sewn};
use crate::people::Face;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Command, EndpointId, Place, Reach, Standing};

const SIDE: f32 = 124.;

impl Root {
    pub fn shelf_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let faces = self.people.faces();
        let (here, away): (Vec<_>, Vec<_>) = faces.into_iter().partition(Face::is_here);
        let nobody = here.is_empty();
        let empty = nobody.then(|| {
            let colors = palette(cx);
            div()
                .flex()
                .flex_col()
                .gap(px(14.))
                .max_w(px(460.))
                .pt(px(28.))
                .pb(px(20.))
                .child(sewn("Nobody is", if compact(window) { 4. } else { 6. }, colors.thread))
                .child(sewn("here yet", if compact(window) { 4. } else { 6. }, colors.thread))
                .child(div().pt(px(8.)).text_size(px(16.)).line_height(px(24.)).child(
                    "People on this network appear by themselves. For anyone else, type their username below, or tell them yours.",
                ))
        });
        let shelves = div()
            .id("shelves")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(if compact(window) { px(20.) } else { px(44.) })
            .pt(px(30.) + edges(window).top)
            .pb(px(36.))
            .flex()
            .flex_col()
            .gap(px(30.))
            .children(empty)
            .when(!nobody, |el| el.child(self.shelf("Here now", here, window, cx)))
            .when(!self.people.saved.groups.is_empty(), |el| el.child(self.groups(window, cx)))
            .when(!away.is_empty(), |el| el.child(self.shelf("Away", away, window, cx)));
        div()
            .id("shelf")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(cloth(cx)).child(shelves))
            .child(self.dock(window, cx))
    }

    fn shelf(&self, name: &'static str, faces: Vec<Face>, window: &Window, cx: &mut Context<Self>) -> Div {
        let faces: Vec<_> = faces.into_iter().map(|face| self.on_cloth(face, window, cx)).collect();
        spread(name, faces, cx)
    }

    fn on_cloth(&self, face: Face, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let id = face.id;
        let lifted = self.hovered == Some(id);
        let color = if face.is_open() { colors.good } else { colors.soft };
        let asleep = !face.is_here();
        let figure = patch(id, SIDE).when(asleep, |el| el.opacity(0.45)).with_spring(
            "lift",
            SpringAnimation::new(lively()).to(if lifted { 10. } else { 0. }).from(-46.),
            |el, lift: f32| el.relative().top(px(-lift)),
        );
        let name: SharedString = face.name.clone().into();
        let status = match face.handle() {
            Some(handle) if !face.is_open() && face.standing == Standing::Away(None) && face.name != handle[1..] => {
                handle
            }
            _ => face.status().into(),
        };
        spot(
            ElementId::Name(format!("person-{id}").into()),
            name.clone(),
            figure,
            (status.into(), color),
            self.people.unread(Place::Peer(id)),
            window,
            cx,
        )
        .on_hover(cx.listener(move |root, over: &bool, _, cx| {
            root.hovered = over.then_some(id);
            cx.notify();
        }))
        .on_click(cx.listener(move |root, _, window, cx| root.meet(id, window, cx)))
        .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, _, cx| {
            if root.people.is_open(id) {
                root.handle.tell(Command::Send(Place::Peer(id), paths.paths().to_vec()));
            } else {
                root.say(format!("Connect to {name} first, then drop files on them."), cx);
            }
        }))
        .into_any_element()
    }

    fn groups(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let groups: Vec<_> = self
            .people
            .saved
            .groups
            .iter()
            .map(|group| {
                let place = Place::Group(group.id);
                let faces = self.me.map_or(Vec::new(), |me| self.people.others(place, me));
                let there = faces.iter().filter(|face| face.is_open()).count();
                let status = match there {
                    0 => "Nobody connected".to_owned(),
                    there => format!("{there} connected"),
                };
                let color = if there > 0 { colors.good } else { colors.soft };
                let figure = cluster(&faces, SIDE).when(there == 0, |el| el.opacity(0.45));
                spot(
                    ElementId::Name(format!("group-{}", group.id).into()),
                    group.name.clone().into(),
                    figure,
                    (status.into(), color),
                    self.people.unread(place),
                    window,
                    cx,
                )
                .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)))
                .into_any_element()
            })
            .collect();
        spread("Groups", groups, cx)
    }

    fn dock(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let saved = &self.people.saved;
        let mine = self.me.map(|me: EndpointId| {
            patch(me, if narrow { 92. } else { SIDE }).with_spring(
                "mine-in",
                SpringAnimation::new(gentle()).to(0.).from(150.),
                |el, down: f32| el.relative().top(px(down)),
            )
        });
        let reach = match (self.people.online, &saved.username) {
            (Reach::Online, Some(username)) => format!("@{username}"),
            (Reach::Trying, Some(username)) => format!("@{username}, getting online"),
            (Reach::Online, None) => "Not logged in".into(),
            (Reach::Trying, None) => "Getting online".into(),
            (Reach::Off, _) => "Only on this network".into(),
        };
        let act = |id: &'static str, name: &'static str, label: &'static str| {
            pressable(div().id(id), label, cx)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(38.))
                .px(px(10.))
                .rounded(RADIUS)
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .hover(move |s| s.bg(colors.on_tin.opacity(0.14)))
                .active(|s| s.opacity(0.6))
                .child(icon(name, 18., colors.on_tin))
                .child(label)
        };
        let gather = act("gather", "users", "New group")
            .on_click(cx.listener(|root, _, window, cx| root.open_gather(window, cx)));
        let settings = act("settings", "settings", "Settings")
            .on_click(cx.listener(|root, _, window, cx| root.open_settings(window, cx)));
        let about = div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .min_w_0()
            .child(title(saved.name.clone(), 26.).truncate())
            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(reach))
            .child(div().flex().ml(px(-12.)).child(gather).child(settings));
        let copy = match (self.people.online, &saved.username) {
            (Reach::Off, _) | (_, None) => {
                let copy = button("copy", "Copy my link", Tone::Thread, cx);
                copy.on_click(cx.listener(|root, _, _, cx| root.copy_link(cx)))
            }
            _ => {
                let copy = button("copy", "Copy my username", Tone::Thread, cx);
                copy.on_click(cx.listener(|root, _, _, cx| root.copy_username(cx)))
            }
        };
        let paste =
            icon_button("paste", "clipboard-paste", "Paste", cx).on_click(cx.listener(|root, _, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    root.find(&text, window, cx);
                }
            }));
        let find = icon_button("find", "arrow-up", "Connect", cx).on_click(cx.listener(|root, _, window, cx| {
            let text = root.find_field.read(cx).text().to_owned();
            root.find(&text, window, cx);
        }));
        let field = felt(RADIUS.into(), cx)
            .flex()
            .items_center()
            .h(px(50.))
            .pl(px(16.))
            .pr(px(5.))
            .text_color(colors.ink)
            .child(div().flex_1().min_w_0().child(self.find_field.clone()))
            .when(cfg!(target_os = "android"), |el| el.child(paste))
            .child(find);
        let link = div().flex().flex_col().gap(px(10.)).when(!narrow, |el| el.w(px(290.))).child(field).child(copy);
        let bottom = edges(window).bottom;
        let dock = div().flex_none().text_color(colors.on_tin);
        if narrow {
            let row = div().flex().items_center().gap(px(18.)).children(mine).child(about);
            return dock.flex().flex_col().gap(px(14.)).p(px(16.)).pb(px(16.) + bottom).child(row).child(link);
        }
        let side = || div().flex_1().min_w_0();
        dock.flex()
            .items_center()
            .gap(px(28.))
            .px(px(36.))
            .pt(px(14.))
            .pb(px(20.) + bottom)
            .child(side().child(about))
            .children(mine)
            .child(side().flex().justify_end().child(link))
    }
}

fn each(window: &Window) -> f32 {
    if compact(window) { 134. } else { 158. }
}

fn spot(
    id: ElementId,
    name: SharedString,
    figure: impl IntoElement,
    (status, color): (SharedString, Hsla),
    unread: usize,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let label = match unread {
        0 => format!("{name}, {status}"),
        unread => format!("{name}, {status}, {unread} new"),
    };
    let news = (unread > 0).then(|| badge(unread, cx).absolute().top(px(2.)).right(px(6.)));
    pressable(div().id(id), label, cx)
        .rounded(px(14.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .py(px(6.))
        .w(px(each(window)))
        .child(div().relative().h(px(SIDE)).flex().items_center().child(figure).children(news))
        .child(
            div().w_full().flex().flex_col().items_center().child(title(name, 18.).max_w_full().truncate()).child(
                div()
                    .max_w_full()
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(color)
                    .child(status),
            ),
        )
}

fn spread(name: &'static str, patches: Vec<AnyElement>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(18.))
        .child(heading(name, cx))
        .child(div().flex().flex_wrap().gap_x(px(10.)).gap_y(px(22.)).children(patches))
}
