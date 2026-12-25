use crate::app::{Root, cluster};
use crate::linen::{cloth, patch, sewn};
use crate::people::Face;
use crate::sheet::Sheet;
use crate::side::presence;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Mood, Place, Reach};

const SIDE: f32 = 116.;

impl Root {
    pub fn shelf_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let sought = self.sought(cx);
        let list = self.list.and_then(|ix| self.people.saved.lists.get(ix)).filter(|_| sought.is_none());
        let listed = |face: &Face| {
            list.is_none_or(|list| list.members.contains(&face.id))
                && sought.as_ref().is_none_or(|sought| face.is_called(sought))
        };
        let everyone = self.people.faces();
        let alone = everyone.is_empty() && self.people.saved.groups.is_empty();
        let (own, others): (Vec<_>, Vec<_>) = everyone.into_iter().partition(|face| face.own);
        let own: Vec<_> =
            own.into_iter().filter(|face| list.is_none() && (face.friend || face.is_here())).filter(&listed).collect();
        let (here, away): (Vec<_>, Vec<_>) = others.into_iter().filter(listed).partition(Face::is_here);
        let (connected, online): (Vec<_>, Vec<_>) = here.into_iter().partition(Face::is_open);
        let nobody = connected.is_empty() && online.is_empty() && own.is_empty() && away.is_empty();
        let groups = match list {
            None => self.groups(sought.as_deref(), window, cx),
            Some(_) => Vec::new(),
        };
        let shelves = div()
            .id("shelves")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(if compact(window) { px(20.) } else { px(44.) })
            .pt(px(28.) + self.above(window))
            .pb(px(36.))
            .flex()
            .flex_col()
            .gap(px(30.))
            .children(self.lists_bar(cx))
            .when(alone, |el| el.child(welcome(window, cx)))
            .when(nobody && groups.is_empty() && sought.is_some() && !alone, |el| {
                el.child(div().child("Nobody here is called that. Press Enter to look for that username."))
            })
            .when(nobody && list.is_some(), |el| {
                el.child(div().child("Nobody is on this list yet. Press the list button to add friends."))
            })
            .child(
                div()
                    .flex()
                    .map(|el| if compact(window) { el.flex_col() } else { el.flex_wrap().items_start().gap_x(px(64.)) })
                    .gap_y(px(30.))
                    .when(!connected.is_empty(), |el| el.child(self.shelf("Connected", connected, window, cx)))
                    .when(!own.is_empty(), |el| el.child(self.shelf("Your devices", own, window, cx)))
                    .when(!online.is_empty(), |el| el.child(self.shelf("Online", online, window, cx)))
                    .when(!groups.is_empty(), |el| el.child(spread("Groups", groups, cx)))
                    .children(self.offline(away, sought.is_some(), window, cx)),
            );
        div()
            .id("shelf")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .child(div().relative().flex_1().min_h_0().flex().flex_col().child(cloth(cx)).child(shelves))
            .child(self.dock(window, cx))
    }

    fn lists_bar(&self, cx: &mut Context<Self>) -> Option<Div> {
        let lists = &self.people.saved.lists;
        if lists.is_empty() {
            return None;
        }
        let all = chip("everyone", "Everyone", self.list.is_none(), cx).on_click(cx.listener(|root, _, _, cx| {
            root.list = None;
            cx.notify();
        }));
        let lists = lists.iter().enumerate().map(|(ix, list)| {
            chip(("list", ix), list.name.clone(), self.list == Some(ix), cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    root.list = Some(ix);
                    cx.notify();
                },
            ))
        });
        let lists: Vec<_> = lists.collect();
        let edit = icon_button("edit-lists", "list", "Change the lists", cx)
            .on_click(cx.listener(|root, _, _, cx| root.open_lists(cx)));
        Some(div().flex().flex_wrap().items_center().gap(px(8.)).child(all).children(lists).child(edit))
    }

    fn shelf(&self, name: &'static str, faces: Vec<Face>, window: &Window, cx: &mut Context<Self>) -> Div {
        let faces: Vec<_> = faces.into_iter().map(|face| self.on_cloth(face, window, cx)).collect();
        spread(name, faces, cx)
    }

    fn offline(&self, away: Vec<Face>, sought: bool, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let many = away.len();
        let faces = self.tuck_away(away, sought);
        let faces: Vec<_> = faces.into_iter().map(|face| self.on_cloth(face, window, cx)).collect();
        if many == 0 || sought {
            return (many > 0).then(|| spread("Offline", faces, cx));
        }
        let name = heading("Offline", cx);
        let name = div().flex().child(self.tuck_button(name, palette(cx).soft, many, cx));
        Some(under(name, faces))
    }

    fn on_cloth(&self, face: Face, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let (id, place) = (face.id, Place::Peer(face.id));
        let lifted = self.hovered == Some(id);
        let figure = div()
            .relative()
            .child(patch(id, SIDE))
            .children(presence(&face, 22., colors.ground, colors))
            .when(!face.is_here(), |el| el.opacity(0.5))
            .with_spring(
                "lift",
                SpringAnimation::new(lively()).to(if lifted { 8. } else { 0. }).from(-46.),
                |el, lift: f32| el.relative().top(px(-lift)),
            );
        let status = self.people.going_on(place);
        let color = if status.is_some() || face.is_open() { colors.good } else { colors.soft };
        let status = status.unwrap_or_else(|| face.status().into());
        let sign = match face.phone {
            _ if self.people.is_quiet(place) => Some("bell-off"),
            true => Some("smartphone"),
            false => None,
        };
        spot(
            ElementId::Name(format!("person-{id}").into()),
            face.name.clone().into(),
            figure,
            (status.into(), color, sign),
            self.people.unread(place),
            window,
            cx,
        )
        .on_hover(cx.listener(move |root, over: &bool, _, cx| {
            root.hovered = over.then_some(id);
            cx.notify();
        }))
        .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)))
        .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, window, cx| {
            root.go(Some(place), window, cx);
            root.send(place, paths.paths().to_vec(), cx);
        }))
        .into_any_element()
    }

    fn groups(&self, sought: Option<&str>, window: &Window, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let colors = palette(cx);
        self.people
            .saved
            .groups
            .iter()
            .filter(|group| sought.is_none_or(|sought| group.is_called(sought)))
            .map(|group| {
                let place = Place::Group(group.id);
                let faces = self.people.others(place);
                let there = faces.iter().filter(|face| face.is_here()).count();
                let status = self.people.going_on(place);
                let color = if status.is_some() { colors.good } else { colors.soft };
                let status = status.unwrap_or_else(|| match there {
                    0 => "Nobody online".into(),
                    there => format!("{there} of {} online", faces.len()),
                });
                let figure = cluster(&faces, SIDE).when(there == 0, |el| el.opacity(0.5));
                spot(
                    ElementId::Name(format!("group-{}", group.id).into()),
                    group.name.clone().into(),
                    figure,
                    (status.into(), color, self.people.is_quiet(place).then_some("bell-off")),
                    self.people.unread(place),
                    window,
                    cx,
                )
                .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)))
                .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, window, cx| {
                    root.go(Some(place), window, cx);
                    root.send(place, paths.paths().to_vec(), cx);
                }))
                .into_any_element()
            })
            .collect()
    }

    fn dock(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let tight = !narrow && window.viewport_size().width < px(1040.);
        let saved = &self.people.saved;
        let mine = self.me.map(|me| {
            pressable(div().id("mood"), "Change how friends see you", cx)
                .rounded(RADIUS)
                .child(patch(me, if narrow { 60. } else { 104. }))
                .on_click(cx.listener(|root, _, _, cx| root.show_sheet(Sheet::Mood, cx)))
                .with_spring("mine-in", SpringAnimation::new(gentle()).to(0.).from(150.), |el, down: f32| {
                    el.relative().top(px(down))
                })
        });
        let reach = match (self.people.online, &saved.username) {
            (Reach::Online, Some(username)) if saved.mood == Mood::Ready => format!("@{username}"),
            (Reach::Online, Some(username)) => format!("@{username}, {}", self.mood_name().to_lowercase()),
            (Reach::Trying, Some(username)) => format!("@{username}, getting online"),
            (Reach::Online, None) => "Not logged in".into(),
            (Reach::Trying, None) => "Getting online".into(),
            (Reach::Off, _) => "Only on this network".into(),
        };
        let on_tin = move |id: &'static str, name: &'static str, label: &'static str, cx: &App| {
            pressable(div().id(id), label, cx)
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .h(px(44.))
                .min_w(px(44.))
                .rounded(RADIUS)
                .text_size(px(14.))
                .font_weight(FontWeight::MEDIUM)
                .bg(colors.on_tin.opacity(0.1))
                .hover(move |s| s.bg(colors.on_tin.opacity(0.2)))
                .active(|s| s.opacity(0.6))
                .child(icon(name, 18., colors.on_tin))
        };
        let gather = on_tin("gather", "users", "New group", cx)
            .map(|el| match tight {
                true => el.tooltip(|_, cx| cx.new(|_| Tip("New group")).into()),
                false => el.px(px(14.)).child("New group"),
            })
            .on_click(cx.listener(|root, _, window, cx| root.open_gather(window, cx)));
        let settings = on_tin("settings", "settings", "Settings", cx)
            .tooltip(|_, cx| cx.new(|_| Tip("Settings")).into())
            .on_click(cx.listener(|root, _, window, cx| root.open_settings(window, cx)));
        let by_link = matches!((self.people.online, &saved.username), (Reach::Off, _) | (_, None));
        let copy_label = if by_link { "Copy my link" } else { "Copy my username" };
        let copy =
            on_tin("copy", "copy", copy_label, cx).tooltip(move |_, cx| cx.new(|_| Tip(copy_label)).into()).on_click(
                cx.listener(move |root, _, _, cx| if by_link { root.copy_link(cx) } else { root.copy_username(cx) }),
            );
        let send = button("send-files", "Send files", Tone::Thread, cx)
            .on_click(cx.listener(|root, _, _, cx| root.choose(None, false, cx)));
        let who = div()
            .min_w_0()
            .child(title(saved.name.clone(), if narrow { 21. } else { 26. }).truncate())
            .child(div().truncate().font_weight(FontWeight::MEDIUM).child(reach));
        let paste =
            icon_button("paste", "clipboard-paste", "Paste", cx).on_click(cx.listener(|root, _, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    root.find(&text, window, cx);
                }
            }));
        let find = icon_button("find", "arrow-up", "Find", cx).on_click(cx.listener(|root, _, window, cx| {
            let text = root.find_field.read(cx).text().to_owned();
            root.find(&text, window, cx);
        }));
        let field = felt(RADIUS.into(), cx)
            .flex()
            .items_center()
            .h(px(48.))
            .pl(px(16.))
            .pr(px(5.))
            .text_color(colors.ink)
            .child(div().flex_1().min_w_0().child(self.find_field.clone()))
            .when(cfg!(target_os = "android"), |el| el.child(paste))
            .child(find);
        let bottom = edges(window).bottom;
        let dock = div().flex_none().text_color(colors.on_tin);
        if narrow {
            let row = div()
                .flex()
                .items_center()
                .gap(px(8.))
                .children(mine)
                .child(who.flex_1().pl(px(6.)))
                .child(copy)
                .child(settings);
            let acts = div().flex().gap(px(8.)).child(send.flex_1()).child(gather);
            return dock
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(16.))
                .pb(px(14.) + bottom)
                .child(row)
                .child(field)
                .child(acts);
        }
        let side = || div().flex_1().min_w_0();
        let acts = div().flex().gap(px(8.)).child(send).child(gather);
        dock.flex()
            .items_center()
            .gap(px(28.))
            .px(px(36.))
            .pt(px(14.))
            .pb(px(18.) + bottom)
            .child(
                side()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .children(mine)
                    .child(who)
                    .child(div().flex().gap(px(6.)).child(copy).child(settings)),
            )
            .child(acts)
            .child(field.flex_none().w(px(if tight { 210. } else { 280. })))
    }
}

