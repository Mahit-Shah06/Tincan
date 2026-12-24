use crate::can::{Places, can};
use crate::cord::{Cords, Hang, Pulled};
use crate::input::{FieldEvent, TextField};
use crate::people::{Entry, People};
use crate::screen::Screens;
use crate::sheet::{Close, Sheet};
use crate::theme::{follow_system, palette};
use crate::ui::*;
use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{prelude::*, *};
use std::time::Duration;
use tincan_core::{Command, EndpointId, Event, Flow, Handle, Link, Place, Standing};

pub const RAIL: Pixels = px(80.);

pub struct Root {
    pub handle: Handle,
    pub people: People,
    pub me: Option<EndpointId>,
    pub page: Option<Place>,
    pub shelf_places: Places,
    pub shelf_cords: Option<Entity<Cords>>,
    pub talk_places: Places,
    pub talk_cords: Option<Entity<Cords>>,
    pub composer: Entity<TextField>,
    pub link_field: Entity<TextField>,
    pub sheet: Option<Sheet>,
    pub hovered: Option<EndpointId>,
    pub focus: FocusHandle,
    pub muted: bool,
    pub sharing: bool,
    pub screens: Screens,
    pub filling: bool,
    said: Option<SharedString>,
    silence: Task<()>,
    _watching: Vec<Subscription>,
}

impl Root {
    pub fn new(
        handle: Handle,
        mut events: UnboundedReceiver<Event>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |root, window, cx| root.hear(event, window, cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        follow_system(window.appearance(), cx);
        let composer = cx.new(|cx| TextField::new("Write something", cx));
        let link_field = cx.new(|cx| TextField::new("Paste a link from someone", cx));
        let watching = vec![
            cx.subscribe_in(&composer, window, |root: &mut Self, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    root.say_it(window, cx);
                }
            }),
            cx.subscribe_in(&link_field, window, |root: &mut Self, field, event, window, cx| {
                let text = field.read(cx).text().to_owned();
                if matches!(event, FieldEvent::Submitted) || text.trim().parse::<Link>().is_ok() {
                    root.follow(&text, window, cx);
                }
            }),
            cx.observe_window_activation(window, |root, window, cx| {
                if let Some(place) = root.page.filter(|_| window.is_window_active()) {
                    root.people.talk(place).unread = 0;
                    cx.notify();
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                follow_system(window.appearance(), cx);
                cx.notify();
            }),
            cx.on_app_quit(|root, _| {
                let closed = root.handle.quit();
                async move { drop(closed.await) }
            }),
        ];
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        Self {
            handle,
            people: People::default(),
            me: None,
            page: None,
            shelf_places: Places::default(),
            shelf_cords: None,
            talk_places: Places::default(),
            talk_cords: None,
            composer,
            link_field,
            sheet: None,
            hovered: None,
            focus,
            muted: false,
            sharing: false,
            screens: Screens::default(),
            filling: false,
            said: None,
            silence: Task::ready(()),
            _watching: watching,
        }
    }

