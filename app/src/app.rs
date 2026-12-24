use crate::cord::Cords;
use crate::input::{FieldEvent, TextField};
use crate::linen::{Places, patch, seam};
use crate::people::People;
use crate::screen::Screens;
use crate::sheet::{Close, Purpose, Sheet};
use crate::theme::{follow_system, palette};
use crate::ui::*;
use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{prelude::*, *};
use std::time::Duration;
use tincan_core::{Account, Command, EndpointId, Event, Flow, Handle, Link, Place, Reach, Standing, What};

pub struct Root {
    pub handle: Handle,
    pub people: People,
    pub me: Option<EndpointId>,
    pub page: Option<Place>,
    pub places: Places,
    pub cords: Option<Entity<Cords>>,
    pub composer: Entity<TextField>,
    pub find_field: Entity<TextField>,
    pub sheet: Option<Sheet>,
    pub hovered: Option<EndpointId>,
    pub focus: FocusHandle,
    pub muted: bool,
    pub sharing: Option<What>,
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
        let find_field = cx.new(|cx| TextField::new("Username or link", cx));
        let watching = vec![
            cx.subscribe_in(&composer, window, |root: &mut Self, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    root.say_it(window, cx);
                }
            }),
            cx.subscribe_in(&find_field, window, |root: &mut Self, field, event, window, cx| {
                let text = field.read(cx).text().to_owned();
                if matches!(event, FieldEvent::Submitted) || text.trim().parse::<Link>().is_ok() {
                    root.find(&text, window, cx);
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
            places: Places::default(),
            cords: None,
            composer,
            find_field,
            sheet: None,
            hovered: None,
            focus,
            muted: false,
            sharing: None,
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
            Event::Ready(me, saved) => {
                if !saved.greeted {
                    self.open_account(Purpose::Enter(Account::New), window, cx);
                }
                self.me = Some(*me);
                self.cords = Some(cx.new(|_| Cords::new(*me, self.places.clone())));
            }
            Event::Person { id, name, standing: Standing::Open } => {
                let called = self.page.is_none() && !self.people.saved.knows(*id);
                if called {
                    self.go(Some(Place::Peer(*id)), window, cx);
                }
                if self.people.is_new(*id) {
                    let note = "This is your first time together. Press the shield to check that it is really them.";
                    self.people.note(Place::Peer(*id), note);
                }
                self.say(format!("Connected to {name}"), cx);
            }
            Event::Person { name, standing: Standing::Away(Some(why)), .. } => {
                let hint = match self.people.saved.online {
                    true => "",
                    false => " If you are on different networks, both of you need to be online. See the settings.",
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
                if let Some(cords) = &self.cords {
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
                self.sharing = self.sharing.filter(|_| self.people.on_call.is_some());
                if let Some(first) =
                    people.first().filter(|_| self.people.ringing().is_some_and(|(at, _)| at == *place))
                {
                    let title = format!("{} is calling", self.people.face(*first).name);
                    self.alert("call".into(), title, "", window, cx);
                }
            }
            Event::Levels(levels) => {
                if let Some(cords) = &self.cords {
                    cords.update(cx, |cords, cx| cords.hum(levels, cx));
                }
                return;
            }
            Event::Refused(why) => self.account_refused(why.clone(), cx),
            Event::Renewed => {
                self.account_settled(cx);
                self.say("Your password is changed. Your other devices are logged out.", cx);
            }
            Event::Saved(saved) if saved.greeted => self.logged_in(cx),
            Event::Sought { name, exists: true } if self.people.saved.username.as_ref() == Some(name) => {
                self.say("Your other devices are asked now.", cx);
            }
            Event::Sought { name, exists: true } => self.say(format!("If @{name} is here, they are asked now."), cx),
            Event::Sought { name, .. } => self.say(format!("Nobody is called @{name}."), cx),
            Event::Sources(sources) => self.sources_found(sources, cx),
            Event::Sharing(what) => self.sharing = *what,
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
        self.close_sheet(cx);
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
        let open = self.people.is_open(id);
        if open || self.people.has_talked(Place::Peer(id)) {
            self.go(Some(Place::Peer(id)), window, cx);
        }
        if !open {
            self.handle.tell(Command::Meet(id));
        }
    }

    pub fn find(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let text = text.trim();
        if text.is_empty() {
            return;
        }
        if text.starts_with("tincan:") {
            match text.parse::<Link>() {
                Ok(link) => self.handle.tell(Command::Follow(link)),
                Err(error) => return self.say(error.to_string(), cx),
            }
        } else {
            self.handle.tell(Command::Find(text.trim_start_matches('@').to_lowercase()));
            if self.people.online != Reach::Online {
                return;
            }
        }
        self.find_field.update(cx, |field, cx| field.set_text("", window, cx));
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
        let sharing = self.sharing.is_some();
        let label = if sharing { "Change what you share" } else { "Share a screen or a window" };
        let share = icon_button("share", "monitor-up", label, cx)
            .when(sharing, |el| el.bg(colors.ink.opacity(0.14)))
            .on_click(cx.listener(|root, _, _, cx| root.open_share(cx)));
        let stop = icon_button("stop-sharing", "monitor-x", "Stop sharing", cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Share(None))));
        let share = (!cfg!(target_os = "android")).then_some(share);
        let stop = sharing.then_some(stop);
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
        div().flex().flex_none().gap(px(6.)).child(mute).children(share).children(stop).child(end)
    }

    fn call_elsewhere(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.people.on_call.filter(|place| self.page != Some(*place))?;
        let faces = self.me.map_or(Vec::new(), |me| self.people.others(place, me));
        let back = pressable(div().id("back"), "Back to the call", cx)
            .flex()
            .items_center()
            .gap(px(12.))
            .rounded(RADIUS)
            .px(px(6.))
            .child(cluster(&faces, 40.))
            .child(
                div().font_weight(FontWeight::SEMIBOLD).child(format!("On a call with {}", self.people.title(place))),
            )
            .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)));
        let pill = felt(18., cx)
            .id("elsewhere")
            .occlude()
            .flex()
            .items_center()
            .gap(px(14.))
            .p(px(10.))
            .child(back)
            .child(self.call_controls(place, cx));
        let centred = div().absolute().top(px(46.) + edges(window).top).left_0().right_0().flex().justify_center();
        Some(centred.child(arriving("elsewhere-in", pill)))
    }

    pub fn copy_username(&mut self, cx: &mut Context<Self>) {
        if let Some(username) = &self.people.saved.username {
            cx.write_to_clipboard(ClipboardItem::new_string(format!("@{username}")));
            self.say("Your username is copied.", cx);
        }
    }

    pub fn copy_link(&mut self, cx: &mut Context<Self>) {
        if let Some(link) = &self.people.link {
            cx.write_to_clipboard(ClipboardItem::new_string(link.to_string()));
            self.say("Your link is copied. Send it to someone you trust.", cx);
        }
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
            let who = match face.handle() {
                Some(handle) if face.name != handle[1..] => format!("{} ({handle})", face.name),
                Some(handle) => handle,
                None => face.name.clone(),
            };
            let text = match face.changed {
                true => {
                    format!("{who} wants to connect, but from a device that is new to you. Ask them about it first.")
                }
                false => format!("{who} wants to connect"),
            };
            cards.push(self.ask(
                ("ask", cards.len()),
                id,
                text,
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
        let respond = |yes: bool| {
            let answer = answer.clone();
            cx.listener(move |root, _: &ClickEvent, window, cx| {
                answer(root, yes, window, cx);
                cx.notify();
            })
        };
        let (accept, refuse) = (respond(true), respond(false));
        let card = felt(18., cx)
            .id(id)
            .occlude()
            .flex()
            .items_center()
            .gap(px(16.))
            .w_full()
            .p(px(18.))
            .child(patch(from, 72.))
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
                .hover(move |s| s.bg(if closes { colors.thread } else { colors.on_tin.opacity(0.14) }))
                .child(icon(name, 15., colors.on_tin))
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
            .child(title("Tincan", 17.).absolute().left(px(18.)).top(px(9.)).text_color(colors.on_tin))
            .child(handle)
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()))
    }
}

