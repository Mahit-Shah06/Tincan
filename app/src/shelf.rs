use crate::app::{RAIL, Root, cluster};
use crate::can::{can, placed};
use crate::people::Face;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Command, EndpointId, Place};

const TALL: f32 = 128.;
const GAP: f32 = 12.;
const LABEL: f32 = 54.;

struct Thrown;

struct Nothing;

impl Render for Nothing {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

impl Root {
    pub fn shelf_page(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let faces = self.people.faces();
        let lines: Vec<_> = faces.iter().filter_map(|face| self.people.line(face)).collect();
        let dragging = cx.has_active_drag();
        if let Some(cords) = &self.shelf_cords {
            cords.update(cx, |cords, cx| {
                cords.show(lines, cx);
                if !dragging && !cords.is_pulled() {
                    cords.loose(None, cx);
                }
            });
        }
        let (here, away): (Vec<_>, Vec<_>) = faces.into_iter().partition(Face::is_here);
        let nobody = here.is_empty();
        let empty = nobody.then(|| {
            let colors = palette(cx);
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .max_w(px(460.))
                .pt(px(28.))
                .pb(px(20.))
                .child(title("Nobody is here yet", 30.))
                .child(div().text_color(colors.soft).text_size(px(16.)).line_height(px(24.)).child(
                    "Open Tincan on another device on this network and it appears here by itself. For someone further away, send them your link.",
                ))
        });
        let shelves = div()
            .id("shelves")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .px(if compact(window) { px(20.) } else { px(44.) })
            .pt(px(22.) + edges(window).top)
            .pb(px(30.))
            .flex()
            .flex_col()
            .gap(px(30.))
            .children(empty)
            .when(!nobody, |el| el.child(self.shelf("Here now", here, window, cx)))
            .when(!self.people.saved.groups.is_empty(), |el| el.child(self.groups(window, cx)))
            .when(!away.is_empty(), |el| el.child(self.shelf("Friends who are away", away, window, cx)));
        div()
            .id("shelf")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .on_drag_move::<Thrown>(cx.listener(|root, event: &DragMoveEvent<Thrown>, _, cx| {
                if let Some(cords) = &root.shelf_cords {
                    cords.update(cx, |cords, cx| cords.loose(Some(event.event.position), cx));
                }
            }))
            .on_drop::<Thrown>(cx.listener(|_, _, _, cx| cx.notify()))
            .child(shelves)
            .child(self.dock(window, cx))
            .children(self.shelf_cords.clone().map(|cords| div().absolute().inset_0().child(cords)))
    }

    fn shelf(&self, name: &'static str, faces: Vec<Face>, window: &Window, cx: &mut Context<Self>) -> Div {
        let cans: Vec<_> = faces.into_iter().map(|face| self.on_shelf(face, window, cx)).collect();
        board(name, cans, window, cx)
    }