    fn hear(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let looking_at = self.page.filter(|_| window.is_window_active());
        self.people.hear(&event, looking_at);
        match &event {
            Event::Ready(me, _) => {
                self.me = Some(*me);
                let cords = cx.new(|_| Cords::new(*me, Hang::Upright, self.shelf_places.clone()));
                self._watching.push(cx.subscribe_in(&cords, window, |root: &mut Self, _, Pulled(id), window, cx| {
                    root.meet(*id, window, cx);
                }));
                self.shelf_cords = Some(cords);
                self.talk_cords = Some(cx.new(|_| Cords::new(*me, Hang::Across, self.talk_places.clone())));
            }
            Event::Person { id, name, standing: Standing::Open } => {
                let called = self.page.is_none() && !self.people.saved.knows(*id);
                if called {
                    self.go(Some(Place::Peer(*id)), window, cx);
                }
                self.say(format!("Connected to {name}"), cx);
            }
            Event::Person { name, standing: Standing::Away(Some(why)), .. } => {
                let hint = match self.people.saved.introductions {
                    true => "",
                    false => {
                        " If you are on different networks, both of you can switch introductions on in the settings."
                    }
                };
                let hint = if why == "They declined." { "" } else { hint };
                self.say(format!("{name} could not be reached. {why}{hint}"), cx);
            }
            Event::Person { id, name, standing: Standing::Asking } => {
                self.alert(format!("ask-{id}"), format!("{name} wants to connect"), "", window, cx);
            }
            Event::Said { place, from, text } => {
                let mine = Some(*from) == self.me;
                if !mine {
                    let name = self.people.face(*from).name;
                    self.alert(format!("text-{from}"), name, text, window, cx);
                }
                let place = *place;
                let ids = if mine {
                    self.me
                        .map_or(Vec::new(), |me| self.people.others(place, me))
                        .into_iter()
                        .map(|face| face.id)
                        .collect()
                } else {
                    vec![*from]
                };
                for cords in [&self.shelf_cords, &self.talk_cords].into_iter().flatten() {
                    cords.update(cx, |cords, cx| ids.iter().for_each(|id| cords.pulse(*id, mine, cx)));
                }
            }
            Event::Transfer(transfer) if !transfer.mine && transfer.flow == Flow::Offered => {
                let name = self.people.face(transfer.key.peer).name;
                let about = format!("{} ({})", transfer.names.join(", "), size_text(transfer.bytes));
                self.alert(
                    format!("file-{}", transfer.key.id),
                    format!("{name} wants to send you files"),
                    &about,
                    window,
                    cx,
                );
            }
            Event::Call { place, people, .. } => {
                self.muted &= self.people.on_call.is_some();
                self.sharing &= self.people.on_call.is_some();
                if let Some(first) =
                    people.first().filter(|_| self.people.ringing().is_some_and(|(at, _)| at == *place))
                {
                    let title = format!("{} is calling", self.people.face(*first).name);
                    self.alert("call".into(), title, "", window, cx);
                }
            }
            Event::Levels(levels) => {
                for cords in [&self.shelf_cords, &self.talk_cords].into_iter().flatten() {
                    cords.update(cx, |cords, cx| cords.hum(levels, cx));
                }
                return;
            }
            Event::Sharing(on) => self.sharing = *on,
            Event::Screen(id, view) => {
                self.screens.change(*id, view.clone(), cx);
                if self.screens.is_empty() && self.filling {
                    self.fill(false, window, cx);
                }
            }
            Event::Drawn(id) => self.screens.draw(*id, window, cx),
            Event::Problem(text) => self.say(text.clone(), cx),
            _ => {}
        }
        #[cfg(target_os = "android")]
        crate::android::stay_with(&self.people, !self.screens.is_empty());
        cx.notify();
    }

    fn alert(&self, tag: String, title: String, body: &str, window: &Window, cx: &App) {
        if !window.is_window_active() {
            let body: String = body.chars().take(160).collect();
            #[cfg(target_os = "android")]
            crate::android::notify(&tag, &title, &body);
            cx.show_system_notification(SystemNotification {
                tag: tag.into(),
                title: title.into(),
                body: body.into(),
                actions: Vec::new(),
            });
        }
    }

