use crate::app::Root;
use crate::input::{FieldEvent, TextField};
use crate::linen::{patch, seam};
use crate::people::Face;
use crate::photo;
use crate::sheet::Sheet;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::Frame;
use std::{collections::HashSet, path::PathBuf, sync::Arc};
use tincan_core::{Command, EndpointId, Kind, List, MOST_MEMBERS, Place, Profile, Standing};

pub struct Finding {
    username: String,
    name: String,
    line: String,
    photo: Option<Arc<RenderImage>>,
}

impl Root {
    pub fn open_gather(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextField::new("Name of the group", cx));
        window.focus(&name.focus_handle(cx), cx);
        self.show_sheet(Sheet::Gather { name, picked: HashSet::new() }, cx);
    }

    pub fn open_details(&mut self, place: Place, cx: &mut Context<Self>) {
        self.show_sheet(Sheet::Details(place), cx);
    }

    pub fn open_send(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.show_sheet(Sheet::Send(paths), cx);
    }

    pub fn open_lists(&mut self, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextField::new("Name of a new list", cx));
        let submit = cx.subscribe(&name, |root: &mut Self, _, event, cx| {
            if matches!(event, FieldEvent::Submitted) {
                root.make_list(cx);
            }
        });
        self.show_sheet(Sheet::Lists { name, _submit: submit }, cx);
    }

    pub fn found(&mut self, username: String, name: Option<String>, profile: Profile, cx: &mut Context<Self>) {
        let photo = photo::show(&profile.photo).map(|mut photo| {
            photo.pixels_mut().for_each(|pixel| pixel.0.swap(0, 2));
            Arc::new(RenderImage::new(vec![Frame::new(photo)]))
        });
        let name = name.unwrap_or_else(|| username.clone());
        self.show_sheet(Sheet::Found(Finding { username, name, line: profile.line, photo }), cx);
    }

    pub fn found_someone(&self, finding: &Finding, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let username = finding.username.clone();
        let known = self.people.faces().into_iter().find(|face| face.username.as_ref() == Some(&username));
        let ask = match known {
            Some(face) => button("ask", "Open the chat", Tone::Thread, cx)
                .on_click(cx.listener(move |root, _, window, cx| root.go(Some(Place::Peer(face.id)), window, cx))),
            None => button("ask", "Add friend", Tone::Thread, cx).on_click(cx.listener(move |root, _, _, cx| {
                root.handle.tell(Command::Find(username.clone()));
                root.close_sheet(cx);
            })),
        };
        let figure = div()
            .relative()
            .flex()
            .items_center()
            .justify_center()
            .size(px(132.))
            .rounded(px(24.))
            .overflow_hidden()
            .bg(colors.sunk);
        let figure = match &finding.photo {
            Some(photo) => figure
                .child(img(ImageSource::Render(photo.clone())).size_full().object_fit(ObjectFit::Cover))
                .child(seam(20., colors.paper.opacity(0.8))),
            None => figure.child(title(finding.name.chars().take(1).collect::<String>().to_uppercase(), 60.)),
        };
        centred()
            .child(figure)
            .child(title(finding.name.clone(), 26.).max_w_full().truncate())
            .child(div().text_color(colors.soft).child(format!("@{}", finding.username)))
            .when(!finding.line.is_empty(), |el| el.child(div().text_center().child(finding.line.clone())))
            .child(ask)
    }

    pub fn details(&self, place: Place, cx: &mut Context<Self>) -> Div {
        match place {
            Place::Peer(id) => self.person_details(id, cx),
            Place::Group(id) => self.group_details(id, cx),
        }
    }

    fn person_details(&self, id: EndpointId, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (place, face) = (Place::Peer(id), self.people.face(id));
        let line = self.people.line_of(id).cloned();
        let status = match face.handle() {
            Some(handle) => format!("{handle}, {}", face.status().to_lowercase()),
            None => face.status().into(),
        };
        let call = (face.is_here() && self.people.on_call != Some(place)).then(|| {
            let label = if self.people.on_call.is_some() { "Hang up and call" } else { "Call" };
            button("details-call", label, Tone::Quiet, cx)
                .on_click(cx.listener(move |root, _, window, cx| root.call(place, window, cx)))
        });
        let send = (face.is_here() || self.can_wait(place)).then(|| {
            button("details-send", "Send files", Tone::Quiet, cx).on_click(cx.listener(move |root, _, window, cx| {
                root.go(Some(place), window, cx);
                root.choose(Some(place), false, cx);
            }))
        });
        let befriend = (face.is_open() && !face.friend).then(|| {
            button("details-befriend", "Become friends", Tone::Quiet, cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    root.handle.tell(Command::Befriend(id));
                    root.close_sheet(cx);
                },
            ))
        });
        let loud = self.people.saved.volumes.get(&id).copied().unwrap_or(1.);
        let route = face.signal.zip(face.route()).map(|(route, text)| {
            div()
                .flex()
                .max_w_full()
                .items_center()
                .gap(px(8.))
                .text_size(px(14.))
                .text_color(colors.soft)
                .child(signal(route.strength, cx))
                .child(div().min_w_0().child(text))
        });
        let check = button("details-check", "Check it is them", Tone::Quiet, cx)
            .on_click(cx.listener(move |root, _, _, cx| root.open_check(id, cx)));
        let clear = self.clear_button(place, cx);
        let remove = face.friend.then(|| {
            self.careful("unfriend", "Remove friend", "Press again to remove", cx, move |root, window, cx| {
                root.handle.tell(Command::Unfriend(id));
                root.go(None, window, cx);
            })
        });
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                centred()
                    .child(patch(id, 132.))
                    .child(title(face.name.clone(), 26.).max_w_full().truncate())
                    .child(div().text_color(if face.is_open() { colors.good } else { colors.soft }).child(status))
                    .children(route)
                    .children(line.map(|line| div().text_center().child(line)))
                    .child(
                        acts()
                            .justify_center()
                            .children(self.connection(id, &face, cx))
                            .children(call)
                            .children(send)
                            .children(befriend),
                    ),
            )
            .child(self.volume(id, Kind::Voice, loud, cx))
            .when(face.friend, |el| el.child(self.trust(&face, cx)))
            .when(self.can_wait(place), |el| el.child(self.quiet_row(place, cx)))
            .child(acts().child(check).child(clear).children(remove))
    }

    fn trust(&self, face: &Face, cx: &mut Context<Self>) -> Div {
        let id = face.id;
        let saved = &self.people.saved;
        let takes = saved.takes(id);
        let text = match takes {
            true => "You are friends, so what they send is saved by itself.",
            false => "You are asked about everything they send.",
        };
        let takes = switch("takes", "Save their files", takes, cx)
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Takes(vec![id], !takes))));
        let chips = saved.lists.iter().enumerate().map(|(ix, list)| {
            chip(("on-list", ix), list.name.clone(), list.members.contains(&id), cx)
                .on_click(cx.listener(move |root, _, _, _| root.toggle_listed(ix, id)))
        });
        let chips: Vec<_> = chips.collect();
        let nick = button("details-nick", "Change", Tone::Quiet, cx)
            .on_click(cx.listener(move |root, _, window, cx| root.open_nick(id, window, cx)));
        let edit = button("details-lists", "Change the lists", Tone::Quiet, cx)
            .on_click(cx.listener(|root, _, _, cx| root.open_lists(cx)));
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(row(about("Nickname", "A name for them that only you see.", cx), nick))
            .child(row(about("Save their files", text, cx), takes))
            .child(row(about("Lists", "Family, work, a team: people who belong together.", cx), edit))
            .when(!chips.is_empty(), |el| el.child(acts().children(chips)))
    }

    fn open_nick(&mut self, id: EndpointId, window: &mut Window, cx: &mut Context<Self>) {
        let nick = self.people.saved.nicks.get(&id).cloned().unwrap_or_default();
        let name = cx.new(|cx| {
            let mut field = TextField::new("Nickname", cx);
            field.set_text(nick, window, cx);
            field
        });
        window.focus(&name.focus_handle(cx), cx);
        self.show_sheet(Sheet::Nick(id, name), cx);
    }

    pub fn nickname(&self, id: EndpointId, name: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let field = name.clone();
        let save = button("save-nick", "Save", Tone::Thread, cx).on_click(cx.listener(move |root, _, _, cx| {
            root.handle.tell(Command::Nick(id, field.read(cx).text().to_owned()));
            root.open_details(Place::Peer(id), cx);
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child("Only you see it. Leave it empty to use the name they gave themselves.")
            .child(div().flex().gap(px(8.)).child(well(name, cx).flex_1().min_w_0()).child(save))
    }

    fn open_rename(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.people.title(Place::Group(id));
        let name = cx.new(|cx| {
            let mut field = TextField::new("Name of the group", cx);
            field.set_text(before, window, cx);
            field
        });
        window.focus(&name.focus_handle(cx), cx);
        self.show_sheet(Sheet::Rename(id, name), cx);
    }

    pub fn new_name(&self, id: u64, name: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let field = name.clone();
        let save = button("save-name", "Save", Tone::Thread, cx).on_click(cx.listener(move |root, _, _, cx| {
            let name = field.read(cx).text().trim().to_owned();
            if !name.is_empty() {
                root.handle.tell(Command::RenameGroup(id, name));
                root.open_details(Place::Group(id), cx);
            }
        }));
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child("Everyone in the group sees it. Whoever is away gets it when you meet.")
            .child(div().flex().gap(px(8.)).child(well(name, cx).flex_1().min_w_0()).child(save))
    }

    fn group_details(&self, id: u64, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let place = Place::Group(id);
        let faces = self.people.others(place);
        let members: Vec<_> = faces
            .iter()
            .map(|face| {
                let person = Place::Peer(face.id);
                pressable(div().id(ElementId::Name(format!("member-{}", face.id).into())), face.name.clone(), cx)
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .p(px(6.))
                    .rounded(RADIUS)
                    .hover(|s| s.bg(colors.ink.opacity(0.08)))
                    .child(patch(face.id, 48.))
                    .child(about(face.name.clone(), face.status(), cx))
                    .on_click(cx.listener(move |root, _, _, cx| root.open_details(person, cx)))
            })
            .collect();
        let rename = icon_button("rename", "pencil", "Change the name", cx)
            .on_click(cx.listener(move |root, _, window, cx| root.open_rename(id, window, cx)));
        let add = (faces.len() + 1 < MOST_MEMBERS).then(|| {
            button("details-add", "Add someone", Tone::Thread, cx)
                .on_click(cx.listener(move |root, _, _, cx| root.show_sheet(Sheet::Add(id), cx)))
        });
        let leave = self.careful("leave", "Leave the group", "Press again to leave", cx, move |root, window, cx| {
            root.handle.tell(Command::Leave(id));
            root.go(None, window, cx);
        });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(title(self.people.title(place), 26.).min_w_0().truncate())
                    .child(rename),
            )
            .child(
                div().text_color(colors.soft).child(
                    "Whoever was away gets the messages and files from anyone who was there, as soon as they meet.",
                ),
            )
            .child(div().flex().flex_col().gap(px(2.)).children(members))
            .child(self.quiet_row(place, cx))
            .child(acts().children(add).child(self.clear_button(place, cx)).child(leave))
    }

    fn quiet_row(&self, place: Place, cx: &mut Context<Self>) -> Div {
        let quiet = self.people.is_quiet(place);
        let switch = switch("quiet", "Quiet", quiet, cx)
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Quiet(place, !quiet))));
        row(about("Quiet", "Nothing pops up for new messages and files. Calls still ring.", cx), switch)
    }

    fn clear_button(&self, place: Place, cx: &mut Context<Self>) -> Stateful<Div> {
        self.careful("clear", "Clear the chat", "Press again to clear", cx, move |root, _, cx| {
            root.handle.tell(Command::Clear(place));
            root.close_sheet(cx);
        })
    }

    fn careful(
        &self,
        id: &'static str,
        label: &'static str,
        again: &'static str,
        cx: &mut Context<Self>,
        act: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> Stateful<Div> {
        let sure = self.sure == Some(id);
        let (label, tone) = if sure { (again, Tone::Thread) } else { (label, Tone::Quiet) };
        button(id, label, tone, cx).on_click(cx.listener(move |root, _, window, cx| {
            if root.sure == Some(id) {
                act(root, window, cx);
            } else {
                root.sure = Some(id);
            }
            cx.notify();
        }))
    }

    pub fn send_to(&self, paths: &[PathBuf], cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let names: Vec<_> =
            paths.iter().filter_map(|path| path.file_name()).map(|name| name.to_string_lossy()).take(4).collect();
        let more = paths.len() - names.len();
        let names = match more {
            0 => names.join(", "),
            more => format!("{} and {more} more", names.join(", ")),
        };
        let people =
            self.people.faces().into_iter().filter(|face| face.is_here() || self.can_wait(Place::Peer(face.id)));
        let people = people.map(|face| (Place::Peer(face.id), face.name.clone(), patch(face.id, 62.)));
        let groups = self.people.saved.groups.iter().map(|group| {
            let place = Place::Group(group.id);
            (place, group.name.clone(), crate::app::cluster(&self.people.others(place), 62.))
        });
        let choices: Vec<_> = people
            .chain(groups)
            .enumerate()
            .map(|(ix, (place, name, figure))| {
                tile(("send-to", ix), name, figure, false, cx).on_click(cx.listener(move |root, _, window, cx| {
                    if let Some(Sheet::Send(paths)) = &mut root.sheet {
                        let paths = std::mem::take(paths);
                        root.go(Some(place), window, cx);
                        root.send(place, paths, cx);
                    }
                }))
            })
            .collect();
        let nobody = choices.is_empty();
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_color(colors.soft).child(names))
            .when(nobody, |el| {
                el.child(
                    "Nobody is here right now. Open Tincan on the other device, or find someone by their username.",
                )
            })
            .child(acts().children(choices))
    }

    fn change_lists(&self, change: impl FnOnce(&mut Vec<List>)) {
        let mut lists = self.people.saved.lists.clone();
        change(&mut lists);
        self.handle.tell(Command::Lists(lists));
    }

    fn toggle_listed(&self, ix: usize, id: EndpointId) {
        self.change_lists(|lists| {
            let Some(list) = lists.get_mut(ix) else { return };
            let before = list.members.len();
            list.members.retain(|member| *member != id);
            if list.members.len() == before {
                list.members.push(id);
            }
        });
    }

    fn make_list(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Lists { name: field, .. }) = &self.sheet else { return };
        let name = field.read(cx).text().trim().to_owned();
        if name.is_empty() {
            return self.say("Give the list a name.", cx);
        }
        self.change_lists(|lists| lists.push(List { name, ..List::default() }));
        self.open_lists(cx);
    }

    pub fn lists(&self, name: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let friends: Vec<_> = self.people.faces().into_iter().filter(|face| face.friend).collect();
        let lists = self.people.saved.lists.iter().enumerate().map(|(ix, list)| {
            let ids = list.members.clone();
            let takes = ids.iter().all(|id| self.people.saved.takes(*id));
            let remove = icon_button(("remove-list", ix), "trash-2", "Remove this list", cx).on_click(cx.listener(
                move |root, _, _, _| {
                    root.list = None;
                    root.change_lists(|lists| {
                        if ix < lists.len() {
                            lists.remove(ix);
                        }
                    });
                },
            ));
            let takes = switch(("list-takes", ix), "Save their files", takes, cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Takes(ids.clone(), !takes))));
            let members = friends.iter().map(|face| {
                let id = face.id;
                let key = ElementId::Name(format!("listed-{ix}-{id}").into());
                chip(key, face.name.clone(), list.members.contains(&id), cx)
                    .on_click(cx.listener(move |root, _, _, _| root.toggle_listed(ix, id)))
            });
            let members: Vec<_> = members.collect();
            div()
                .flex()
                .flex_col()
                .gap(px(12.))
                .p(px(14.))
                .rounded(RADIUS)
                .bg(colors.ink.opacity(0.05))
                .child(row(title(list.name.clone(), 20.).flex_1().min_w_0().truncate(), remove))
                .child(acts().children(members))
                .child(row(about("Save their files", "Without asking you, for everyone on this list.", cx), takes))
        });
        let lists: Vec<_> = lists.collect();
        let make =
            button("make-list", "Add", Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.make_list(cx)));
        let hint = match friends.is_empty() {
            true => "Lists are for friends. Become friends with someone first.",
            false => "Put friends together, and set for all of them at once whether their files are saved.",
        };
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(div().text_color(colors.soft).child(hint))
            .children(lists)
            .child(div().flex().gap(px(8.)).child(well(name, cx).flex_1().min_w_0()).child(make))
    }

    pub fn gather(&self, name: Entity<TextField>, picked: &HashSet<EndpointId>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choices: Vec<_> = self.people.faces().into_iter().filter(|face| face.friend || face.is_open()).collect();
        let nobody = choices.is_empty();
        let choices = choices.into_iter().map(|face| {
            let id = face.id;
            let key = ElementId::Name(format!("choice-{id}").into());
            tile(key, face.name, patch(id, 62.), picked.contains(&id), cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    if let Some(Sheet::Gather { picked, .. }) = &mut root.sheet
                        && !picked.remove(&id)
                        && picked.len() < MOST_MEMBERS - 1
                    {
                        picked.insert(id);
                    }
                    cx.notify();
                },
            ))
        });
        let choices: Vec<_> = choices.collect();
        let ready = !picked.is_empty();
        let field = name.clone();
        let make = button("make", "Make the group", Tone::Thread, cx).when(!ready, |el| el.opacity(0.45)).on_click(
            cx.listener(move |root, _, _, cx| {
                let name = field.read(cx).text().trim().to_owned();
                let picked = match &root.sheet {
                    Some(Sheet::Gather { picked, .. }) if !picked.is_empty() => picked.iter().copied().collect(),
                    _ => return root.say("Pick at least one person.", cx),
                };
                if name.is_empty() {
                    return root.say("Give the group a name.", cx);
                }
                root.handle.tell(Command::Gather(name, picked));
                root.close_sheet(cx);
            }),
        );
        div()
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(well(name, cx))
            .when(nobody, |el| {
                el.child(
                    div().text_color(colors.soft).child("Connect to someone first. Then you can put them in a group."),
                )
            })
            .child(acts().children(choices))
            .child(make)
    }

    pub fn add(&self, group: u64, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choices = self.people.faces().into_iter().filter(|face| {
            (face.friend || face.standing == Standing::Open)
                && self.people.saved.group(group).is_some_and(|group| !group.has(face.id))
        });
        let choices: Vec<_> = choices
            .map(|face| {
                let id = face.id;
                let key = ElementId::Name(format!("choice-{id}").into());
                tile(key, face.name, patch(id, 62.), false, cx).on_click(cx.listener(move |root, _, _, cx| {
                    root.handle.tell(Command::Add(group, id));
                    root.close_sheet(cx);
                }))
            })
            .collect();
        match choices.is_empty() {
            true => div().text_color(colors.soft).child("Everyone you know is already in this group."),
            false => acts().children(choices),
        }
    }
}

fn centred() -> Div {
    div().flex().flex_col().items_center().gap(px(10.))
}

pub fn acts() -> Div {
    div().flex().flex_wrap().gap(px(8.))
}

fn tile(id: impl Into<ElementId>, name: String, figure: Div, on: bool, cx: &App) -> Stateful<Div> {
    let colors = palette(cx);
    pressable(div().id(id), name.clone(), cx)
        .aria_toggled(if on { Toggled::True } else { Toggled::False })
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.))
        .w(px(94.))
        .p(px(10.))
        .rounded(px(14.))
        .bg(if on { colors.thread.opacity(0.18) } else { colors.ink.opacity(0.05) })
        .when(on, |el| el.border_color(colors.thread))
        .hover(|s| s.bg(colors.ink.opacity(0.1)))
        .child(figure)
        .child(div().max_w_full().truncate().text_size(px(13.)).child(name))
}
