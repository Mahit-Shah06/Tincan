use crate::app::{Draft, Root};
use crate::clock;
use crate::glide::BELOW;
use crate::linen::{cloth, medal, patch, placed, seam, sewing};
use crate::links::{linked, links, open_link};
use crate::pane::kept;
use crate::people::{Entry, Face, Moving, What};
use crate::sheet::SearchHere;
use crate::sheet::Tab;
use crate::theme::{paint, palette};
use crate::ui::*;
use gpui::{prelude::*, *};
use std::{sync::Arc, time::Duration};
use tincan_core::{Command, EndpointId, Flow, Place, Reaction, Said, Standing, TransferKey, may_run};

const BAR: f32 = 64.;
const WIDEST: Pixels = px(560.);
const COLUMN: Pixels = px(880.);
const WRITES: f32 = 24.;
const STITCHES: usize = 3;
const A_WHILE: u64 = 5 * 60 * 1000;
const FOLDS: Duration = Duration::from_millis(180);
const REACTIONS: [(Reaction, &str); 6] = [
    (Reaction::Heart, "Love it"),
    (Reaction::Yes, "Yes"),
    (Reaction::Laugh, "Funny"),
    (Reaction::Party, "Hooray"),
    (Reaction::Fire, "Great"),
    (Reaction::Sad, "Sad"),
];

#[derive(Clone, PartialEq)]
pub struct Voice {
    pub id: EndpointId,
    pub name: String,
    pub muted: bool,
    pub speaking: bool,
}

impl Root {
    pub fn voices(&self, place: Place) -> Vec<Voice> {
        let joined = self.people.on_call == Some(place);
        let there = self.people.calls.get(&place).into_iter().flatten().copied();
        let everyone = self.me.filter(|_| joined).into_iter().chain(there);
        let voice = |id| {
            let mine = self.me == Some(id);
            let muted = if mine { self.muted || self.deaf } else { self.people.muted.contains(&id) };
            let name = if mine { "You".into() } else { self.people.face(id).name };
            Voice { id, name, muted, speaking: self.people.speaking.contains(&id) && !muted }
        };
        everyone.map(voice).collect()
    }