pub fn cluster(faces: &[crate::people::Face], side: f32) -> Div {
    let shown = faces.len().min(3);
    let each = if shown > 1 { side * 0.72 } else { side };
    div().flex().items_center().h(px(side)).children(
        faces
            .iter()
            .take(shown)
            .enumerate()
            .map(|(ix, face)| patch(face.id, each).when(ix > 0, |el| el.ml(px(-each * 0.45)))),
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
                .relative()
                .px(px(22.))
                .py(px(14.))
                .max_w(px(560.))
                .rounded(px(12.))
                .bg(colors.thread)
                .text_color(colors.on_thread)
                .font_weight(FontWeight::MEDIUM)
                .shadow_lg()
                .child(seam(8., colors.on_thread.opacity(0.6)))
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
                } else if root.sheet.is_some() {
                    root.close_sheet(cx);
                } else {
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
            .bg(colors.tin)
            .text_color(colors.ink)
            .font_family("Instrument Sans")
            .text_size(px(15.))
            .line_height(px(21.))
            .when(has_titlebar(window), |el| el.child(self.titlebar(window, cx)))
            .child(div().relative().flex_1().min_h_0().w_full().when(!compact(window), |el| el.px(px(12.))).child(page))
            .children(said)
            .children(self.call_elsewhere(window, cx))
            .child(self.asks(window, cx))
            .children(sheet)
            .children(self.filled(window, cx))
    }
}