    fn on_shelf(&self, face: Face, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let id = face.id;
        let lifted = self.hovered == Some(id);
        let status = if face.is_open() { colors.good } else { colors.soft };
        let asleep = !face.is_here();
        let figure = placed(can(id, &face.name, TALL, cx), id, &self.shelf_places)
            .when(asleep, |el| el.opacity(0.45))
            .with_spring(
                "lift",
                SpringAnimation::new(lively()).to(if lifted { 10. } else { 0. }).from(-46.),
                |el, lift: f32| el.relative().top(px(-lift)),
            );
        let name: SharedString = face.name.clone().into();
        spot(ElementId::Name(format!("can-{id}").into()), name.clone(), figure, face.status(), status, each(window), cx)
            .on_hover(cx.listener(move |root, over: &bool, _, cx| {
                root.hovered = over.then_some(id);
                cx.notify();
            }))
            .on_click(cx.listener(move |root, _, window, cx| root.meet(id, window, cx)))
            .on_drop::<Thrown>(cx.listener(move |root, _, window, cx| root.meet(id, window, cx)))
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
        let cans: Vec<_> = self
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
                let figure = cluster(&faces, TALL * 0.8, cx).when(there == 0, |el| el.opacity(0.45));
                spot(
                    ElementId::Name(format!("group-{}", group.id).into()),
                    group.name.clone().into(),
                    figure,
                    status,
                    color,
                    each(window),
                    cx,
                )
                .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)))
                .into_any_element()
            })
            .collect();
        board("Groups", cans, window, cx)
    }

    fn dock(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let narrow = compact(window);
        let name = self.people.saved.name.clone();
        let mine = self.me.map(|me: EndpointId| {
            div()
                .id("mine")
                .cursor(CursorStyle::OpenHand)
                .on_drag(Thrown, |_, _, _, cx| cx.new(|_| Nothing))
                .child(placed(can(me, &name, TALL * 0.94, cx), me, &self.shelf_places))
                .with_spring("mine-in", SpringAnimation::new(gentle()).to(0.).from(150.), |el, down: f32| {
                    el.relative().top(px(down))
                })
        });
        let about = div()
            .flex()
            .flex_col()
            .gap(px(3.))
            .min_w_0()
            .child(title(name, 24.).truncate())
            .child(div().text_color(colors.soft).child("Pull the string onto someone, or press them."));
        let copy =
            button("copy", "Copy my link", Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.copy_link(cx)));
        let paste =
            icon_button("paste", "clipboard-paste", "Paste", cx).on_click(cx.listener(|root, _, window, cx| {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    root.follow(&text, window, cx);
                }
            }));
        let link =
            div().flex().flex_col().gap(px(10.)).when(!narrow, |el| el.w(px(270.))).child(copy).child(
                well(self.link_field.clone(), cx).when(cfg!(target_os = "android"), |el| el.pr_1().child(paste)),
            );
        if narrow {
            let row = div().flex().items_center().gap(px(18.)).children(mine).child(about);
            return div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(14.))
                .p(px(20.))
                .pb(px(20.) + edges(window).bottom)
                .bg(colors.paper)
                .child(row)
                .child(link);
        }
        let side = || div().flex_1().min_w_0();
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(28.))
            .px(px(44.))
            .py(px(20.))
            .bg(colors.paper)
            .child(side().child(about))
            .children(mine)
            .child(side().flex().justify_end().child(link))
    }
}

fn each(window: &Window) -> f32 {
    if compact(window) { 128. } else { 148. }
}

fn spot(
    id: ElementId,
    name: SharedString,
    figure: impl IntoElement,
    status: impl Into<SharedString>,
    color: Hsla,
    room: f32,
    cx: &App,
) -> Stateful<Div> {
    let status = status.into();
    pressable(div().id(id), format!("{name}, {status}"), cx)
        .rounded(px(14.))
        .flex()
        .flex_col()
        .items_center()
        .w(px(room))
        .child(
            div()
                .h(px(LABEL))
                .w_full()
                .flex()
                .flex_col()
                .items_center()
                .child(title(name, 17.).max_w_full().truncate())
                .child(div().text_size(px(13.)).line_height(px(18.)).text_color(color).child(status)),
        )
        .child(div().h(px(TALL)).flex().items_end().child(figure))
}

fn board(name: &'static str, cans: Vec<AnyElement>, window: &Window, cx: &App) -> Div {
    let colors = palette(cx);
    let room = f32::from(window.viewport_size().width - RAIL) - if compact(window) { 40. } else { 88. };
    let abreast = ((room + GAP) / (each(window) + GAP)).floor().max(1.) as usize;
    let plank = || {
        div()
            .absolute()
            .left(px(-14.))
            .right(px(-14.))
            .top(px(LABEL + TALL))
            .h(px(14.))
            .rounded(px(4.))
            .bg(if colors.dark { colors.paper } else { colors.sunk })
            .border_t_2()
            .border_color(colors.paper.opacity(0.9))
            .shadow_md()
    };
    let mut rows: Vec<Vec<AnyElement>> = Vec::new();
    for can in cans {
        match rows.last_mut() {
            Some(row) if row.len() < abreast => row.push(can),
            _ => rows.push(vec![can]),
        }
    }
    let rows = rows
        .into_iter()
        .map(|row| div().relative().child(plank()).child(div().relative().flex().gap(px(GAP)).children(row)));
    div().flex().flex_col().gap(px(24.)).child(title(name, 20.)).children(rows)
}