fn welcome(window: &Window, cx: &App) -> Div {
    let colors = palette(cx);
    let size = if compact(window) { 4. } else { 6. };
    let step = |name: &'static str, heading: &'static str, text: &'static str| {
        div()
            .flex()
            .items_start()
            .gap(px(14.))
            .child(div().pt(px(1.)).child(icon(name, 22., colors.thread)))
            .child(about(heading, text, cx))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(14.))
        .max_w(px(460.))
        .pb(px(10.))
        .child(sewn("Nobody is", size, colors.thread))
        .child(sewn("here yet", size, colors.thread))
        .child(
            div()
                .pt(px(10.))
                .flex()
                .flex_col()
                .gap(px(16.))
                .child(step(
                    "laptop",
                    "In the same room",
                    "Open Tincan on the other device. It appears here by itself.",
                ))
                .child(step("user-plus", "Somewhere else", "Type their username below, or give them yours."))
                .child(step(
                    "smartphone",
                    "Your own devices",
                    "Log in with the same username, and they find each other.",
                )),
        )
}

fn each(window: &Window) -> f32 {
    if compact(window) { 134. } else { 158. }
}

fn spot(
    id: ElementId,
    name: SharedString,
    figure: impl IntoElement,
    (status, color, sign): (SharedString, Hsla, Option<&'static str>),
    unread: usize,
    window: &Window,
    cx: &App,
) -> Stateful<Div> {
    let label = match unread {
        0 => format!("{name}, {status}"),
        unread => format!("{name}, {status}, {unread} new"),
    };
    let news = (unread > 0).then(|| badge(unread, cx).absolute().top(px(2.)).right(px(6.)));
    let status = div()
        .max_w_full()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(px(13.))
        .line_height(px(18.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(color)
        .children(sign.map(|sign| icon(sign, 13., color)))
        .child(div().min_w_0().truncate().child(status));
    pressable(div().id(id), label, cx)
        .rounded(px(14.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .py(px(6.))
        .px(px(4.))
        .w(px(each(window)))
        .drag_over::<ExternalPaths>({
            let over = palette(cx).thread.opacity(0.18);
            move |s, _, _, _| s.bg(over)
        })
        .child(div().relative().h(px(SIDE)).flex().items_center().child(figure).children(news))
        .child(
            div()
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(title(name, 18.).max_w_full().truncate())
                .child(status),
        )
}

fn spread(name: &'static str, patches: Vec<AnyElement>, cx: &App) -> Div {
    under(heading(name, cx), patches)
}

fn under(name: impl IntoElement, patches: Vec<AnyElement>) -> Div {
    let patches =
        (!patches.is_empty()).then(|| div().flex().flex_wrap().gap_x(px(10.)).gap_y(px(20.)).children(patches));
    div().max_w_full().flex().flex_col().gap(px(16.)).child(name).children(patches)
}