    pub fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.said = Some(text.into());
        self.silence = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(Duration::from_secs(6)).await;
            this.update(cx, |root, cx| {
                root.said = None;
                cx.notify();
            })
            .ok();
        });
        cx.notify();
    }

    pub fn go(&mut self, page: Option<Place>, window: &mut Window, cx: &mut Context<Self>) {
        self.page = page;
        self.sheet = None;
        self.hovered = None;
        let focus = match page {
            Some(place) => {
                self.people.talk(place).unread = 0;
                if cfg!(target_os = "android") { self.focus.clone() } else { self.composer.focus_handle(cx) }
            }
            None => self.focus.clone(),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn meet(&mut self, id: EndpointId, window: &mut Window, cx: &mut Context<Self>) {
        if self.people.is_open(id) {
            self.go(Some(Place::Peer(id)), window, cx);
        } else {
            self.handle.tell(Command::Meet(id));
        }
    }

    pub fn follow(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        match text.parse::<Link>() {
            Ok(link) => {
                self.handle.tell(Command::Follow(link));
                self.link_field.update(cx, |field, cx| field.set_text("", window, cx));
            }
            Err(error) => self.say(error.to_string(), cx),
        }
    }

    pub fn say_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().trim().to_owned();
        let Some(place) = self.page.filter(|_| !text.is_empty()) else { return };
        let there = self.me.is_some_and(|me| self.people.others(place, me).iter().any(|face| face.is_open()));
        self.handle.tell(Command::Say(place, text));
        if there {
            self.composer.update(cx, |field, cx| field.set_text("", window, cx));
        }
    }

    pub fn choose(&mut self, place: Place, folders: bool, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: !folders, directories: folders, multiple: true, prompt: Some("Send".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| match chosen.await {
            Ok(Ok(Some(paths))) => {
                this.update(cx, |root, _| root.handle.tell(Command::Send(place, paths))).ok();
            }
            Ok(Err(error)) => {
                this.update(cx, |root, cx| root.say(format!("Files could not be chosen: {error:#}"), cx)).ok();
            }
            _ => {}
        })
        .detach();
    }

    pub fn call(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        self.muted = false;
        self.go(Some(place), window, cx);
        #[cfg(target_os = "android")]
        if !crate::android::may_record() {
            return self.call_once_asked(place, window, cx);
        }
        self.handle.tell(Command::Call(place));
    }

    #[cfg(target_os = "android")]
    fn call_once_asked(&self, place: Place, window: &Window, cx: &mut Context<Self>) {
        cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                if this.update_in(cx, |_, window, _| window.is_window_active()).unwrap_or(true) {
                    break;
                }
            }
            this.update(cx, |root, _| root.handle.tell(Command::Call(place))).ok();
        })
        .detach();
    }

    pub fn call_controls(&self, place: Place, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (name, label) = if self.muted { ("mic-off", "Unmute") } else { ("mic", "Mute") };
        let mute = icon_button("mute", name, label, cx)
            .aria_toggled(if self.muted { Toggled::True } else { Toggled::False })
            .when(self.muted, |el| el.bg(colors.ink.opacity(0.14)))
            .on_click(cx.listener(|root, _, _, cx| {
                root.muted = !root.muted;
                root.handle.tell(Command::Mute(root.muted));
                cx.notify();
            }));
        let (name, label) =
            if self.sharing { ("monitor-x", "Stop sharing") } else { ("monitor-up", "Share my screen") };
        let sharing = self.sharing;
        let share = icon_button("share", name, label, cx)
            .aria_toggled(if sharing { Toggled::True } else { Toggled::False })
            .when(sharing, |el| el.bg(colors.ink.opacity(0.14)))
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Share(!sharing))));
        let share = (!cfg!(target_os = "android")).then_some(share);
        let end = pressable(div().id("end"), "End the call", cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(RADIUS)
            .bg(colors.thread)
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.7))
            .tooltip(|_, cx| cx.new(|_| Tip("End the call")).into())
            .child(icon("phone-off", 20., colors.on_thread))
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::EndCall(place))));
        div().flex().flex_none().gap(px(6.)).child(mute).children(share).child(end)
    }

    fn call_elsewhere(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.people.on_call.filter(|place| self.page != Some(*place))?;
        let colors = palette(cx);
        let faces = self.me.map_or(Vec::new(), |me| self.people.others(place, me));
        let back = pressable(div().id("back"), "Back to the call", cx)
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(RADIUS)
            .px(px(6.))
            .child(cluster(&faces, 40., cx))
            .child(
                div().font_weight(FontWeight::SEMIBOLD).child(format!("On a call with {}", self.people.title(place))),
            )
            .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)));
        let pill = div()
            .id("elsewhere")
            .occlude()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(8.))
            .rounded(px(18.))
            .bg(colors.paper)
            .shadow_lg()
            .child(back)
            .child(self.call_controls(place, cx));
        let centred = div().absolute().top(px(46.) + edges(window).top).left_0().right_0().flex().justify_center();
        Some(centred.child(arriving("elsewhere-in", pill)))
    }

    pub fn copy_link(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = &self.people.link {
            cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
            self.say("Your link is copied. Send it to someone you trust.", cx);
        }
    }

    fn rail(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let mut places: Vec<_> =
            self.people.faces().iter().filter(|face| face.is_open()).map(|face| Place::Peer(face.id)).collect();
        let talked = self
            .people
            .talks
            .iter()
            .filter(|(_, talk)| talk.entries.iter().any(|entry| !matches!(entry, Entry::Note(_))));
        let mut more: Vec<_> = talked.map(|(place, _)| *place).filter(|place| !places.contains(place)).collect();
        more.sort_by_cached_key(|place| self.people.title(*place).to_lowercase());
        places.extend(more.into_iter().filter(|place| matches!(place, Place::Peer(_))));
        places.extend(self.people.saved.groups.iter().map(|group| Place::Group(group.id)));

        let marker = |on: bool| {
            let to = if on { 26. } else { 0. };
            div().absolute().left(px(0.)).top(px(17.)).w(px(4.)).rounded_r(px(4.)).bg(colors.thread).with_spring(
                "marker",
                SpringAnimation::new(lively()).to(to),
                |el, height: f32| el.h(px(height.max(0.))).mt(px(13. - height / 2.)),
            )
        };
        let home = icon_button("home", "house", "Everyone", cx)
            .on_click(cx.listener(|root, _, window, cx| root.go(None, window, cx)));
        let entries = places.into_iter().enumerate().map(|(ix, place)| {
            let name = self.people.title(place);
            let unread = self.people.talks.get(&place).map_or(0, |talk| talk.unread);
            let faces = self.me.map_or(Vec::new(), |me| self.people.others(place, me));
            let quiet = !faces.iter().any(|face| face.is_open());
            div()
                .id(("rail", ix))
                .relative()
                .flex()
                .justify_center()
                .items_center()
                .w_full()
                .h(px(60.))
                .child(marker(self.page == Some(place)))
                .child(
                    pressable(div().id("open"), name.clone(), cx)
                        .rounded(RADIUS)
                        .p(px(4.))
                        .hover(|s| s.bg(colors.ink.opacity(0.08)))
                        .when(quiet, |el| el.opacity(0.5))
                        .child(cluster(&faces, 44., cx))
                        .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx))),
                )
                .when(unread > 0, |el| {
                    el.child(
                        div()
                            .absolute()
                            .top(px(4.))
                            .right(px(12.))
                            .min_w(px(20.))
                            .h(px(20.))
                            .px(px(5.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded(px(10.))
                            .bg(colors.thread)
                            .text_color(colors.on_thread)
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(unread.min(99).to_string()),
                    )
                })
        });
        let entries: Vec<_> = entries.collect();
        let edges = edges(window);
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .w(RAIL)
            .h_full()
            .pt(px(12.) + edges.top)
            .pb(px(16.) + edges.bottom)
            .bg(colors.sunk.opacity(0.5))
            .child(
                div()
                    .relative()
                    .w_full()
                    .h(px(60.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(marker(self.page.is_none()))
                    .child(home),
            )
            .child(div().id("places").flex_1().w_full().min_h_0().overflow_y_scroll().children(entries))
            .child(
                icon_button("gather", "users", "New group", cx)
                    .on_click(cx.listener(|root, _, window, cx| root.open_gather(window, cx))),
            )
            .child(
                icon_button("settings", "settings", "Settings", cx)
                    .on_click(cx.listener(|root, _, window, cx| root.open_settings(window, cx))),
            )
    }

    fn asks(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mut cards: Vec<AnyElement> = Vec::new();
        if let Some((place, by)) = self.people.ringing() {
            let name = self.people.face(by).name;
            let text = match place {
                Place::Peer(_) => format!("{name} is calling you"),
                Place::Group(_) => format!("{name} is calling everyone in {}", self.people.title(place)),
            };
            cards.push(self.ask(
                ("ask", cards.len()),
                by,
                text,
                ("Answer", "Not now"),
                move |root, yes, window, cx| {
                    root.people.hushed.insert(place);
                    if yes {
                        root.call(place, window, cx);
                    } else {
                        root.handle.tell(Command::EndCall(place));
                    }
                },
                cx,
            ));
        }
        for face in self.people.faces().into_iter().filter(|face| face.standing == Standing::Asking) {
            let id = face.id;
            cards.push(self.ask(
                ("ask", cards.len()),
                id,
                format!("{} wants to connect", face.name),
                ("Let in", "Not now"),
                move |root, yes, _, _| root.handle.tell(Command::Admit(id, yes)),
                cx,
            ));
        }
        for id in self.people.wants.clone() {
            cards.push(self.ask(
                ("ask", cards.len()),
                id,
                format!("{} wants to be friends. Friends connect without asking.", self.people.face(id).name),
                ("Be friends", "Not now"),
                move |root, yes, _, _| {
                    root.people.wants.retain(|wants| *wants != id);
                    if yes {
                        root.handle.tell(Command::Befriend(id));
                    }
                },
                cx,
            ));
        }
        for (group, by) in &self.people.invites {
            let id = group.id;
            let others = group.members.len() - 1;
            let people = if others == 1 { "1 other person".into() } else { format!("{others} others") };
            cards.push(self.ask(
                ("ask", cards.len()),
                *by,
                format!("{} invites you to {}, with {people}", self.people.face(*by).name, group.name),
                ("Join", "Not now"),
                move |root, yes, _, _| {
                    root.people.invites.retain(|(group, _)| group.id != id);
                    root.handle.tell(Command::Join(id, yes));
                },
                cx,
            ));
        }
        let wide = (window.viewport_size().width - px(24.)).min(px(380.));
        div()
            .absolute()
            .top(px(48.) + edges(window).top)
            .right(px(12.))
            .w(wide)
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(cards)
    }

    fn ask(
        &self,
        id: (&'static str, usize),
        from: EndpointId,
        text: String,
        (yes, no): (&'static str, &'static str),
        answer: impl Fn(&mut Self, bool, &mut Window, &mut Context<Self>) + Clone + 'static,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let name = self.people.face(from).name;
        let respond = |yes: bool| {
            let answer = answer.clone();
            cx.listener(move |root, _: &ClickEvent, window, cx| {
                answer(root, yes, window, cx);
                cx.notify();
            })
        };
        let (accept, refuse) = (respond(true), respond(false));
        let card = div()
            .id(id)
            .occlude()
            .flex()
            .items_center()
            .gap(px(16.))
            .w_full()
            .p(px(16.))
            .rounded(px(18.))
            .bg(colors.paper)
            .shadow_lg()
            .child(can(from, &name, 72., cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(12.))
                    .child(div().font_weight(FontWeight::MEDIUM).child(text))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button("yes", yes, Tone::Thread, cx).on_click(accept))
                            .child(button("no", no, Tone::Quiet, cx).on_click(refuse)),
                    ),
            );
        let key = ElementId::Name(format!("card-{from}-{}", id.1).into());
        arriving(key, card).into_any_element()
    }

    fn titlebar(&self, window: &Window, cx: &App) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let control = |label: &'static str, name: &'static str, area: WindowControlArea, act: fn(&mut Window)| {
            let closes = matches!(area, WindowControlArea::Close);
            div()
                .id(label)
                .role(Role::Button)
                .aria_label(label)
                .flex()
                .items_center()
                .justify_center()
                .w(px(46.))
                .h_full()
                .window_control_area(area)
                .hover(move |s| s.bg(if closes { colors.thread } else { colors.ink.opacity(0.1) }))
                .child(icon(name, 15., colors.ink))
                .when(cfg!(not(target_os = "windows")), |el| el.on_click(move |_, window, _| act(window)))
        };
        let grow = if window.is_maximized() { "Restore" } else { "Maximise" };
        let handle = div().id("handle").flex_1().h_full().window_control_area(WindowControlArea::Drag);
        let handle = handle.when(cfg!(not(target_os = "windows")), |el| {
            el.on_mouse_down(MouseButton::Left, |event, window, _| match event.click_count {
                2 => window.titlebar_double_click(),
                _ => window.start_window_move(),
            })
        });
        div()
            .id("titlebar")
            .flex()
            .flex_none()
            .h(TITLEBAR)
            .w_full()
            .bg(colors.sunk.opacity(0.5))
            .child(title("Tincan", 16.).absolute().left(px(16.)).top(px(9.)))
            .child(handle)
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()))
    }
}

