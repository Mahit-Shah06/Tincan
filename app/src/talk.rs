use crate::app::Root;
use crate::linen::{cloth, patch, placed, seam, sewing};
use crate::people::{Entry, Face, Moving};
use crate::theme::{paint, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::time::Duration;
use tincan_core::{Command, EndpointId, Flow, Place, Standing, TransferKey};

const HEAD: f32 = 204.;
const WIDEST: Pixels = px(560.);
const WRITE: &str = match cfg!(target_os = "android") {
    true => "Write something, or send files with the paperclip.",
    false => "Write something, or drop files and folders anywhere here.",
};

impl Root {
    pub fn talk_page(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let faces = self.me.map_or(Vec::new(), |me| self.people.others(place, me));
        let lines: Vec<_> = faces.iter().filter_map(|face| self.people.line(face)).collect();
        if let Some(cords) = &self.cords {
            cords.update(cx, |cords, cx| cords.show(lines, cx));
        }
        let anyone = faces.iter().any(Face::is_open);
        let talk = self.people.talk(place);
        let (state, quiet) = (talk.list.clone(), talk.entries.is_empty());
        let root = cx.entity();
        let entries = list(state, move |ix, window, cx| root.update(cx, |root, cx| root.entry(place, ix, window, cx)))
            .size_full()
            .px(px(28.))
            .pb(px(8.));
        let hint = quiet.then(|| {
            div().absolute().inset_0().flex().items_center().justify_center().p(px(30.)).child(
                div().max_w(px(380.)).text_center().text_color(colors.soft).child(match anyone {
                    true => WRITE,
                    false => "Nobody is connected here right now. What you write needs someone on the other end.",
                }),
            )
        });
        let pick = |id: &'static str, name: &'static str, label: &'static str, folders: bool| {
            icon_button(id, name, label, cx)
                .on_click(cx.listener(move |root, _, _, cx| root.choose(place, folders, cx)))
        };
        let send = pressable(div().id("send"), "Send", cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(RADIUS)
            .bg(colors.thread)
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.7))
            .child(icon("arrow-up", 20., colors.on_thread))
            .on_click(cx.listener(|root, _, window, cx| root.say_it(window, cx)));
        let composer = felt(18., cx)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .mx(px(12.))
            .mb(px(14.) + edges(window).bottom)
            .mt(px(10.))
            .p(px(9.))
            .when(!anyone, |el| el.opacity(0.55))
            .child(pick("files", "paperclip", "Send files", false))
            .when(!cfg!(target_os = "android"), |el| el.child(pick("folders", "folder", "Send a folder", true)))
            .child(div().flex_1().min_w_0().px(px(8.)).child(self.composer.clone()))
            .child(send);
        div()
            .id("talk")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.bg(colors.thread.opacity(0.12)))
            .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, _, _| {
                root.handle.tell(Command::Send(place, paths.paths().to_vec()));
            }))
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .child(cloth(cx))
                    .child(self.head(place, faces, window, cx))
                    .child(self.beside_screens(place, div().relative().child(entries).children(hint), window, cx)),
            )
            .child(composer)
    }

    fn head(
        &self,
        place: Place,
        faces: Vec<Face>,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let narrow = compact(window);
        let tall = match faces.len() {
            0..=1 => 104.,
            2..=3 => 84.,
            _ => 60.,
        };
        let mine = self.me.map(|me| placed(patch(me, 104.), me, &self.places));
        let single = matches!(place, Place::Peer(_));
        let theirs = faces.iter().map(|face| {
            let figure = placed(patch(face.id, tall), face.id, &self.places);
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(5.))
                .child(figure.when(!face.is_open(), |el| el.opacity(0.45)))
                .when(!single && !narrow, |el| {
                    el.child(
                        div()
                            .max_w(px(90.))
                            .truncate()
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .child(face.name.clone()),
                    )
                })
        });
        let on_call = self.people.calls.get(&place).map_or(0, Vec::len);
        let status = match (place, faces.first()) {
            _ if self.people.on_call == Some(place) => match on_call {
                0 => "Calling".into(),
                1 if single => "On a call".into(),
                others => format!("{} on the call", others + 1),
            },
            (Place::Peer(_), Some(face)) => match face.handle() {
                Some(handle) if !narrow => format!("{handle}, {}", face.status().to_lowercase()),
                _ => face.status().to_owned(),
            },
            _ => {
                let there = faces.iter().filter(|face| face.is_open()).count();
                format!("{there} of {} connected", faces.len())
            }
        };
        let connected = faces.iter().any(Face::is_open);
        let theirs: Vec<_> = theirs.collect();
        let elsewhere = self.people.unread_elsewhere(place);
        let back = div()
            .relative()
            .flex_none()
            .child(
                icon_button("back", "arrow-left", "Everyone", cx)
                    .on_click(cx.listener(|root, _, window, cx| root.go(None, window, cx))),
            )
            .when(elsewhere > 0, |el| el.child(badge(elsewhere, cx).absolute().top(px(-6.)).right(px(-6.))));
        let names = div()
            .flex_1()
            .min_w_0()
            .flex()
            .map(|el| if narrow { el.flex_col() } else { el.items_center().gap(px(12.)) })
            .child(title(self.people.title(place), if narrow { 20. } else { 24. }).min_w_0().truncate())
            .child(
                div().min_w_0().truncate().text_color(if connected { colors.good } else { colors.soft }).child(status),
            );
        let calling = self.people.on_call == Some(place);
        div()
            .id("head")
            .relative()
            .flex_none()
            .h(px(HEAD) + edges(window).top)
            .child(
                div()
                    .absolute()
                    .left(px(20.))
                    .right(px(20.))
                    .bottom_0()
                    .border_b_2()
                    .border_dashed()
                    .border_color(colors.ink.opacity(0.3)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(16.) + edges(window).top)
                    .left(px(16.))
                    .right(px(16.))
                    .flex()
                    .items_center()
                    .gap(px(if narrow { 4. } else { 12. }))
                    .child(back)
                    .child(names)
                    .children(self.call_action(place, connected, cx))
                    .when(!(narrow && calling), |el| el.children(self.actions(place, faces.first(), cx))),
            )
            .child(
                div()
                    .absolute()
                    .left(px(if narrow { 24. } else { 44. }))
                    .right(px(if narrow { 24. } else { 44. }))
                    .bottom(px(16.))
                    .h(px(108.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .children(mine)
                    .child(div().flex().items_center().gap(px(if narrow { 6. } else { 16. })).children(theirs)),
            )
            .children(self.cords.clone().map(|cords| div().absolute().inset_0().child(cords)))
    }

    fn call_action(&self, place: Place, anyone: bool, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.people.on_call == Some(place) {
            return Some(self.call_controls(place, cx).into_any_element());
        }
        let label = if self.people.calls.contains_key(&place) { "Join the call" } else { "Call" };
        let call = icon_button("call", "phone", label, cx);
        let call = call.on_click(cx.listener(move |root, _, window, cx| root.call(place, window, cx)));
        anyone.then(|| call.into_any_element())
    }

    fn actions(&self, place: Place, face: Option<&Face>, cx: &mut Context<Self>) -> Vec<AnyElement> {
        match (place, face) {
            (Place::Peer(id), Some(face)) if face.is_open() => {
                let befriend = icon_button("befriend", "heart-handshake", "Become friends", cx).on_click(cx.listener(
                    move |root, _, _, cx| {
                        let name = root.people.face(id).name;
                        if !root.people.wants.contains(&id) {
                            root.say(format!("{name} is asked to be friends"), cx);
                        }
                        root.handle.tell(Command::Befriend(id));
                    },
                ));
                let leave = icon_button("hangup", "unplug", "Disconnect", cx)
                    .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::HangUp(id))));
                let check = icon_button("check", "shield-check", "Check that it is really them", cx)
                    .on_click(cx.listener(move |root, _, _, cx| root.open_check(id, cx)));
                let befriend = (!face.friend).then(|| befriend.into_any_element());
                befriend.into_iter().chain([check.into_any_element(), leave.into_any_element()]).collect()
            }
            (Place::Peer(id), Some(face)) => {
                let remove = icon_button("unfriend", "trash-2", "Remove from friends", cx).on_click(cx.listener(
                    move |root, _, window, cx| {
                        root.handle.tell(Command::Unfriend(id));
                        root.go(None, window, cx);
                    },
                ));
                let connect = button("connect", "Connect", Tone::Thread, cx)
                    .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Meet(id))));
                let calling = !matches!(face.standing, Standing::Away(_));
                let remove = face.friend.then(|| remove.into_any_element());
                remove.into_iter().chain((!calling).then(|| connect.into_any_element())).collect()
            }
            (Place::Group(id), _) if self.people.saved.group(id).is_some() => {
                let add = icon_button("add", "user-plus", "Add someone", cx)
                    .on_click(cx.listener(move |root, _, _, cx| root.open_add(id, cx)));
                let leave = icon_button("leave", "log-out", "Leave the group", cx).on_click(cx.listener(
                    move |root, _, window, cx| {
                        root.handle.tell(Command::Leave(id));
                        root.go(None, window, cx);
                    },
                ));
                vec![add.into_any_element(), leave.into_any_element()]
            }
            _ => Vec::new(),
        }
    }

    fn entry(&mut self, place: Place, ix: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let Some(talk) = self.people.talks.get(&place) else { return Empty.into_any_element() };
        let author = |entry: &Entry| match entry {
            Entry::Text { from, .. } => Some(*from),
            Entry::File(key) => {
                let mine = self.people.moving.get(key).is_some_and(|moving| moving.transfer.mine);
                if mine { self.me } else { Some(key.peer) }
            }
            Entry::Note(_) => None,
        };
        let Some(entry) = talk.entries.get(ix) else { return Empty.into_any_element() };
        let from = author(entry);
        let goes_on = ix > 0 && from.is_some() && talk.entries.get(ix - 1).and_then(author) == from;
        let mine = from == self.me;
        let content = match entry {
            Entry::Note(text) => {
                return div()
                    .w_full()
                    .py(px(12.))
                    .flex()
                    .justify_center()
                    .text_color(colors.soft)
                    .text_size(px(13.))
                    .child(div().max_w_full().text_center().child(text.clone()))
                    .into_any_element();
            }
            Entry::Text { from, text } => {
                let look = paint(*from);
                let (ground, ink) = if mine { (look.fill, look.ink) } else { (colors.paper, colors.ink) };
                div()
                    .relative()
                    .max_w(WIDEST)
                    .px(px(18.))
                    .py(px(12.))
                    .rounded(px(12.))
                    .bg(ground)
                    .text_color(ink)
                    .shadow_sm()
                    .child(seam(8., ink.opacity(0.32)))
                    .child(text.clone())
                    .into_any_element()
            }
            Entry::File(key) => match self.people.moving.get(key) {
                Some(moving) => self.file(*key, moving, matches!(place, Place::Group(_)), cx),
                None => Empty.into_any_element(),
            },
        };
        let small = |id: EndpointId| patch(id, 40.);
        let beside = |id: Option<EndpointId>| div().flex_none().w(px(40.)).children(id.filter(|_| !goes_on).map(small));
        let named = (matches!(place, Place::Group(_)) && !mine && !goes_on)
            .then(|| from.map(|id| self.people.face(id).name))
            .flatten();
        let row = div()
            .id(("entry", ix))
            .w_full()
            .flex()
            .items_start()
            .gap(px(12.))
            .pt(px(if goes_on { 4. } else { 14. }))
            .when(mine, |el| el.flex_row_reverse())
            .child(beside(from))
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .children(named.map(|name| div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name)))
                    .child(content),
            );
        match ix + 1 == talk.entries.len() {
            true => arriving(("arriving", ix), row).into_any_element(),
            false => row.into_any_element(),
        }
    }

    fn file(&self, key: TransferKey, moving: &Moving, group: bool, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let transfer = &moving.transfer;
        let look = paint(if transfer.mine { self.me.unwrap_or(key.peer) } else { key.peer });
        let name = match transfer.names.as_slice() {
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} and {} more", rest.len()),
            [] => "Files".into(),
        };
        let size = match transfer.files {
            1 => size_text(transfer.bytes),
            files => format!("{files} files, {}", size_text(transfer.bytes)),
        };
        let person = self.people.face(key.peer).name;
        let going = transfer.flow == Flow::Going;
        let status = match &transfer.flow {
            Flow::Offered if transfer.mine => format!("{size}. Waiting for {person}"),
            Flow::Offered => size,
            Flow::Going if moving.speed > 0. => {
                let left = transfer.bytes.saturating_sub(moving.done) as f64 / moving.speed;
                let speed = size_text(moving.speed as u64);
                format!("{speed}/s, {}", left_text(Duration::from_secs_f64(left.min(1e7))))
            }
            Flow::Going => size,
            Flow::Paused => format!("Paused at {:.0}%", moving.part() * 100.),
            Flow::Waiting => format!("Goes on when {person} is back"),
            Flow::Kept(_) if transfer.mine && group => format!("{size}. {person} has it"),
            Flow::Kept(_) if transfer.mine => format!("{size}. Delivered"),
            Flow::Kept(_) => format!("{size}. Saved"),
            Flow::Declined if transfer.mine => format!("{person} did not take it"),
            Flow::Declined => "You did not take it".into(),
            Flow::Stopped(why) => why.clone(),
        };
        let halted = matches!(transfer.flow, Flow::Paused | Flow::Waiting);
        let bar = moving.is_begun().then(|| {
            let thread = if halted { colors.soft } else { colors.thread };
            let holes = colors.ink.opacity(0.35);
            div().w_full().with_spring("bar", SpringAnimation::new(gentle()).to(moving.part()), move |el, part: f32| {
                el.child(sewing(part, thread, holes))
            })
        });
        let answer =
            |yes: bool| cx.listener(move |root, _: &ClickEvent, _, _| root.handle.tell(Command::Take(key, yes)));
        let buttons = match &transfer.flow {
            Flow::Offered if !transfer.mine => Some(
                div()
                    .flex()
                    .gap(px(8.))
                    .child(button("take", "Save", Tone::Thread, cx).on_click(answer(true)))
                    .child(button("refuse", "No thanks", Tone::Quiet, cx).on_click(answer(false))),
            ),
            Flow::Kept(paths) if !paths.is_empty() => {
                let path = paths[0].clone();
                let show = button(
                    "show",
                    if cfg!(target_os = "android") { "Open downloads" } else { "Show in folder" },
                    Tone::Quiet,
                    cx,
                );
                Some(div().flex().child(show.on_click(move |_, _, cx| reveal(&path, cx))))
            }
            _ => None,
        };
        let stoppable = going || halted || (transfer.mine && transfer.flow == Flow::Offered);
        let stop = stoppable.then(|| {
            icon_button("stop", "x", "Stop", cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Stop(key))))
        });
        let hold = match transfer.flow {
            Flow::Going => Some(("pause", "Pause", Command::Pause as fn(TransferKey) -> Command)),
            Flow::Paused => Some(("play", "Go on", Command::Resume as fn(TransferKey) -> Command)),
            _ => None,
        };
        let hold = hold.map(|(name, label, command)| {
            icon_button("hold", name, label, cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(command(key))))
        });
        let kind = if transfer.files > 1 { "folder" } else { "file" };
        felt(14., cx)
            .w(px(400.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(42.))
                            .rounded(px(11.))
                            .bg(look.fill)
                            .child(icon(kind, 21., look.ink)),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(name))
                            .child(div().text_size(px(13.)).line_height(px(18.)).text_color(colors.soft).child(status)),
                    )
                    .children(hold)
                    .children(stop),
            )
            .children(bar)
            .children(buttons)
            .into_any_element()
    }
}

#[cfg(not(target_os = "android"))]
fn reveal(path: &std::path::Path, cx: &App) {
    cx.reveal_path(path);
}

#[cfg(target_os = "android")]
fn reveal(_: &std::path::Path, _: &App) {
    crate::android::open_downloads();
}