    pub fn talk_page(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let faces = self.people.others(place);
        let lines: Vec<_> = faces.iter().filter_map(|face| self.people.line(place, face)).collect();
        if let Some(cords) = &self.cords {
            cords.update(cx, |cords, cx| cords.show(lines, cx));
        }
        let can_write = self.can_write(place);
        self.composer.update(cx, |field, cx| field.hint(self.people.hint(place, can_write), cx));
        let (panels, paned) = (self.is_watching(place), !compact(window));
        let composer = felt(if panels { 12. } else { 18. }, cx)
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.))
            .mx(px(if panels { 8. } else { 12. }))
            .mb(match (panels, paned) {
                (true, _) => px(8.),
                (_, true) => px(14.),
                _ => px(12.) + edges(window).bottom,
            })
            .mt(px(10.))
            .p(px(9.))
            .when(!can_write, |el| el.opacity(0.55))
            .children(self.drafting(place, cx))
            .children(self.attachments(cx))
            .child(self.writing(place, can_write, cx))
            .when(!panels, |el| el.flex_1().min_w_0().max_w(COLUMN));
        let centred = |composer: Div| div().flex().flex_none().justify_center().child(composer);
        let (inside, below) = match (panels, paned) {
            (true, _) => (Some(composer), None),
            (_, true) => (Some(centred(composer)), None),
            _ => (None, Some(centred(composer))),
        };
        let lines = div().absolute().inset_0().child(kept(&self.lines_pane, window));
        let lines = div().relative().flex_1().min_h_0().child(lines);
        let writes = self.who_writes(place, if panels { 14. } else { 28. }, cx);
        let talk = div().flex().flex_col().child(lines).child(writes).children(inside);
        div()
            .id("talk")
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .when(paned, |el| {
                el.pt(above_pane(self.above(window), window))
                    .pl(if self.may_have_side(window) { Pixels::ZERO } else { GAP })
                    .pr(GAP)
                    .pb(GAP + edges(window).bottom)
            })
            .on_drop::<ExternalPaths>(cx.listener(move |root, paths: &ExternalPaths, window, cx| {
                root.dropped(place, paths, window, cx);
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
                    .children(self.hunting(cx))
                    .children(self.call_strip(place, window, cx))
                    .children(self.closed_screens(place, cx))
                    .children(self.own_screen(place, window, cx))
                    .child(self.beside_screens(place, talk, window, cx))
                    .children(cx.has_active_drag().then(|| self.drop_hint(place, cx)))
                    .when(paned, |el| el.child(round_off(colors.tin)).child(seam(12., colors.ink.opacity(0.3)))),
            )
            .children(below)
    }

    fn who_writes(&self, place: Place, beside: f32, cx: &App) -> impl IntoElement + use<> {
        let colors = palette(cx);
        let who = self.people.typing(place);
        let to = if who.is_some() { WRITES } else { 0. };
        let row = div().w_full().max_w(COLUMN).px(px(beside)).children(who.map(|who| {
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .text_size(px(13.))
                .line_height(px(WRITES))
                .text_color(colors.soft)
                .child(stitching(colors.thread, cx))
                .child(div().min_w_0().truncate().child(who))
        }));
        let row = div().flex().flex_none().justify_center().overflow_hidden().child(row);
        row.with_spring(place_key(place), SpringAnimation::new(gentle()).to(to), |el, tall: f32| {
            el.h(px(tall.max(0.))).opacity((tall / WRITES).clamp(0., 1.))
        })
    }

    pub fn lines(&mut self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let Some(place) = self.page else { return Empty.into_any_element() };
        if let Some(found) = self.found_here(place, cx) {
            return found;
        }
        let talk = self.people.talk(place);
        let (state, quiet) = (talk.list.clone(), talk.entries.is_empty());
        self.glide(&state, window);
        let down = self.down(place, &state, cx);
        let gliding = div().absolute().inset_0().on_scroll(cx.listener(|root, event, _, cx| root.wheel(event, cx)));
        let root = cx.entity();
        let entries = list(state, move |ix, window, cx| root.update(cx, |root, cx| root.entry(place, ix, window, cx)))
            .size_full()
            .px(px(if compact(window) || self.is_watching(place) { 14. } else { 28. }))
            .pb(BELOW);
        let hint = quiet.then(|| {
            let hint = match (self.can_write(place), cfg!(target_os = "android")) {
                (false, _) => "Connect first. Then you can write, call and send files.",
                (true, true) => "Write something, or send files with the paperclip.",
                (true, false) => "Write something, or drop files and folders anywhere here.",
            };
            let hint = div().min_w_0().max_w(px(380.)).text_center().text_color(palette(cx).soft).child(hint);
            div().absolute().inset_0().flex().items_center().justify_center().p(px(30.)).child(hint)
        });
        div()
            .id("lines")
            .relative()
            .size_full()
            .on_click(cx.listener(|root, _, _, cx| root.put_away(cx)))
            .on_scroll(cx.listener(|root, _, _, cx| root.put_away(cx)))
            .on_mouse_move(cx.listener(Self::drag_message))
            .on_mouse_up(MouseButton::Left, cx.listener(|root, _, window, cx| root.let_go(window, cx)))
            .on_mouse_up_out(MouseButton::Left, cx.listener(|root, _, window, cx| root.let_go(window, cx)))
            .child(entries)
            .children(hint)
            .child(gliding)
            .child(down)
            .into_any_element()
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
        let edges = edges(window);
        let above = if narrow { self.above(window) } else { Pixels::ZERO };
        let on_call = self.people.on_call == Some(place);
        let roomy = window.viewport_size().height - edges.top - edges.bottom > px(560.);
        let thread = roomy && !(on_call && (narrow || !self.screens.is_empty()));
        let strip = if narrow { 92. } else { 124. };
        let tall = match (narrow, faces.len()) {
            (true, 0..=1) => 76.,
            (true, _) => 52.,
            (false, 0..=1) => 104.,
            (false, 2..=3) => 84.,
            (false, _) => 60.,
        };
        let line = div()
            .absolute()
            .left(px(20.))
            .right(px(20.))
            .bottom_0()
            .border_b_2()
            .border_dashed()
            .border_color(colors.ink.opacity(0.3));
        let bar = div()
            .absolute()
            .top(above)
            .left(px(if narrow { 8. } else { 16. }))
            .right(px(if narrow { 8. } else { 16. }))
            .h(px(BAR))
            .flex()
            .items_center()
            .gap(px(if narrow { 4. } else { 8. }))
            .when(!has_titlebar(window) && self.may_have_side(window), |el| el.child(self.fold_button(colors.ink, cx)))
            .child(self.back(place, cx))
            .child(self.names(place, &faces, narrow, cx))
            .children(self.acts(place, &faces, cx));
        let head = div().id("head").relative().flex_none().child(line).child(bar);
        if !thread {
            return head.h(px(BAR) + above);
        }
        let side = px(if narrow { 20. } else { 44. });
        let mine = self.me.map(|me| placed(patch(me, if narrow { 76. } else { 104. }), me, &self.places));
        let theirs: Vec<_> = faces
            .iter()
            .map(|face| {
                placed(patch(face.id, tall), face.id, &self.places).when(!face.is_here(), |el| el.opacity(0.45))
            })
            .collect();
        let patches = div()
            .absolute()
            .left(side)
            .right(side)
            .bottom(px(10.))
            .h(px(strip - 16.))
            .flex()
            .items_center()
            .justify_between()
            .children(mine)
            .child(div().flex().items_center().gap(px(if narrow { 4. } else { 14. })).children(theirs));
        let middle = self.between(place, faces.first(), cx).map(|act| {
            let act = div().id("between").occlude().rounded(RADIUS).bg(colors.ground).child(act);
            div()
                .absolute()
                .left_0()
                .right_0()
                .bottom(px(10.))
                .h(px(strip - 16.))
                .flex()
                .items_center()
                .justify_center()
                .child(act)
        });
        head.h(px(BAR + strip) + above)
            .children(self.cords.clone().map(|cords| div().absolute().inset_0().child(cords)))
            .child(patches)
            .children(middle)
    }

    fn back(&self, place: Place, cx: &mut Context<Self>) -> Div {
        let elsewhere = self.people.unread_elsewhere(place);
        let back = icon_button("back", "arrow-left", "Everyone", cx)
            .on_click(cx.listener(|root, _, window, cx| root.go(None, window, cx)));
        div()
            .relative()
            .flex_none()
            .child(back)
            .when(elsewhere > 0, |el| el.child(badge(elsewhere, cx).absolute().top(px(-6.)).right(px(-6.))))
    }

    fn names(&self, place: Place, faces: &[Face], narrow: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let ringing = self.people.calls.get(&place).is_none_or(Vec::is_empty);
        let status = match (place, faces) {
            _ if self.people.on_call == Some(place) && self.people.lost => "Reconnecting".to_owned(),
            (Place::Peer(_), _) if self.people.on_call == Some(place) && ringing => "Calling".to_owned(),
            (Place::Peer(_), [face]) => match face.handle() {
                Some(handle) if !narrow => format!("{}, {handle}", face.presence()),
                _ => face.presence().to_owned(),
            },
            _ => self.people.who_is_online(place),
        };
        let open = faces.iter().any(Face::is_open);
        let strength = match (place, faces) {
            (Place::Peer(_), [face]) => face.signal.map(|signal| signal.strength),
            _ => None,
        };
        pressable(div().id("about"), "Details", cx)
            .flex_1()
            .min_w_0()
            .px(px(8.))
            .py(px(4.))
            .rounded(RADIUS)
            .hover(move |s| s.bg(colors.ink.opacity(0.08)))
            .child(title(self.people.title(place), if narrow { 19. } else { 23. }).truncate())
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(7.))
                    .text_size(px(14.))
                    .line_height(px(18.))
                    .text_color(if open { colors.good } else { colors.soft })
                    .children(strength.map(|strength| signal(strength, cx)))
                    .children(way(faces.iter().filter_map(Face::is_relayed), cx))
                    .child(div().min_w_0().truncate().child(status)),
            )
            .on_click(cx.listener(move |root, _, _, cx| root.open_details(place, cx)))
    }

    fn acts(&self, place: Place, faces: &[Face], cx: &mut Context<Self>) -> Vec<AnyElement> {
        let here = faces.iter().any(Face::is_here);
        let hunt = icon_button("hunt", "search", "Search in this chat", cx)
            .on_click(cx.listener(|root, _, window, cx| root.search_here(&SearchHere, window, cx)));
        let mut acts = vec![hunt.into_any_element()];
        if self.people.on_call != Some(place) {
            let busy = self.people.on_call.is_some();
            let (name, label) = match place {
                Place::Group(_) if busy => ("headphones", "Leave your call and join the voice room"),
                Place::Peer(_) if here && busy => ("phone", "Hang up and call"),
                Place::Group(_) => ("headphones", "Join the voice room"),
                Place::Peer(_) if here => ("phone", "Call"),
                Place::Peer(_) => ("phone", "Nobody is there to call"),
            };
            let call = icon_button("call", name, label, cx)
                .when(name == "phone" && !here, |el| el.opacity(0.35))
                .on_click(cx.listener(move |root, _, window, cx| root.call(place, window, cx)));
            acts.push(call.into_any_element());
        }
        if let [Face { id, standing: Standing::Open, friend: false, name, .. }] = faces
            && matches!(place, Place::Peer(_))
        {
            let (id, name) = (*id, name.clone());
            let befriend = icon_button("befriend", "heart-handshake", "Become friends", cx).on_click(cx.listener(
                move |root, _, _, cx| {
                    if !root.people.wants.contains(&id) {
                        root.say(format!("{name} is asked. Friends save each other's files by themselves."), cx);
                    }
                    root.handle.tell(Command::Befriend(id));
                },
            ));
            acts.push(befriend.into_any_element());
        }
        let details = icon_button("details", "info", "Details", cx)
            .on_click(cx.listener(move |root, _, _, cx| root.open_details(place, cx)));
        acts.push(details.into_any_element());
        acts
    }

    fn between(&self, place: Place, face: Option<&Face>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (Place::Peer(id), Some(face)) = (place, face) else { return None };
        if self.people.on_call == Some(place) || face.standing == Standing::Asking {
            return None;
        }
        self.connection(id, face, cx).map(IntoElement::into_any_element)
    }

    pub fn connection(&self, id: EndpointId, face: &Face, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let (label, tone, command) = match face {
            face if face.is_open() => ("Disconnect", Tone::Quiet, Command::HangUp as fn(EndpointId) -> Command),
            face if face.is_reaching() => ("Cancel", Tone::Quiet, Command::HangUp as fn(EndpointId) -> Command),
            face if face.is_here() => ("Connect", Tone::Thread, Command::Meet as fn(EndpointId) -> Command),
            _ => return None,
        };
        let act = button("connection", label, tone, cx)
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(command(id))));
        Some(act)
    }

    fn call_strip(&self, place: Place, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let joined = self.people.on_call == Some(place);
        if !joined && (matches!(place, Place::Peer(_)) || self.people.in_room(place) == 0) {
            return None;
        }
        let colors = palette(cx);
        let people = self.voices(place).into_iter().map(|Voice { id, name, muted, speaking }| {
            let label = match (muted, speaking) {
                (true, _) => format!("{name}, muted"),
                (_, true) => format!("{name}, speaking"),
                _ => name.clone(),
            };
            let face = self.people.face(id);
            let (strength, relayed) = (face.signal.map(|signal| signal.strength), face.is_relayed());
            let label = match face.route() {
                Some(route) => format!("{label}. {route}"),
                None => label,
            };
            let speaker = div().id(ElementId::Name(format!("speaker-{id}").into()));
            let speaker = match self.me == Some(id) {
                true => speaker.aria_label(label).border_2(),
                false => pressable(speaker, label, cx)
                    .hover(|s| s.bg(colors.ink.opacity(0.08)))
                    .on_click(cx.listener(move |root, _, _, cx| root.open_details(Place::Peer(id), cx))),
            };
            speaker
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .p(px(3.))
                .pr(px(12.))
                .rounded(px(24.))
                .border_color(if speaking { colors.good } else { transparent_black() })
                .child(patch(id, 38.))
                .child(div().text_size(px(14.)).font_weight(FontWeight::MEDIUM).child(name))
                .when(muted, |el| el.child(icon("mic-off", 15., colors.soft)))
                .children(strength.map(|strength| signal(strength, cx)))
                .children(way(relayed, cx))
        });
        let people: Vec<_> = people.collect();
        let lasted = self
            .people
            .answered
            .filter(|_| joined)
            .map(|since| div().flex_none().font_weight(FontWeight::SEMIBOLD).child(clock::lasted(since.elapsed())));
        let speakers = div()
            .id("speakers")
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(4.))
            .overflow_x_scroll()
            .children(people);
        let strip = felt(16., cx).flex_none().mx(px(12.)).my(px(10.)).p(px(9.)).flex().gap(px(10.)).items_center();
        let controls = match joined {
            true => self.call_controls(place, cx),
            false => div().flex().flex_none().child(
                button("join", "Join", Tone::Thread, cx)
                    .on_click(cx.listener(move |root, _, window, cx| root.call(place, window, cx))),
            ),
        };
        Some(match compact(window) {
            true => strip
                .flex_col()
                .items_stretch()
                .child(div().flex().items_center().gap(px(10.)).child(speakers).children(lasted))
                .child(controls.justify_between()),
            false => strip.child(speakers).children(lasted).child(controls),
        })
    }

    pub fn call_controls(&self, place: Place, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let on = colors.ink.opacity(0.14);
        let sharing = self.sharing.is_some();
        let label = if sharing { "Change what you share" } else { "Share a screen or a window" };
        let share = icon_button("share", "monitor-up", label, cx).when(sharing, |el| el.bg(on)).on_click(cx.listener(
            |root, _, window, cx| {
                if root.filling {
                    root.fill(false, window, cx);
                }
                root.open_share(cx);
            },
        ));
        let stop = raised_button("stop-sharing", "monitor-x", "Stop sharing", cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Share(None))));
        let sound = icon_button("sound", "volume-2", "Sound", cx).on_click(cx.listener(|root, _, window, cx| {
            if root.filling {
                root.fill(false, window, cx);
            }
            root.open_settings(Tab::Sound, window, cx);
        }));
        let (name, label) = match self.filling {
            true => ("minimize", "Back to the window"),
            false => ("maximize", "Fill the screen"),
        };
        let fill = icon_button("fill", name, label, cx).on_click(cx.listener(|root, _, window, cx| {
            match root.filling || !root.screens.is_empty() {
                true => root.fill(!root.filling, window, cx),
                false => root.fill_own(window, cx),
            }
        }));
        div()
            .flex()
            .flex_none()
            .gap(px(6.))
            .child(self.mute_button(cx))
            .child(self.deafen_button(cx))
            .when(!cfg!(target_os = "android"), |el| el.child(share))
            .when(sharing, |el| el.child(stop))
            .child(sound)
            .when(self.screens.any(), |el| el.child(fill))
            .child(self.end_button(place, cx))
    }

    fn entry(&mut self, place: Place, ix: usize, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let colors = palette(cx);
        let picture = self.picture(place, ix, cx);
        let peeks = self.peeks(place, ix);
        if ix == 0 && std::mem::take(&mut self.people.talk(place).more) {
            self.handle.tell(Command::Back(place, None));
        }
        let Some(talk) = self.people.talks.get(&place) else { return Empty.into_any_element() };
        let author = |entry: &Entry| match &entry.what {
            What::Text(said, _) => Some(said.from),
            What::File(key) => {
                let mine = self.people.moving.get(key).is_some_and(|moving| moving.transfer.mine);
                if mine { self.me } else { Some(key.peer) }
            }
            What::Note(_) => None,
        };
        let Some(entry) = talk.entries.get(ix) else { return Empty.into_any_element() };
        let from = author(entry);
        let near = |one: &Entry, other: &Entry| {
            let both = author(one).is_some() && author(one) == author(other);
            both && one.at.abs_diff(other.at) < A_WHILE && clock::day(one.at) == clock::day(other.at)
        };
        let before = ix.checked_sub(1).and_then(|before| talk.entries.get(before));
        let goes_on = before.is_some_and(|before| near(before, entry));
        let ends = talk.entries.get(ix + 1).is_none_or(|after| !near(entry, after));
        let day = clock::day(entry.at).filter(|day| before.and_then(|before| clock::day(before.at)) != Some(*day));
        let day = day.map(|day| {
            let line = || div().flex_1().border_b_1().border_dashed().border_color(colors.ink.opacity(0.25));
            div()
                .flex()
                .items_center()
                .gap(px(12.))
                .pt(px(18.))
                .pb(px(4.))
                .text_size(px(13.))
                .text_color(colors.soft)
                .child(line())
                .child(clock::day_name(day))
                .child(line())
        });
        let mine = from == self.me;
        let mut below = Vec::new();
        let content = match &entry.what {
            What::Note(text) => {
                let note = div().min_w_0().max_w(px(440.)).text_center().child(text.clone());
                let note = div()
                    .w_full()
                    .py(px(12.))
                    .flex()
                    .justify_center()
                    .text_color(colors.soft)
                    .text_size(px(13.))
                    .child(note);
                return column(div().children(day).child(note)).into_any_element();
            }
            What::Text(said, text) => {
                let look = paint(said.from);
                let (ground, ink) = if mine { (look.fill, look.ink) } else { (colors.paper, colors.ink) };
                let (mark, picked) = (said.mark, self.picked == Some(said.mark));
                if mine && !said.arrived {
                    below.push(icon("clock", 13., colors.soft).into_any_element());
                    let waits = format!("Waits until {} is online", self.people.title(place));
                    below.push(div().child(waits).into_any_element());
                } else if ends || picked {
                    below.push(div().child(clock::time(entry.at)).into_any_element());
                }
                if said.edited {
                    below.push(div().child("Changed").into_any_element());
                }
                let quote = said.answers.map(|to| {
                    let (who, words) = self.quoted(place, to, said.quoted.as_ref());
                    let is_here = who.is_some();
                    div()
                        .id("quote")
                        .when(is_here, |el| {
                            el.on_click(cx.listener(move |root, _, _, cx| {
                                if root.was_swiped(mark) {
                                    return;
                                }
                                cx.stop_propagation();
                                root.put_away(cx);
                                root.jump(place, to);
                                cx.notify();
                            }))
                        })
                        .mb(px(6.))
                        .pl(px(10.))
                        .border_l_2()
                        .border_color(ink.opacity(0.5))
                        .text_size(px(13.))
                        .line_height(px(18.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).children(who))
                        .child(div().opacity(0.8).truncate().child(words))
                });
                let bubble = div()
                    .id(("text", mark))
                    .relative()
                    .max_w(WIDEST)
                    .px(px(16.))
                    .py(px(10.))
                    .rounded(px(14.))
                    .bg(ground)
                    .border_1()
                    .border_color(ink.opacity(0.18))
                    .text_color(ink)
                    .cursor_pointer()
                    .children(quote)
                    .child(linked(mark, text.clone(), &self.callable(place), ink))
                    .on_click(cx.listener(move |root, _, _, cx| {
                        if root.was_swiped(mark) {
                            return;
                        }
                        cx.stop_propagation();
                        let opens = root.picked != Some(mark);
                        root.put_away(cx);
                        root.picked = opens.then_some(mark);
                    }));
                let peeks: Vec<_> = peeks.into_iter().map(|shown| self.peek_card(mark, shown, cx)).collect();
                let folding = self.folding.as_ref().is_some_and(|(folding, _)| *folding == mark);
                let bubble = div()
                    .relative()
                    .max_w_full()
                    .child(bubble)
                    .when(picked || folding, |el| el.child(self.floating(place, said, text.clone(), picked, cx)));
                div()
                    .flex()
                    .flex_col()
                    .max_w_full()
                    .gap(px(4.))
                    .map(|el| if mine { el.items_end() } else { el.items_start() })
                    .child(bubble)
                    .children(peeks)
                    .children(self.reactions(place, said, cx))
                    .into_any_element()
            }
            What::File(key) => match self.people.moving.get(key) {
                Some(moving) => {
                    if ends {
                        below.push(div().child(clock::time(entry.at)).into_any_element());
                    }
                    self.file(*key, moving, picture, cx)
                }
                None => Empty.into_any_element(),
            },
        };
        let small = |id: EndpointId| patch(id, 36.);
        let beside = |id: Option<EndpointId>| div().flex_none().w(px(36.)).children(id.filter(|_| !goes_on).map(small));
        let in_group = matches!(place, Place::Group(_));
        let named = (in_group && !mine && !goes_on).then(|| from.map(|id| self.people.face(id).name)).flatten();
        let below = (!below.is_empty()).then(|| {
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(colors.soft)
                .children(below)
        });
        let row = div()
            .id(("entry", ix))
            .w_full()
            .flex()
            .items_start()
            .gap(px(10.))
            .pt(px(if goes_on { 4. } else { 14. }))
            .when(mine, |el| el.flex_row_reverse())
            .when(in_group && !mine, |el| el.child(beside(from)))
            .child(
                self.swiped(
                    &entry.what,
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .when(mine, |el| el.items_end())
                        .when(!mine, |el| el.items_start())
                        .gap(px(4.))
                        .children(
                            named.map(|name| div().text_size(px(13.)).font_weight(FontWeight::SEMIBOLD).child(name)),
                        )
                        .child(content)
                        .children(below),
                    cx,
                ),
            );
        let row = self.swiping(place, &entry.what, mine, row, cx);
        let row = match ix + 1 == talk.entries.len() {
            true => arriving(("arriving", entry.at), row).into_any_element(),
            false => row.into_any_element(),
        };
        column(div().children(day).child(row)).into_any_element()
    }

    fn picture(&mut self, place: Place, ix: usize, cx: &mut Context<Self>) -> Option<Arc<RenderImage>> {
        let What::File(key) = self.people.talks.get(&place)?.entries.get(ix)?.what else { return None };
        let transfer = &self.people.moving.get(&key)?.transfer;
        let Flow::Kept(paths) = &transfer.flow else { return None };
        let path = paths.first().filter(|_| transfer.files == 1)?.clone();
        self.preview(key, &path, cx)
    }

    fn quoted(&self, place: Place, mark: u64, kept: Option<&(EndpointId, String)>) -> (Option<String>, SharedString) {
        let shown = self.people.talks.get(&place).and_then(|talk| talk.said(mark));
        let shown = shown.map(|(said, text)| (said.from, text.clone()));
        let file = || {
            let talk = self.people.talks.get(&place)?;
            let What::File(key) = talk.entries[talk.place_of(mark)?].what else { return None };
            let transfer = &self.people.moving.get(&key)?.transfer;
            let from = if transfer.mine { self.me? } else { key.peer };
            Some((from, transfer.title().into()))
        };
        match shown.or_else(file).or_else(|| kept.map(|(from, text)| (*from, text.clone().into()))) {
            Some((from, text)) if self.me == Some(from) => (Some("You".into()), text),
            Some((from, text)) => (Some(self.people.face(from).name), text),
            None => (None, "A message that is not here any more".into()),
        }
    }

    fn drafting(&self, place: Place, cx: &mut Context<Self>) -> Option<Div> {
        let (name, mark) = match self.draft {
            Draft::New => return None,
            Draft::Reply(mark) => ("reply", mark),
            Draft::Edit(mark) => ("pencil", mark),
        };
        let colors = palette(cx);
        let (who, words) = self.quoted(place, mark, None);
        let heading = match who {
            Some(who) if name == "reply" => format!("Reply to {who}"),
            _ => "Change your message".into(),
        };
        let words = div()
            .flex_1()
            .min_w_0()
            .text_size(px(13.))
            .line_height(px(18.))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(heading))
            .child(div().truncate().text_color(colors.soft).child(words));
        let cancel = icon_button("drop-draft", "x", "Cancel", cx)
            .on_click(cx.listener(|root, _, window, cx| root.drop_draft(window, cx)));
        Some(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .pl(px(12.))
                .child(icon(name, 18., colors.soft))
                .child(words)
                .child(cancel),
        )
    }

    fn reactions(&self, place: Place, said: &Said, cx: &mut Context<Self>) -> Option<Div> {
        let chips = said.reactions.iter().filter_map(|(with, people)| {
            let (_, label) = REACTIONS.into_iter().find(|(reaction, _)| reaction == with)?;
            let mine = self.me.is_some_and(|me| people.contains(&me));
            Some(self.reaction(place, said.mark, (*with, label), mine, Some(people.len()), cx))
        });
        let chips: Vec<_> = chips.collect();
        (!chips.is_empty()).then(|| div().flex().flex_wrap().gap(px(4.)).children(chips))
    }

    fn reaction(
        &self,
        place: Place,
        mark: u64,
        (with, label): (Reaction, &'static str),
        mine: bool,
        count: Option<usize>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let colors = palette(cx);
        let ink = if mine { colors.thread } else { colors.ink };
        let id = format!("{label}-{mark}-{}", count.is_some());
        pressable(div().id(ElementId::Name(id.clone().into())), label, cx)
            .aria_toggled(if mine { Toggled::True } else { Toggled::False })
            .group(id.clone())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(ink.opacity(0.2)))
            .active(|s| s.opacity(0.6))
            .map(|el| match count {
                Some(count) => el
                    .gap(px(5.))
                    .h(px(34.))
                    .pl(px(3.))
                    .pr(px(10.))
                    .rounded(px(17.))
                    .bg(ink.opacity(if mine { 0.16 } else { 0.09 }))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ink)
                    .child(medal(with as usize, 28.))
                    .child(count.to_string()),
                None => el
                    .size(px(38.))
                    .rounded(px(19.))
                    .when(mine, |el| el.bg(ink.opacity(0.16)))
                    .child(medal(with as usize, 30.).group_hover(id, |s| s.top(px(-3.)))),
            })
            .on_click(cx.listener(move |root, _, _, cx| {
                root.handle.tell(Command::React(place, mark, with, !mine));
                root.put_away(cx);
                root.people.talk(place).list.remeasure();
                cx.notify();
            }))
    }

    pub fn put_away(&mut self, cx: &mut Context<Self>) {
        let Some(mark) = self.picked.take() else { return };
        if let Some(place) = self.page {
            self.people.talk(place).list.remeasure();
        }
        let folded = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FOLDS).await;
            this.update(cx, |root, cx| {
                root.folding = None;
                cx.notify();
            })
            .ok();
        });
        self.folding = Some((mark, folded));
        cx.notify();
    }

    fn floating(
        &self,
        place: Place,
        said: &Said,
        text: SharedString,
        open: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let mine = self.me == Some(said.from);
        let anchor = if mine { Anchor::BottomRight } else { Anchor::BottomLeft };
        let (from, to) = if open { (0., 1.) } else { (1., 0.) };
        let acts = self.acts_on(place, said, text, mine, cx).with_spring(
            ("acts", said.mark),
            SpringAnimation::new(if open { lively() } else { swift() }).to(to).from(from),
            |el, shown: f32| el.top(px((1. - shown) * 26.)).opacity(shown.clamp(0., 1.)),
        );
        let acts = anchored().anchor(anchor).snap_to_window_with_margin(px(10.)).child(div().pb(px(6.)).child(acts));
        div().absolute().top_0().map(|el| if mine { el.right_0() } else { el.left_0() }).child(deferred(acts))
    }

    fn acts_on(&self, place: Place, said: &Said, text: SharedString, mine: bool, cx: &mut Context<Self>) -> Div {
        let mark = said.mark;
        let colors = palette(cx);
        let reactions = REACTIONS.map(|reaction| {
            let given = said.reactions.iter().find(|(with, _)| *with == reaction.0);
            let given = given.is_some_and(|(_, people)| self.me.is_some_and(|me| people.contains(&me)));
            self.reaction(place, mark, reaction, given, None, cx)
        });
        let reply = icon_button("reply", "reply", "Reply", cx)
            .on_click(cx.listener(move |root, _, window, cx| root.start_draft(Draft::Reply(mark), window, cx)));
        let link = links(&text).first().map(|at| text[at.clone()].to_owned()).map(|link| {
            icon_button("open-link", "link", "Open the link", cx).on_click(move |_, _, cx| open_link(&link, cx))
        });
        let copy = icon_button("copy-text", "copy", "Copy", cx).on_click(cx.listener(move |root, _, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_string()));
            root.put_away(cx);
            root.say("Copied", cx);
        }));
        let edit = icon_button("edit-text", "pencil", "Change", cx)
            .on_click(cx.listener(move |root, _, window, cx| root.start_draft(Draft::Edit(mark), window, cx)));
        let erase = icon_button("erase-text", "trash-2", "Delete for everyone", cx).on_click(cx.listener(
            move |root, _, _, cx| {
                root.put_away(cx);
                root.handle.tell(Command::Erase(place, mark));
            },
        ));
        let acts = div().flex().child(reply).children(link).child(copy).when(mine, |el| el.child(edit).child(erase));
        div()
            .relative()
            .occlude()
            .flex()
            .flex_wrap()
            .items_center()
            .gap_x(px(4.))
            .p(px(3.))
            .rounded(px(14.))
            .bg(colors.paper)
            .border_1()
            .border_color(colors.ink.opacity(0.18))
            .text_color(colors.ink)
            .shadow_md()
            .child(div().flex().children(reactions))
            .child(acts)
    }

    fn file(
        &self,
        key: TransferKey,
        moving: &Moving,
        picture: Option<Arc<RenderImage>>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = palette(cx);
        let transfer = &moving.transfer;
        let group = matches!(transfer.place, Place::Group(_));
        let look = paint(if transfer.mine { self.me.unwrap_or(key.peer) } else { key.peer });
        let voice = transfer.voice();
        if let Some(picture) = picture.clone().filter(|_| transfer.is_sticker()) {
            return self.stuck(transfer, picture, cx);
        }
        let plays = voice.is_some() && (transfer.mine || matches!(transfer.flow, Flow::Kept(_)));
        let heard = self.listening.filter(|(listened, _)| *listened == key).map(|(_, part)| part);
        let size = match transfer.files {
            _ if voice.is_some() => clock::lasted(voice.unwrap_or_default()),
            1 => size_text(transfer.bytes),
            files => format!("{files} files, {}", size_text(transfer.bytes)),
        };
        let person = self.people.face(key.peer).name;
        let going = transfer.flow == Flow::Going;
        let status = match &transfer.flow {
            Flow::Queued => format!("{size}. Goes when {person} is online"),
            Flow::Offered if transfer.mine => format!("{size}. Waiting for {person}"),
            Flow::Offered => size,
            Flow::Going if moving.speed > 0. => {
                let left = transfer.bytes.saturating_sub(moving.done) as f64 / moving.speed;
                let speed = size_text(moving.speed as u64);
                format!("{speed}/s, {}", left_text(Duration::from_secs_f64(left.min(1e7))))
            }
            Flow::Going => size,
            Flow::Paused => format!("Paused at {:.0}%", moving.part() * 100.),
            Flow::Waiting if group => "Waits for someone who has it".into(),
            Flow::Waiting => format!("Goes on when {person} is back"),
            Flow::Kept(_) if transfer.mine && group => format!("{size}. In the group"),
            Flow::Kept(_) if transfer.mine => format!("{size}. Delivered"),
            Flow::Kept(_) if voice.is_some() => size,
            Flow::Kept(_) => format!("{size}. Saved"),
            Flow::Declined if transfer.mine => format!("{person} did not take it"),
            Flow::Declined => "You did not take it".into(),
            Flow::Stopped(why) => why.clone(),
        };
        let halted = matches!(transfer.flow, Flow::Paused | Flow::Waiting);
        let bar = (moving.is_begun() && !plays).then(|| {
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
            Flow::Declined if !transfer.mine && group => {
                Some(div().flex().child(button("take", "Save after all", Tone::Quiet, cx).on_click(answer(true))))
            }
            Flow::Kept(paths) if !paths.is_empty() && !transfer.mine && voice.is_none() => {
                let path = paths[0].clone();
                let phone = cfg!(target_os = "android");
                let opens = transfer.files == 1 && (phone || !may_run(&path));
                let label = match opens {
                    true => "Open",
                    false if phone => "Open downloads",
                    false => "Show in folder",
                };
                let show = button("show", label, Tone::Quiet, cx);
                Some(div().flex().child(show.on_click(move |_, _, cx| match opens && !phone {
                    true => cx.open_with_system(&path),
                    false => reveal(&path, cx),
                })))
            }
            _ => None,
        };
        let stoppable = going || halted || (transfer.mine && matches!(transfer.flow, Flow::Offered | Flow::Queued));
        let stop = stoppable.then(|| {
            icon_button("stop", "x", "Stop", cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Stop(key))))
        });
        let place = transfer.place;
        let erase = (transfer.mine && group && !stoppable).then(|| {
            icon_button("erase-file", "trash-2", "Delete for everyone", cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Erase(place, key.id))))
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
        let reply = (hold.is_none() && self.can_write(place)).then(|| {
            icon_button("reply-file", "reply", "Reply", cx)
                .on_click(cx.listener(move |root, _, window, cx| root.start_draft(Draft::Reply(key.id), window, cx)))
        });
        let takers = self.people.taken_from_us(key.id).filter(|_| group && voice.is_none()).map(|taken| {
            let name = self.people.face(taken.transfer.key.peer).name;
            let text = match &taken.transfer.flow {
                Flow::Kept(_) => format!("{name} has it"),
                Flow::Going | Flow::Paused => format!("{name}, {:.0}%", taken.part() * 100.),
                _ => format!("{name} did not get all of it"),
            };
            div().text_size(px(13.)).line_height(px(18.)).text_color(colors.soft).child(text)
        });
        let takers: Vec<_> = takers.collect();
        let kind = match transfer.files {
            _ if voice.is_some() => "mic",
            2.. => "folder",
            _ => "file",
        };
        let tile = match plays {
            true => {
                let (sign, label) = if heard.is_some() { ("square", "Stop") } else { ("play", "Listen") };
                pressable(div().id("listen"), label, cx)
                    .hover(|s| s.opacity(0.88))
                    .active(|s| s.opacity(0.7))
                    .child(icon(sign, 20., look.ink))
                    .on_click(cx.listener(move |root, _, _, _| {
                        let wanted = root.listening.is_none_or(|(listened, _)| listened != key);
                        root.handle.tell(Command::Listen(wanted.then_some(key)));
                    }))
            }
            false => div().id("kind").child(icon(kind, 21., look.ink)),
        };
        let name = match plays {
            true => div().py(px(4.)).child(sewing(heard.unwrap_or(0.), colors.thread, colors.ink.opacity(0.35))),
            false => div().truncate().font_weight(FontWeight::SEMIBOLD).child(transfer.title()),
        };
        let kept = match &transfer.flow {
            Flow::Kept(paths) if transfer.files == 1 => paths.first().cloned(),
            _ => None,
        };
        felt(14., cx)
            .w(px(400.))
            .max_w_full()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(18.))
            .children(picture.map(|image| {
                let size = image.size(0);
                let tall = 364. * size.height.0 as f32 / size.width.0.max(1) as f32;
                let picture =
                    img(ImageSource::Render(image)).id("picture").object_fit(ObjectFit::Contain).rounded(px(8.));
                let picture = picture.absolute().inset_0().size_full();
                div().id("look-closer").relative().w_full().h(px(tall.min(320.))).child(picture).children(kept.map(
                    |path| {
                        div()
                            .absolute()
                            .inset_0()
                            .id("closer")
                            .cursor_pointer()
                            .on_click(cx.listener(move |root, _, _, cx| root.gaze_at(key, path.clone(), cx)))
                    },
                ))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        tile.flex()
                            .flex_none()
                            .items_center()
                            .justify_center()
                            .size(px(42.))
                            .rounded(px(11.))
                            .bg(look.fill),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(name)
                            .child(div().text_size(px(13.)).line_height(px(18.)).text_color(colors.soft).child(status)),
                    )
                    .children(reply)
                    .children(hold)
                    .children(stop)
                    .children(erase),
            )
            .children(bar)
            .children(takers)
            .children(buttons)
            .into_any_element()
    }
}

