use crate::app::{Root, cluster};
use crate::clock;
use crate::input::{FieldEvent, TextField};
use crate::linen::{patch, seam};
use crate::people::{Entry, Face, People, What};
use crate::sheet::Close;
use crate::theme::{night, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use tincan_core::{Command, Cue, EndpointId, Place};

const SHOWN: usize = 40;
const CHOICES: usize = 5;

pub struct Over {
    root: Entity<Root>,
    field: Entity<TextField>,
    scroll: ScrollHandle,
    said: usize,
    pointed: Option<&'static str>,
    _watching: Vec<Subscription>,
}

impl Over {
    pub fn options() -> WindowOptions {
        let bounds = Bounds::new(point(px(16.), px(16.)), size(px(380.), px(470.)));
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            kind: WindowKind::PopUp,
            is_resizable: false,
            is_minimizable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        }
    }

    pub fn new(root: Entity<Root>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let field = cx.new(|cx| TextField::new("Write something", cx));
        window.focus(&field.focus_handle(cx), cx);
        let watching = vec![
            cx.observe(&root, |over, _, cx| {
                over.follow(cx);
                cx.notify();
            }),
            cx.subscribe_in(&field, window, |over: &mut Self, _, event, window, cx| {
                if matches!(event, FieldEvent::Submitted) {
                    over.say_it(window, cx);
                }
            }),
        ];
        let mut over = Self { root, field, scroll: ScrollHandle::new(), said: 0, pointed: None, _watching: watching };
        over.follow(cx);
        over
    }

    fn follow(&mut self, cx: &App) {
        let root = self.root.read(cx);
        let talk = root.pc.chatting.and_then(|place| root.people.talks.get(&place));
        let said = talk.map_or(0, |talk| talk.entries.len());
        if std::mem::replace(&mut self.said, said) != said {
            self.scroll.scroll_to_bottom();
        }
    }

    fn say_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.field.read(cx).text().trim().to_owned();
        let root = self.root.read(cx);
        let place = root.pc.chatting.filter(|place| !text.is_empty() && root.can_write(*place));
        let Some(place) = place else { return };
        root.handle.tell(Command::Say(place, text));
        root.handle.tell(Command::Chime(Cue::Sent));
        self.field.update(cx, |field, cx| field.set_text("", window, cx));
        self.scroll.scroll_to_bottom();
    }

    fn choice(&self, choice: Choice, open: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ink = night().ink;
        let Choice { place, name, unread, figure } = choice;
        let id = match place {
            Place::Peer(id) => format!("to-{id}"),
            Place::Group(id) => format!("to-{id}"),
        };
        pressable(div().id(ElementId::Name(id.into())), name, cx)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(42.))
            .rounded(px(12.))
            .when(open, |el| el.bg(ink.opacity(0.2)))
            .hover(move |s| s.bg(ink.opacity(0.14)))
            .child(figure)
            .when(unread > 0, |el| el.child(badge(unread, cx).absolute().top(px(-4.)).right(px(-6.))))
            .on_click(cx.listener(move |over, _, window, cx| {
                over.root.update(cx, |root, cx| root.chat_with(place, cx));
                window.focus(&over.field.focus_handle(cx), cx);
            }))
    }

    fn talking(&self, place: Place, cx: &mut Context<Self>) -> Option<Div> {
        let night = night();
        let root = self.root.read(cx);
        let people = &root.people;
        let about = |text: String| div().flex_1().min_w_0().truncate().font_weight(FontWeight::MEDIUM).child(text);
        let row = div().flex().flex_none().items_center().gap(px(6.)).min_h(px(40.)).px(px(16.)).pb(px(8.));
        if let Some((at, by)) = people.ringing() {
            let about = about(format!("{} is calling", people.face(by).name));
            let label = if people.on_call.is_some() { "Switch calls" } else { "Answer" };
            let answer = pill("answer", label, night.thread, night.on_thread, cx).on_click(press(
                move |root, cx| {
                    root.people.hushed.insert(at);
                    root.chat_with(at, cx);
                    if root.may_call(at, cx) {
                        root.handle.tell(Command::Call(at));
                    }
                },
                cx,
            ));
            let refuse = pill("refuse", "Not now", night.ink.opacity(0.14), night.ink, cx).on_click(press(
                move |root, _| {
                    root.people.hushed.insert(at);
                    root.handle.tell(Command::EndCall(at));
                },
                cx,
            ));
            return Some(row.child(about).child(answer).child(refuse));
        }
        if let Some(at) = people.on_call {
            let lasts = people.answered.map_or("Waiting for an answer".into(), |since| clock::lasted(since.elapsed()));
            let lasts = if at == place { lasts } else { format!("{}, {lasts}", people.title(at)) };
            let (muted, deaf, sharing) = (root.muted, root.deaf, root.sharing.is_some());
            let (mic, mute) = if muted { ("mic-off", "Unmute") } else { ("mic", "Mute") };
            let (ears, deafen) =
                if deaf { ("headphone-off", "Hear them again") } else { ("headphones", "Hear nobody") };
            let (screen, share) =
                if sharing { ("monitor-x", "Stop sharing") } else { ("monitor-up", "Share this game") };
            let about = about(match self.pointed {
                Some("mute") => mute.into(),
                Some("deafen") => deafen.into(),
                Some("share") => share.into(),
                Some("end") => "Hang up".into(),
                _ => lasts,
            });
            let toggles = |on| if on { Toggled::True } else { Toggled::False };
            return Some(
                row.child(about)
                    .child(
                        control("mute", mic, mute, muted, cx)
                            .aria_toggled(toggles(muted))
                            .on_click(press(|root, cx| root.toggle_mute(cx), cx)),
                    )
                    .child(
                        control("deafen", ears, deafen, deaf, cx)
                            .aria_toggled(toggles(deaf))
                            .on_click(press(|root, cx| root.toggle_deaf(cx), cx)),
                    )
                    .child(control("share", screen, share, sharing, cx).on_click(press(
                        |root, _| match root.sharing {
                            Some(_) => root.handle.tell(Command::Share(None)),
                            None => root.share_game(),
                        },
                        cx,
                    )))
                    .child(
                        control("end", "phone-off", "Hang up", false, cx)
                            .bg(night.thread)
                            .on_click(press(move |root, _| root.handle.tell(Command::EndCall(at)), cx)),
                    ),
            );
        }
        let here = people.others(place).iter().any(Face::is_here);
        let label = match (place, people.in_room(place)) {
            (Place::Peer(_), _) if here => "Call",
            (Place::Group(_), 0) if here => "Start a voice room",
            (Place::Group(_), 1..) => "Join the voice room",
            _ => return None,
        };
        let call = pill("call", label, night.thread, night.on_thread, cx).on_click(press(
            move |root, cx| {
                if root.may_call(place, cx) {
                    root.handle.tell(Command::Call(place));
                }
            },
            cx,
        ));
        Some(row.child(call))
    }
}

