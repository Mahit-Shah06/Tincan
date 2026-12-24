use crate::app::Root;
use crate::input::{FieldEvent, TextField};
use crate::linen::{patch, sampler};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashSet, sync::Arc};
use tincan_core::{Account, Command, EndpointId, MOST_MEMBERS, Safety, Source, What, safety};

actions!(tincan, [Close]);

const ONLINE: &str = "A small server keeps your username, never your password, and passes on who wants to connect. Relays run by n0 help the two devices find a way to each other, and see their IP addresses. Files, messages and calls go straight between you, never through either.";

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Close, Some("Tincan"))]);
}

pub enum Sheet {
    Account(LogIn),
    Settings(Entity<TextField>),
    Share(Option<Vec<Shown>>),
    Check(EndpointId, Safety),
    Gather { name: Entity<TextField>, picked: HashSet<EndpointId> },
    Add(u64),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Purpose {
    Enter(Account),
    Renew,
}

pub struct LogIn {
    purpose: Purpose,
    username: Entity<TextField>,
    password: Entity<TextField>,
    trouble: Option<SharedString>,
    _submit: [Subscription; 2],
}

pub struct Shown {
    what: What,
    name: SharedString,
    image: Option<Arc<RenderImage>>,
}

impl Root {
    pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
        if let Some(Sheet::Share(Some(shown))) = self.sheet.take() {
            shown.into_iter().filter_map(|shown| shown.image).for_each(|image| cx.drop_image(image, None));
        }
        cx.notify();
    }

    pub fn open_account(&mut self, purpose: Purpose, window: &mut Window, cx: &mut Context<Self>) {
        let username = cx.new(|cx| TextField::new("Username", cx));
        let password = cx.new(|cx| TextField::secret("Password", cx));
        let next = cx.subscribe_in(&username, window, |root: &mut Self, _, event, window, cx| {
            if let (FieldEvent::Submitted, Some(Sheet::Account(login))) = (event, &root.sheet) {
                window.focus(&login.password.focus_handle(cx), cx);
            }
        });
        let submit = cx.subscribe(&password, |root: &mut Self, _, event, cx| {
            if matches!(event, FieldEvent::Submitted) {
                root.enter(cx);
            }
        });
        if !cfg!(target_os = "android") {
            let first = if purpose == Purpose::Renew { &password } else { &username };
            window.focus(&first.focus_handle(cx), cx);
        }
        self.sheet =
            Some(Sheet::Account(LogIn { purpose, username, password, trouble: None, _submit: [next, submit] }));
        cx.notify();
    }