fn place_key(place: Place) -> ElementId {
    let key = match place {
        Place::Peer(id) => format!("who-writes-{id}"),
        Place::Group(id) => format!("who-writes-{id}"),
    };
    ElementId::Name(key.into())
}

fn stitching(color: Hsla, cx: &App) -> AnyElement {
    let stitches = move |along: f32| {
        (0..STITCHES).map(move |n| {
            let part = (along * (STITCHES + 1) as f32 - n as f32).clamp(0., 1.);
            let lifted = (part * std::f32::consts::PI).sin();
            let stitch = div().w(px(8.)).h(px(3.)).rounded(px(1.5)).bg(color.opacity(0.45 + 0.55 * lifted));
            stitch.relative().top(px(-4. * lifted))
        })
    };
    let row = div().flex().flex_none().items_center().gap(px(3.));
    if cx.reduce_motion() {
        return row.children(stitches(0.)).into_any_element();
    }
    let sewing = Animation::new(Duration::from_millis(1100)).repeat().with_max_fps(30.);
    row.with_animation("stitching", sewing, move |el, along| el.children(stitches(along))).into_any_element()
}

fn column(within: Div) -> Div {
    div().w_full().flex().justify_center().child(within.w_full().max_w(COLUMN))
}

#[cfg(not(target_os = "android"))]
pub fn reveal(path: &std::path::Path, cx: &App) {
    cx.reveal_path(path);
}

#[cfg(target_os = "android")]
pub fn reveal(path: &std::path::Path, _: &App) {
    crate::android::open_file(path);
}