fn press<F: Fn(&mut Root, &mut Context<Root>) + 'static>(
    act: F,
    cx: &mut Context<Over>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static + use<F> {
    let over = cx.weak_entity();
    move |_, window, cx| {
        over.update(cx, |over, cx| {
            over.root.update(cx, |root, cx| {
                act(root, cx);
                cx.notify();
            });
            window.focus(&over.field.focus_handle(cx), cx);
        })
        .ok();
    }
}

fn control(
    id: &'static str,
    name: &'static str,
    label: &'static str,
    on: bool,
    cx: &mut Context<Over>,
) -> Stateful<Div> {
    let ink = night().ink;
    pressable(div().id(id), label, cx)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(40.))
        .rounded(RADIUS)
        .when(on, |el| el.bg(ink.opacity(0.24)))
        .hover(|s| s.opacity(0.75))
        .active(|s| s.opacity(0.55))
        .on_hover(cx.listener(move |over, on, _, cx| {
            if *on {
                over.pointed = Some(id);
            } else {
                over.pointed.take_if(|pointed| *pointed == id);
            }
            cx.notify();
        }))
        .child(icon(name, 20., ink))
}

fn pill(id: &'static str, label: &'static str, ground: Hsla, ink: Hsla, cx: &App) -> Stateful<Div> {
    pressable(div().id(id), label, cx)
        .flex()
        .flex_none()
        .items_center()
        .h(px(36.))
        .px(px(14.))
        .rounded(RADIUS)
        .bg(ground)
        .text_color(ink)
        .font_weight(FontWeight::SEMIBOLD)
        .hover(|s| s.opacity(0.85))
        .active(|s| s.opacity(0.7))
        .child(label)
}

struct Choice {
    place: Place,
    name: String,
    unread: usize,
    figure: Div,
}

impl Choice {
    fn new(place: Place, people: &People) -> Self {
        let figure = match place {
            Place::Peer(id) => patch(id, 30.),
            Place::Group(_) => cluster(&people.others(place), 28.),
        };
        Self { place, name: people.title(place), unread: people.unread(place), figure }
    }
}