    fn enter(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Account(login)) = &mut self.sheet else { return };
        let password = login.password.read(cx).text().to_owned();
        let command = match login.purpose {
            Purpose::Renew => Command::Password(password),
            Purpose::Enter(account) => {
                let name = login.username.read(cx).text().trim().trim_start_matches('@').to_lowercase();
                Command::Enter { account, name, password }
            }
        };
        login.trouble = Some("One moment".into());
        self.handle.tell(command);
        cx.notify();
    }

    pub fn account_refused(&mut self, why: String, cx: &mut Context<Self>) {
        match &mut self.sheet {
            Some(Sheet::Account(login)) => login.trouble = Some(why.into()),
            _ => self.say(why, cx),
        }
    }

    pub fn account_settled(&mut self, cx: &mut Context<Self>) {
        if let Some(Sheet::Account(_)) = self.sheet {
            self.close_sheet(cx);
        }
    }

    pub fn logged_in(&mut self, cx: &mut Context<Self>) {
        if let Some(Sheet::Account(LogIn { purpose: Purpose::Enter(_), .. })) = self.sheet
            && self.people.saved.username.is_some()
        {
            self.account_settled(cx);
        }
    }

    pub fn open_share(&mut self, cx: &mut Context<Self>) {
        self.sheet = Some(Sheet::Share(None));
        self.handle.tell(Command::Sources);
        cx.notify();
    }

    pub fn sources_found(&mut self, sources: &[Source], cx: &mut Context<Self>) {
        let Some(Sheet::Share(shown @ None)) = &mut self.sheet else { return };
        let found = sources.iter().map(|source| {
            let picture = source.picture.as_ref();
            let picture = picture.and_then(|small| RgbaImage::from_raw(small.width, small.height, small.bgra.clone()));
            let image = picture.map(|picture| Arc::new(RenderImage::new(vec![Frame::new(picture)])));
            Shown { what: source.what, name: source.name.clone().into(), image }
        });
        *shown = Some(found.collect());
        cx.notify();
    }

    pub fn open_check(&mut self, id: EndpointId, cx: &mut Context<Self>) {
        if let Some(me) = self.me {
            self.sheet = Some(Sheet::Check(id, safety(me, id)));
            cx.notify();
        }
    }

    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.people.saved.name.clone();
        let name = cx.new(|cx| {
            let mut field = TextField::new("Your name", cx);
            field.set_text(mine, window, cx);
            field
        });
        self.sheet = Some(Sheet::Settings(name));
        cx.notify();
    }

    pub fn open_gather(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let name = cx.new(|cx| TextField::new("Name of the group", cx));
        window.focus(&name.focus_handle(cx), cx);
        self.sheet = Some(Sheet::Gather { name, picked: HashSet::new() });
        cx.notify();
    }

    pub fn open_add(&mut self, group: u64, cx: &mut Context<Self>) {
        self.sheet = Some(Sheet::Add(group));
        cx.notify();
    }

    pub fn sheet_layer(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let colors = palette(cx);
        let (heading, content) = match self.sheet.as_ref()? {
            Sheet::Account(login) => {
                let heading = match login.purpose {
                    Purpose::Enter(Account::New) => "Make an account",
                    Purpose::Enter(Account::Mine) => "Log in",
                    Purpose::Renew => "New password",
                };
                (heading, self.account(login, window, cx))
            }
            Sheet::Settings(name) => ("Settings", self.settings(name.clone(), cx)),
            Sheet::Share(shown) => ("What to share", self.share_choices(shown.as_deref(), cx)),
            Sheet::Check(id, safety) => ("Is it them?", self.check(*id, *safety, cx)),
            Sheet::Gather { name, picked } => ("New group", self.gather(name.clone(), picked, cx)),
            Sheet::Add(group) => ("Add someone", self.add(*group, cx)),
        };
        let sheet = felt(20., cx).w(px(500.)).max_w_full().max_h_full().flex().flex_col().p(px(6.)).child(
            div()
                .id("sheet")
                .occlude()
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(20.))
                .p(px(22.))
                .child(div().flex().items_center().justify_between().child(crate::ui::heading(heading, cx)).child(
                    icon_button("close", "x", "Close", cx).on_click(cx.listener(|root, _, _, cx| root.close_sheet(cx))),
                ))
                .child(content),
        );
        let edges = edges(window);
        let scrim = div()
            .id("scrim")
            .occlude()
            .absolute()
            .inset_0()
            .p(px(20.))
            .pt(px(20.) + edges.top)
            .pb(px(20.) + edges.bottom)
            .flex()
            .items_center()
            .justify_center()
            .bg(colors.tin.opacity(0.72))
            .on_click(cx.listener(|root, _, _, cx| root.close_sheet(cx)))
            .child(
                div()
                    .id("sheet-stop")
                    .max_w_full()
                    .max_h_full()
                    .flex()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(arriving(heading, sheet)),
            );
        Some(scrim)
    }

    fn account(&self, login: &LogIn, window: &Window, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let (about, act, other) = match login.purpose {
            Purpose::Enter(Account::New) => (
                "Pick a username that stays yours, so people can find you from anywhere. The password is for your other devices: at least 10 characters. Nobody can send you a new one, so keep it somewhere safe.",
                "Make it",
                Some(("I have an account", Account::Mine)),
            ),
            Purpose::Enter(Account::Mine) => (
                "Use the username and password you already have. People who look for you are then heard on all your devices.",
                "Log in",
                Some(("I am new here", Account::New)),
            ),
            Purpose::Renew => {
                ("At least 10 characters. Your other devices are logged out and need the new one.", "Change it", None)
            }
        };
        let act = button("enter", act, Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.enter(cx)));
        let other = other.map(|(label, account)| {
            button("other", label, Tone::Quiet, cx).on_click(cx.listener(move |root, _, _, cx| {
                if let Some(Sheet::Account(login)) = &mut root.sheet {
                    login.purpose = Purpose::Enter(account);
                    login.trouble = None;
                }
                cx.notify();
            }))
        });
        let stay = (!self.people.saved.greeted).then(|| {
            button("stay", "Only use this network", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| {
                root.handle.tell(Command::Online(false));
                root.close_sheet(cx);
            }))
        });
        let enters = login.purpose != Purpose::Renew;
        let typing = window.viewport_size().height - edges(window).top - edges(window).bottom < px(620.);
        let mine = self.me.filter(|_| !typing);
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .children(mine.map(|me| div().flex().justify_center().child(patch(me, 112.))))
            .child(about)
            .when(enters, |el| el.child(well(login.username.clone(), cx)))
            .child(well(login.password.clone(), cx))
            .children(login.trouble.clone().map(|text| div().font_weight(FontWeight::MEDIUM).child(text)))
            .child(div().flex().flex_wrap().gap(px(8.)).child(act).children(other).children(stay))
            .when(enters, |el| {
                el.child(div().text_color(colors.soft).text_size(px(14.)).line_height(px(20.)).child(ONLINE))
            })
    }

    fn share_choices(&self, shown: Option<&[Shown]>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let Some(shown) = shown else { return div().text_color(colors.soft).child("Looking at your windows") };
        if shown.is_empty() {
            return div().text_color(colors.soft).child("There is no screen or window that can be shared.");
        }
        let choices = shown.iter().enumerate().map(|(ix, choice)| {
            let what = choice.what;
            let on = self.sharing == Some(what);
            let picture = div().w_full().h(px(118.)).rounded(px(8.)).overflow_hidden().bg(colors.sunk);
            let picture = match &choice.image {
                Some(image) => {
                    picture.child(img(ImageSource::Render(image.clone())).size_full().object_fit(ObjectFit::Contain))
                }
                None => picture.flex().items_center().justify_center().child(icon("monitor-up", 28., colors.soft)),
            };
            pressable(div().id(("source", ix)), choice.name.clone(), cx)
                .flex()
                .flex_col()
                .gap(px(8.))
                .w(px(206.))
                .p(px(8.))
                .rounded(RADIUS)
                .when(on, |el| el.border_color(colors.thread))
                .hover(|s| s.bg(colors.ink.opacity(0.1)))
                .child(picture)
                .child(
                    div()
                        .w_full()
                        .truncate()
                        .text_size(px(14.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(choice.name.clone()),
                )
                .on_click(cx.listener(move |root, _, _, cx| {
                    root.handle.tell(Command::Share(Some(what)));
                    root.close_sheet(cx);
                }))
        });
        let choices: Vec<_> = choices.collect();
        div().flex().flex_wrap().gap(px(8.)).children(choices)
    }

    fn check(&self, id: EndpointId, safety: Safety, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let name = self.people.face(id).name;
        let numbers = safety.numbers().map(|part| div().w(px(66.)).child(part));
        let about = format!(
            "{name} sees this same pattern and number under the same button. Compare them while you see or hear each other. If anything differs, someone is between you: disconnect."
        );
        div()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(20.))
            .child(sampler(safety, 208., cx))
            .child(
                div()
                    .flex()
                    .flex_wrap()
                    .justify_center()
                    .w(px(230.))
                    .gap_y(px(6.))
                    .text_size(px(20.))
                    .line_height(px(26.))
                    .font_family("Gabarito")
                    .font_weight(FontWeight::SEMIBOLD)
                    .children(numbers),
            )
            .child(div().w_full().text_color(colors.soft).child(about))
    }

    fn settings(&self, name: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let saved = &self.people.saved;
        let part = |heading: SharedString, about: String| {
            div()
                .flex_1()
                .min_w_0()
                .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                .child(div().text_color(colors.soft).text_size(px(14.)).line_height(px(20.)).child(about))
        };
        let field = name.clone();
        let rename = button("rename", "Save", Tone::Quiet, cx).on_click(cx.listener(move |root, _, _, cx| {
            let name = field.read(cx).text().trim().to_owned();
            if !name.is_empty() && name != root.people.saved.name {
                root.handle.tell(Command::Rename(name));
                root.say("Your name is changed. Tincan connects to everyone again.", cx);
            }
        }));
        let switch = |id: &'static str, label: &'static str, on: bool, command: fn(bool) -> Command| {
            let knob = div().size(px(22.)).rounded(px(8.)).bg(colors.on_thread).with_spring(
                "knob",
                SpringAnimation::new(lively()).to(if on { 20. } else { 0. }),
                |el, x: f32| el.ml(px(x.max(0.))),
            );
            pressable(div().id(id), label, cx)
                .role(Role::Switch)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .flex_none()
                .w(px(50.))
                .h(px(30.))
                .p(px(2.))
                .rounded(px(12.))
                .bg(if on { colors.thread } else { colors.ink.opacity(0.3) })
                .child(knob)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(command(!on))))
        };
        let online = switch("online", "Reach people anywhere", saved.online, Command::Online);
        let hidden = switch("hidden", "Hide on this network", saved.hidden, Command::Hide);
        let folder = button("folder", "Change", Tone::Quiet, cx).on_click(cx.listener(|_, _, _, cx| {
            let options = PathPromptOptions { files: false, directories: true, multiple: false, prompt: None };
            let chosen = cx.prompt_for_paths(options);
            cx.spawn(async move |this, cx| {
                if let Ok(Ok(Some(paths))) = chosen.await
                    && let Some(path) = paths.into_iter().next()
                {
                    this.update(cx, |root, _| root.handle.tell(Command::Downloads(path))).ok();
                }
            })
            .detach();
        }));
        let account = match &saved.username {
            Some(username) => {
                let renew = button("renew", "New password", Tone::Quiet, cx)
                    .on_click(cx.listener(|root, _, window, cx| root.open_account(Purpose::Renew, window, cx)));
                let leave = button("log-out", "Log out", Tone::Quiet, cx)
                    .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::LogOut)));
                let about = "Your username. Log in with it on your other devices.".into();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(part(format!("@{username}").into(), about))
                    .child(div().flex().flex_wrap().gap(px(8.)).child(renew).child(leave))
            }
            None => {
                let enter =
                    button("log-in", "Log in", Tone::Thread, cx).on_click(cx.listener(|root, _, window, cx| {
                        root.open_account(Purpose::Enter(Account::Mine), window, cx);
                    }));
                let about = "With an account, people find you by your username from anywhere.".into();
                div().flex().items_center().gap(px(16.)).child(part("You are not logged in".into(), about)).child(enter)
            }
        };
        let link = button("link", "Copy", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.copy_link(cx)));
        let row = |heading: &'static str, field: Entity<TextField>, save: Stateful<Div>, cx: &App| {
            div()
                .flex()
                .flex_col()
                .gap(px(8.))
                .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
                .child(div().flex().gap(px(8.)).child(well(field, cx).flex_1().min_w_0()).child(save))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(row("Your name", name, rename, cx))
            .child(account)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(part("Files are saved in".into(), saved.downloads.display().to_string()))
                    .when(!cfg!(target_os = "android"), |el| el.child(folder)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(part("Reach people anywhere".into(), ONLINE.into()))
                    .child(online),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(part(
                        "Hide on this network".into(),
                        "Nobody on the same network sees you by themselves. You still see them.".into(),
                    ))
                    .child(hidden),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(part(
                        "Your link".into(),
                        "Connects without a username. It holds your IP address, so give it only to people you trust."
                            .into(),
                    ))
                    .child(link),
            )
    }

    fn gather(&self, name: Entity<TextField>, picked: &HashSet<EndpointId>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choices: Vec<_> = self.people.faces().into_iter().filter(|face| face.friend || face.is_open()).collect();
        let nobody = choices.is_empty();
        let choices = choices.into_iter().map(|face| {
            let id = face.id;
            let on = picked.contains(&id);
            self.choice(id, face.name, on, cx).on_click(cx.listener(move |root, _, _, cx| {
                if let Some(Sheet::Gather { picked, .. }) = &mut root.sheet
                    && !picked.remove(&id)
                    && picked.len() < MOST_MEMBERS - 1
                {
                    picked.insert(id);
                }
                cx.notify();
            }))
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
            .child(div().flex().flex_wrap().gap(px(8.)).children(choices))
            .child(make)
    }

    fn add(&self, group: u64, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choices = self.people.faces().into_iter().filter(|face| {
            (face.friend || face.is_open()) && self.people.saved.group(group).is_some_and(|group| !group.has(face.id))
        });
        let choices: Vec<_> = choices
            .map(|face| {
                let id = face.id;
                self.choice(id, face.name, false, cx).on_click(cx.listener(move |root, _, _, cx| {
                    root.handle.tell(Command::Add(group, id));
                    root.close_sheet(cx);
                }))
            })
            .collect();
        match choices.is_empty() {
            true => div().text_color(colors.soft).child("Everyone you know is already in this group."),
            false => div().flex().flex_wrap().gap(px(8.)).children(choices),
        }
    }

    fn choice(&self, id: EndpointId, name: String, on: bool, cx: &App) -> Stateful<Div> {
        let colors = palette(cx);
        pressable(div().id(ElementId::Name(format!("choice-{id}").into())), name.clone(), cx)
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
            .child(patch(id, 62.))
            .child(div().max_w_full().truncate().text_size(px(13.)).child(name))
    }
}
