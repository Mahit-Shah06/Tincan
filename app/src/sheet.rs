use crate::app::Root;
use crate::can::can;
use crate::input::TextField;
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use std::collections::HashSet;
use tincan_core::{Command, EndpointId, MOST_MEMBERS};

actions!(tincan, [Close]);

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([KeyBinding::new("escape", Close, Some("Tincan"))]);
}

pub enum Sheet {
    Settings { name: Entity<TextField> },
    Gather { name: Entity<TextField>, picked: HashSet<EndpointId> },
    Add(u64),
}

impl Root {
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.people.saved.name.clone();
        let name = cx.new(|cx| {
            let mut field = TextField::new("Your name", cx);
            field.set_text(mine, window, cx);
            field
        });
        self.sheet = Some(Sheet::Settings { name });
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
            Sheet::Settings { name } => ("Settings", self.settings(name.clone(), cx)),
            Sheet::Gather { name, picked } => ("New group", self.gather(name.clone(), picked, cx)),
            Sheet::Add(group) => ("Add someone", self.add(*group, cx)),
        };
        let close = |root: &mut Self, cx: &mut Context<Self>| {
            root.sheet = None;
            cx.notify();
        };
        let sheet = div()
            .id("sheet")
            .occlude()
            .w(px(460.))
            .max_w_full()
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(20.))
            .p(px(26.))
            .rounded(px(24.))
            .bg(colors.paper)
            .shadow_lg()
            .child(div().flex().items_center().justify_between().child(title(heading, 28.)).child(
                icon_button("close", "x", "Close", cx).on_click(cx.listener(move |root, _, _, cx| close(root, cx))),
            ))
            .child(content);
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
            .bg(colors.sunk.opacity(0.7))
            .on_click(cx.listener(move |root, _, _, cx| close(root, cx)))
            .child(div().id("sheet-stop").on_click(|_, _, cx| cx.stop_propagation()).child(arriving(heading, sheet)));
        Some(scrim)
    }

    fn settings(&self, name: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let saved = &self.people.saved;
        let on = saved.introductions;
        let part = |heading: &'static str, about: String| {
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
        let knob = div().size(px(22.)).rounded(px(11.)).bg(colors.on_thread).with_spring(
            "knob",
            SpringAnimation::new(lively()).to(if on { 20. } else { 0. }),
            |el, x: f32| el.ml(px(x.max(0.))),
        );
        let switch = pressable(div().id("introductions"), "Introductions", cx)
            .role(Role::Switch)
            .aria_toggled(if on { Toggled::True } else { Toggled::False })
            .flex_none()
            .w(px(50.))
            .h(px(30.))
            .p(px(2.))
            .rounded(px(15.))
            .bg(if on { colors.thread } else { colors.ink.opacity(0.3) })
            .child(knob)
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Introductions(!on))));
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
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(
                div().flex().flex_col().gap(px(8.)).child(div().font_weight(FontWeight::SEMIBOLD).child("Your name")).child(
                    div().flex().gap(px(8.)).child(well(name, cx).flex_1().min_w_0()).child(rename.h(px(44.))),
                ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .child(part("Files are saved in", saved.downloads.display().to_string()))
                    .when(!cfg!(target_os = "android"), |el| el.child(folder)),
            )
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap(px(16.))
                    .child(part(
                        "Introductions",
                        "Helps two people on different networks find each other, when both switch it on. Public servers run by n0 then see your IP address and who you look for. Files and messages still go directly, or not at all.".into(),
                    ))
                    .child(switch),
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
                root.sheet = None;
                cx.notify();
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
                    root.sheet = None;
                    cx.notify();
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
            .child(can(id, &name, 58., cx))
            .child(div().max_w_full().truncate().text_size(px(13.)).child(name))
    }
}