fn line(entry: &Entry, goes_on: bool, people: &People) -> Div {
    let night = night();
    let (from, words) = match &entry.what {
        What::Text(said, text) => (said.from, div().child(text.clone())),
        What::File(key) => {
            let (from, names) = match people.moving.get(key) {
                Some(moving) if moving.transfer.mine => {
                    (people.me.unwrap_or(key.peer), moving.transfer.names.join(", "))
                }
                Some(moving) => (key.peer, moving.transfer.names.join(", ")),
                None => (key.peer, "Files".into()),
            };
            let words = div().flex().gap(px(6.)).items_center().text_color(night.soft);
            (from, words.child(icon("file", 15., night.soft)).child(div().min_w_0().truncate().child(names)))
        }
        What::Note(text) => {
            return div().py(px(4.)).text_size(px(13.)).text_color(night.soft).child(text.clone());
        }
    };
    let name = if people.me == Some(from) { "You".into() } else { people.face(from).name };
    let name = div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).text_color(night.soft).child(name);
    div()
        .flex()
        .gap(px(9.))
        .pt(px(if goes_on { 2. } else { 9. }))
        .child(div().flex_none().w(px(28.)).when(!goes_on, |el| el.pt(px(3.)).child(patch(from, 28.))))
        .child(div().flex_1().min_w_0().when(!goes_on, |el| el.child(name)).child(words))
}

fn author(entry: &Entry, people: &People) -> Option<EndpointId> {
    match &entry.what {
        What::Text(said, _) => Some(said.from),
        What::File(key) if people.moving.get(key).is_some_and(|moving| moving.transfer.mine) => people.me,
        What::File(key) => Some(key.peer),
        What::Note(_) => None,
    }
}

impl Render for Over {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let night = night();
        let root = self.root.read(cx);
        self.pointed.take_if(|_| root.people.on_call.is_none());
        let Some(place) = root.pc.chatting else { return Empty.into_any_element() };
        let people = &root.people;
        let name = people.title(place);
        let status = people.typing(place).unwrap_or_else(|| match place {
            Place::Peer(id) => people.face(id).status().into(),
            Place::Group(_) => {
                let faces = people.others(place);
                format!("{} of {} online", faces.iter().filter(|face| face.is_here()).count(), faces.len())
            }
        });
        let hint = people.hint(place, root.can_write(place));
        let below = root.said.clone().unwrap_or("Escape goes back to the game".into());
        let entries = people.talks.get(&place).map_or(&[][..], |talk| &talk.entries);
        let entries = &entries[entries.len().saturating_sub(SHOWN)..];
        let line = |(ix, entry): (usize, &Entry)| {
            let before = ix.checked_sub(1).and_then(|before| author(&entries[before], people));
            line(entry, before.is_some() && before == author(entry, people), people)
        };
        let lines: Vec<_> = entries.iter().enumerate().map(line).collect();
        let choices: Vec<_> =
            people.latest().into_iter().take(CHOICES).map(|place| Choice::new(place, people)).collect();
        let choices: Vec<_> = choices
            .into_iter()
            .map(|choice| {
                let open = choice.place == place;
                self.choice(choice, open, cx)
            })
            .collect();
        let talking = self.talking(place, cx);
        self.field.update(cx, |field, cx| field.hint(hint, cx));
        let about = div()
            .id("about")
            .window_control_area(WindowControlArea::Drag)
            .px(px(16.))
            .pt(px(14.))
            .pb(px(8.))
            .child(title(name, 19.).truncate())
            .child(div().truncate().text_size(px(13.)).line_height(px(17.)).text_color(night.soft).child(status));
        let said = div()
            .id("said")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .px(px(16.))
            .pb(px(8.))
            .children(lines);
        let field = felt(12., cx)
            .flex()
            .flex_none()
            .items_center()
            .h(px(44.))
            .mx(px(12.))
            .px(px(14.))
            .text_color(palette(cx).ink)
            .child(div().flex_1().min_w_0().child(self.field.clone()));
        let below = div()
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .text_size(px(12.))
            .line_height(px(16.))
            .text_color(night.soft)
            .child(below);
        div()
            .id("over")
            .key_context("Tincan")
            .on_action(cx.listener(|over, _: &Close, _, cx| over.root.update(cx, |root, cx| root.shut_chat(true, cx))))
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .rounded(px(18.))
            .border_2()
            .border_color(night.ink.opacity(0.25))
            .bg(night.tin.opacity(0.93))
            .font_family("Instrument Sans")
            .text_size(px(15.))
            .line_height(px(20.))
            .text_color(night.ink)
            .child(seam(13., night.ink.opacity(0.3)))
            .child(about)
            .children(talking)
            .when(choices.len() > 1, |el| {
                el.child(div().flex().flex_none().gap(px(6.)).px(px(12.)).pb(px(6.)).children(choices))
            })
            .child(said)
            .child(field)
            .child(below)
            .into_any_element()
    }
}