pub fn cluster(faces: &[crate::people::Face], height: f32, cx: &App) -> Div {
    let shown = faces.len().min(3);
    let each = if shown > 1 { height * 0.8 } else { height };
    div().flex().items_end().h(px(height)).children(
        faces
            .iter()
            .take(shown)
            .enumerate()
            .map(|(ix, face)| can(face.id, &face.name, each, cx).when(ix > 0, |el| el.ml(px(-each * 0.42)))),
    )
}

impl Focusable for Root {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Root {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = palette(cx);
        let page = match self.page {
            Some(place) => self.talk_page(place, window, cx).into_any_element(),
            None => self.shelf_page(window, cx).into_any_element(),
        };
        let away = self.people.on_call.is_some_and(|place| self.page != Some(place));
        let edges = edges(window);
        let below = px(if away { 112. } else { 50. }) + edges.top;
        let said = self.said.clone().map(|text| {
            let toast = div()
                .px(px(18.))
                .py(px(11.))
                .max_w(px(560.))
                .rounded(px(14.))
                .bg(colors.ink)
                .text_color(colors.ground)
                .font_weight(FontWeight::MEDIUM)
                .shadow_lg()
                .child(text.clone());
            let key = ElementId::Name(format!("said-{text}").into());
            div()
                .absolute()
                .top(below)
                .left_0()
                .right_0()
                .px(px(12.))
                .flex()
                .justify_center()
                .child(arriving(key, toast))
        });
        let sheet = self.sheet_layer(window, cx);
        div()
            .id("root")
            .key_context("Tincan")
            .track_focus(&self.focus)
            .on_action(cx.listener(|root, _: &Close, window, cx| {
                if cfg!(target_os = "android") && !root.focus.is_focused(window) {
                    window.focus(&root.focus, cx);
                } else if root.filling {
                    root.fill(false, window, cx);
                } else if root.sheet.take().is_none() {
                    match root.page {
                        Some(_) => root.go(None, window, cx),
                        None => cx.propagate(),
                    }
                }
                cx.notify();
            }))
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .pl(edges.left)
            .pr(edges.right)
            .bg(colors.ground)
            .text_color(colors.ink)
            .font_family("Instrument Sans")
            .text_size(px(15.))
            .line_height(px(21.))
            .when(has_titlebar(window), |el| el.child(self.titlebar(window, cx)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.rail(window, cx))
                    .child(div().relative().flex_1().min_w_0().h_full().child(page)),
            )
            .children(said)
            .children(self.call_elsewhere(window, cx))
            .child(self.asks(window, cx))
            .children(sheet)
            .children(self.filled(window, cx))
    }
}
