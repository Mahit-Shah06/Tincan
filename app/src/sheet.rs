use crate::app::{BEGINS, RENEWS, Root, STARTS, UPDATES};
use crate::card::{Finding, acts};
use crate::crop::Crop;
use crate::input::{FieldEvent, TextField, command};
use crate::linen::{patch, sampler, sewing};
use crate::theme::palette;
use crate::ui::*;
use gpui::{prelude::*, *};
use image::{Frame, RgbaImage};
use std::{collections::HashSet, path::PathBuf, sync::Arc};
use tincan_core::{
    Account, CAN_OVERHEAR, Choice, Command, Cue, Device, EndpointId, Kind, LONGEST_LINE, Place, Profile, Safety,
    Source, What, safety,
};

actions!(tincan, [Close, Search, SearchHere]);

const ONLINE: &str = "A small server keeps your username, your picture and your line, never your password, and tells friends when you are online. A relay helps the two devices find a way to each other, and sees their IP addresses: Tincan's own, or one run by n0 when that does not answer. Files, messages and calls go straight between you. Where two networks do not allow that, the relay passes them on, locked so that it cannot read them.";
const RELAY: &str = "Where no direct path works, a relay passes everything on: Tincan's own, or a slow public one when that does not answer. With the address of your own iroh relay, friends reach you through it too.";
const PEEKS: &str = "A title and a picture under a message with a link. Your computer asks the website for them, so the website sees your IP address.";

pub fn bind_keys(cx: &mut App) {
    let window = Some("Tincan");
    cx.bind_keys([
        KeyBinding::new("escape", Close, window),
        KeyBinding::new("shift-escape", Close, window),
        KeyBinding::new(command!("k"), Search, window),
        KeyBinding::new(command!("f"), SearchHere, window),
    ]);
}

pub enum Sheet {
    Account(LogIn),
    Settings {
        tab: Tab,
        name: Entity<TextField>,
        line: Entity<TextField>,
        relay: Entity<TextField>,
        microphones: Vec<Device>,
        speakers: Vec<Device>,
        testing: bool,
    },
    Photo(Crop),
    Share(Option<Vec<Preview>>),
    Check(EndpointId, Safety),
    Details(Place),
    Send(Vec<PathBuf>),
    Found(Finding),
    Lists {
        name: Entity<TextField>,
        _submit: Subscription,
    },
    Gather {
        name: Entity<TextField>,
        picked: HashSet<EndpointId>,
    },
    Add(u64),
    Mood,
    Nick(EndpointId, Entity<TextField>),
    Rename(u64, Entity<TextField>),
}

#[derive(Clone, Copy, PartialEq)]
pub enum Tab {
    You,
    Sound,
    #[cfg(any(windows, target_os = "linux"))]
    Shortcuts,
    Files,
    Network,
    App,
}

pub const TABS: &[(Tab, &str)] = &[
    (Tab::You, "You"),
    (Tab::Sound, "Sound"),
    #[cfg(any(windows, target_os = "linux"))]
    (Tab::Shortcuts, "Shortcuts"),
    (Tab::Files, "Files"),
    (Tab::Network, "Network"),
    (Tab::App, "Tincan"),
];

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

pub struct Preview {
    what: What,
    name: SharedString,
    image: Option<Arc<RenderImage>>,
}

impl Root {
    pub fn close_sheet(&mut self, cx: &mut Context<Self>) {
        self.unfolded = false;
        self.sure = None;
        #[cfg(windows)]
        {
            self.pc.picking = None;
            self.watch_keys();
        }
        #[cfg(target_os = "linux")]
        self.stop_picking();
        match self.sheet.take() {
            Some(Sheet::Share(Some(shown))) => {
                shown.into_iter().filter_map(|shown| shown.image).for_each(|image| cx.drop_image(image, None));
            }
            Some(Sheet::Photo(crop)) => Self::drop_crop(crop, cx),
            Some(Sheet::Settings { testing: true, .. }) => self.handle.tell(Command::TestMic(false)),
            _ => {}
        }
        cx.notify();
    }

    pub fn show_sheet(&mut self, sheet: Sheet, cx: &mut Context<Self>) {
        self.close_sheet(cx);
        self.sheet = Some(sheet);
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
        let login = LogIn { purpose, username, password, trouble: None, _submit: [next, submit] };
        self.show_sheet(Sheet::Account(login), cx);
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
        self.show_sheet(Sheet::Share(None), cx);
        self.handle.tell(Command::Sources);
    }

    pub fn sources_found(&mut self, sources: &[Source], cx: &mut Context<Self>) {
        let Some(Sheet::Share(shown @ None)) = &mut self.sheet else { return };
        let found = sources.iter().map(|source| {
            let picture = source.picture.as_ref();
            let picture = picture.and_then(|small| RgbaImage::from_raw(small.width, small.height, small.bgra.clone()));
            let image = picture.map(|picture| Arc::new(RenderImage::new(vec![Frame::new(picture)])));
            Preview { what: source.what, name: source.name.clone().into(), image }
        });
        *shown = Some(found.collect());
        cx.notify();
    }

    pub fn open_check(&mut self, id: EndpointId, cx: &mut Context<Self>) {
        if let Some(me) = self.me {
            self.show_sheet(Sheet::Check(id, safety(me, id)), cx);
        }
    }

    pub fn open_settings(&mut self, tab: Tab, window: &mut Window, cx: &mut Context<Self>) {
        let mine = self.people.saved.name.clone();
        let line = self.my_profile().line;
        let mut field = |hint: &'static str, text: String| {
            cx.new(|cx| {
                let mut field = TextField::new(hint, cx);
                field.set_text(text, window, cx);
                field
            })
        };
        let (name, line) = (field("Your name", mine), field("A line about you", line));
        let relay = self.people.saved.relay.as_ref().map(ToString::to_string).unwrap_or_default();
        let relay = field("https://relay.example.org", relay.trim_end_matches('/').to_owned());
        let (microphones, speakers) = (Vec::new(), Vec::new());
        self.show_sheet(Sheet::Settings { tab, name, line, relay, microphones, speakers, testing: false }, cx);
        self.handle.tell(Command::Devices);
    }

    pub fn turn_to(&mut self, to: Tab, cx: &mut Context<Self>) {
        self.fold(cx);
        #[cfg(windows)]
        {
            self.pc.picking = None;
            self.watch_keys();
        }
        #[cfg(target_os = "linux")]
        self.stop_picking();
        #[cfg(target_os = "linux")]
        if to == Tab::Shortcuts {
            self.look_up_keys(cx);
        }
        self.test_mic(false, cx);
        if let Some(Sheet::Settings { tab, .. }) = &mut self.sheet {
            *tab = to;
        }
        cx.notify();
    }

    pub fn my_profile(&self) -> Profile {
        self.me.and_then(|me| self.people.profiles.get(&me)).cloned().unwrap_or_default()
    }

    fn save_me(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Settings { name, line, .. }) = &self.sheet else { return };
        let name = name.read(cx).text().trim().to_owned();
        let line: String = line.read(cx).text().trim().chars().take(LONGEST_LINE).collect();
        let before = self.my_profile();
        if line != before.line {
            self.handle.tell(Command::Profile(Profile { line, ..before }));
        }
        if !name.is_empty() && name != self.people.saved.name {
            self.handle.tell(Command::Rename(name));
        }
        self.say("Saved.", cx);
    }

    fn keep_relay(&mut self, cx: &mut Context<Self>) {
        let Some(Sheet::Settings { relay, .. }) = &self.sheet else { return };
        let text = relay.read(cx).text().trim().to_owned();
        let relay = if text.is_empty() { Ok(None) } else { tincan_core::relay(&text).map(Some) };
        match relay {
            Ok(_) if self.people.on_call.is_some() => self.say("Hang up first. This connects you again.", cx),
            Ok(relay) => {
                self.handle.tell(Command::Relay(relay));
                self.say("Saved.", cx);
            }
            Err(error) => self.say(error.to_string(), cx),
        }
    }

    pub fn devices_found(&mut self, mics: &[Device], outs: &[Device], cx: &mut Context<Self>) {
        if let Some(Sheet::Settings { microphones, speakers, .. }) = &mut self.sheet {
            *microphones = mics.to_vec();
            *speakers = outs.to_vec();
            cx.notify();
        }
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
            Sheet::Photo(crop) => ("Your photo", self.crop(crop, cx)),
            Sheet::Settings { tab, name, line, relay, microphones, speakers, testing } => {
                let page = match tab {
                    Tab::You => self.about_me(name.clone(), line.clone(), cx),
                    Tab::Sound => self.sound(microphones, speakers, *testing, cx),
                    #[cfg(any(windows, target_os = "linux"))]
                    Tab::Shortcuts => self.shortcuts(cx),
                    Tab::Files => self.files(cx),
                    Tab::Network => self.network(relay.clone(), cx),
                    Tab::App => self.about_app(cx),
                };
                ("Settings", page)
            }
            Sheet::Details(place) => {
                (if matches!(place, Place::Peer(_)) { "Person" } else { "Group" }, self.details(*place, cx))
            }
            Sheet::Send(paths) => ("Send to", self.send_to(paths, cx)),
            Sheet::Found(finding) => ("Found", self.found_someone(finding, cx)),
            Sheet::Lists { name, .. } => ("Lists", self.lists(name.clone(), cx)),
            Sheet::Share(shown) => ("What to share", self.share_choices(shown.as_deref(), cx)),
            Sheet::Check(id, safety) => ("Is it them?", self.check(*id, *safety, cx)),
            Sheet::Gather { name, picked } => ("New group", self.gather(name.clone(), picked, cx)),
            Sheet::Add(group) => ("Add someone", self.add(*group, cx)),
            Sheet::Mood => ("Your status", self.moods(cx)),
            Sheet::Nick(id, name) => ("Nickname", self.nickname(*id, name.clone(), cx)),
            Sheet::Rename(id, name) => ("Name of the group", self.new_name(*id, name.clone(), cx)),
        };
        let tabs = match &self.sheet {
            Some(Sheet::Settings { tab, .. }) => Some(self.contents(*tab, window, cx)),
            _ => None,
        };
        let page = match &self.sheet {
            Some(Sheet::Settings { tab, .. }) => 1 + *tab as usize,
            _ => 0,
        };
        let head =
            div().flex().flex_none().items_center().justify_between().child(crate::ui::heading(heading, cx)).child(
                icon_button("close", "x", "Close", cx).on_click(cx.listener(|root, _, _, cx| root.close_sheet(cx))),
            );
        let has_tabs = tabs.is_some();
        let (above, head) = match tabs {
            Some(tabs) => {
                (Some(div().flex().flex_none().flex_col().gap(px(20.)).p(px(22.)).pb_0().child(head).child(tabs)), None)
            }
            None => (None, Some(head)),
        };
        let sheet = felt(20., cx)
            .w(px(if has_tabs { 560. } else { 500. }))
            .when(has_tabs, |el| el.h(px(640.)))
            .max_w_full()
            .max_h_full()
            .flex()
            .flex_col()
            .p(px(6.))
            .children(above)
            .child(
                div()
                    .id(("sheet", page))
                    .occlude()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(20.))
                    .p(px(22.))
                    .children(head)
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

    fn share_choices(&self, shown: Option<&[Preview]>, cx: &mut Context<Self>) -> Div {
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
        let smooth = self.people.saved.smooth;
        let style = |id: &'static str, label: &'static str, to: bool| {
            chip(id, label, smooth == to, cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Smooth(to))))
        };
        let styles = div().flex().flex_none().gap(px(6.));
        let styles = styles.child(style("sharp", "Sharp", false)).child(style("smooth", "Smooth", true));
        let text = if smooth { "Moves well, for films and games." } else { "Every letter clear, for work." };
        let pace = self.people.saved.pace.unwrap_or(if smooth { 60 } else { 30 });
        let paces = [15, 30, 60].map(|to| {
            chip(("pace", to as usize), to.to_string(), pace == to, cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Pace(to))))
        });
        let paces = div().flex().flex_none().gap(px(6.)).children(paces);
        let paced = "Fewer need less of your line and your computer. A weak line lowers them by itself.";
        let silent = self.people.saved.silent;
        let sound = CAN_OVERHEAR.then(|| {
            let sound = switch("with-sound", "Share the sound", !silent, cx)
                .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Silent(!silent))));
            row(about("Share the sound", "Of the window, or of the whole computer without the call.", cx), sound)
        });
        div()
            .flex()
            .flex_col()
            .gap(px(20.))
            .child(row(about("Picture", text, cx), styles))
            .child(row(about("Frames a second", paced, cx), paces))
            .children(sound)
            .child(acts().children(choices))
    }

    fn cue(&self, cue: Cue, cx: &mut Context<Self>) -> Div {
        let label = match cue {
            Cue::Sent => "You send something",
            Cue::Received => "You get something",
            Cue::Joined => "Someone joins your call",
            Cue::Left => "Someone leaves your call",
            Cue::On | Cue::Off => "You mute with a shortcut",
        };
        let heard = !self.people.saved.unheard.contains(&cue);
        let turn = switch(label, label, heard, cx).on_click(cx.listener(move |root, _, _, _| {
            root.handle.tell(Command::Hear(cue, !heard));
            root.handle.tell(Command::Chime(cue));
        }));
        div().flex().items_center().justify_between().gap(px(16.)).child(label).child(turn)
    }

    fn sound(&self, microphones: &[Device], speakers: &[Device], testing: bool, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let choice = &self.people.saved.choice;
        let in_call = self.people.on_call.and_then(|place| self.people.calls.get(&place)).into_iter().flatten();
        let volumes = in_call.flat_map(|id| {
            let voice = self.people.saved.volumes.get(id).copied().unwrap_or(1.);
            let film = self.people.films.get(id).copied().unwrap_or(1.);
            let film = self.screens.has(*id).then_some((*id, Kind::Film, film));
            [Some((*id, Kind::Voice, voice)), film].into_iter().flatten()
        });
        let volumes: Vec<_> = volumes.map(|(id, kind, volume)| self.volume(id, kind, volume, cx)).collect();
        let noise = switch("noise", "Quieten noise", !choice.noisy, cx).on_click(cx.listener(|root, _, _, _| {
            let choice = root.people.saved.choice.clone();
            root.handle.tell(Command::Sound(Choice { noisy: !choice.noisy, ..choice }));
        }));
        let hushed = self.people.saved.hushed;
        let sounds = switch("sounds", "Sounds", !hushed, cx)
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::Hush(!hushed))));
        let sounds =
            row(about("Sounds", "Short ones. Choose what for, and hear each when you turn it on.", cx), sounds);
        let sounds = div().flex().flex_col().gap(px(14.)).child(sounds).when(!hushed, |el| {
            let has_keys = cfg!(any(windows, target_os = "linux"));
            let each = Cue::SWITCHED.into_iter().filter(|cue| has_keys || *cue != Cue::On);
            let each: Vec<_> = each.map(|cue| self.cue(cue, cx)).collect();
            el.child(div().flex().flex_col().gap(px(10.)).pl(px(16.)).children(each))
        });
        let test = self.people.on_call.is_none().then(|| {
            let label = if testing { "Stop" } else { "Hear yourself" };
            let test = button("test-mic", label, Tone::Quiet, cx)
                .on_click(cx.listener(move |root, _, _, cx| root.test_mic(!testing, cx)));
            let text = "Speak, and hear how others hear you. Headphones work best.";
            let level = if testing { (self.level * 2.5).min(1.) } else { 0. };
            div()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(row(about("Test your microphone", text, cx), test))
                .child(sewing(level, colors.good, colors.ink.opacity(0.25)))
        });
        let choices = !cfg!(target_os = "android");
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .children(volumes)
            .when(choices, |el| {
                let microphone = choice.microphone.clone();
                let speaker = choice.speaker.clone();
                el.child(self.devices("Microphone", microphones, microphone, cx, |choice, id| choice.microphone = id))
                    .child(self.devices("Speaker", speakers, speaker, cx, |choice, id| choice.speaker = id))
            })
            .child(row(
                about(
                    "Quieten noise",
                    "Fans, keys and streets are left out of your voice. Switch it off to play music.",
                    cx,
                ),
                noise,
            ))
            .child(sounds)
            .children(test)
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn while_closed(&self, cx: &mut Context<Self>) -> Option<Div> {
        Some(self.staying(cx))
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    fn while_closed(&self, _: &mut Context<Self>) -> Option<Div> {
        None
    }

    fn version(&self, cx: &mut Context<Self>) -> Div {
        let ours = format!("Tincan {}", env!("CARGO_PKG_VERSION"));
        let news = match (&self.newer, self.coming) {
            (None, _) if self.looking => "Asking GitHub for a newer one.".to_owned(),
            (None, _) => "New versions come from GitHub.".to_owned(),
            (Some(version), None) => format!("Tincan {version} is out."),
            (Some(version), _) if self.ready.is_some() => format!("Tincan {version} is ready. {STARTS}"),
            (Some(version), Some(part)) => format!("Getting Tincan {version}: {part}%"),
        };
        let act = match (&self.newer, self.coming) {
            (None, _) => Some(
                button("check", "Check for updates", Tone::Quiet, cx)
                    .when(self.looking, |el| el.opacity(0.5))
                    .on_click(cx.listener(|root, _, _, cx| root.look_for_newer(cx))),
            ),
            (_, None) => Some(
                button("update", UPDATES, Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.get_newer(cx))),
            ),
            _ => self.ready.is_some().then(|| {
                button("begin", BEGINS, Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.use_newer(cx)))
            }),
        };
        let notes =
            button("notes", "What is new", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.show_notes(cx)));
        let colors = palette(cx);
        let bar = self
            .coming
            .filter(|_| self.ready.is_none())
            .map(|part| sewing(f32::from(part) / 100., colors.thread, colors.ink.opacity(0.35)));
        let version = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(about(ours, news, cx))
            .children(bar)
            .child(div().flex().flex_wrap().gap(px(8.)).children(act).child(notes));
        let renews = !self.people.saved.asks_first;
        let renew = RENEWS.then(|| {
            let turn = switch("renew", "Update by itself", renews, cx).on_click(cx.listener(move |root, _, _, cx| {
                root.handle.tell(Command::Renew(!renews));
                root.people.saved.asks_first = renews;
                root.renew(cx);
            }));
            let says = "Gets a new version when there is one, and uses it the next time Tincan opens.";
            row(about("Update by itself", says, cx), turn).items_start()
        });
        div().flex().flex_col().gap(px(24.)).children(renew).child(version)
    }

    fn test_mic(&mut self, on: bool, cx: &mut Context<Self>) {
        #[cfg(target_os = "android")]
        if on && !crate::android::may_record() {
            return self.say("Allow the microphone, then press it again.", cx);
        }
        if let Some(Sheet::Settings { testing, .. }) = &mut self.sheet
            && *testing != on
        {
            *testing = on;
            self.handle.tell(Command::TestMic(on));
        }
        cx.notify();
    }

    pub fn volume(&self, id: EndpointId, kind: Kind, volume: f32, cx: &mut Context<Self>) -> Div {
        let name = self.people.face(id).name;
        let (heading, key) = match kind {
            Kind::Voice => (format!("{name}'s voice"), "voice"),
            Kind::Film => (format!("What {name} shares"), "film"),
        };
        let step = |name: &'static str, label: &'static str, by: f32| {
            let key = ElementId::Name(format!("{key}-{name}-{id}").into());
            icon_button(key, name, label, cx).on_click(cx.listener(move |root, _, _, cx| {
                let volume = (volume + by).clamp(0., 2.);
                if kind == Kind::Film {
                    root.people.films.insert(id, volume);
                }
                root.handle.tell(Command::Volume(id, kind, volume));
                cx.notify();
            }))
        };
        let silence = (kind == Kind::Voice).then(|| {
            let (icon, label, by) = match volume == 0. {
                true => ("headphone-off", "Hear them again", 1.),
                false => ("headphones", "Do not hear them", -volume),
            };
            step(icon, label, by)
        });
        let steps = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.))
            .children(silence)
            .child(step("minus", "Quieter", -0.25))
            .child(
                div()
                    .w(px(52.))
                    .text_center()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{:.0}%", volume * 100.)),
            )
            .child(step("plus", "Louder", 0.25));
        let text = if volume == 0. { "You do not hear this." } else { "Only you hear the change." };
        row(about(heading, text, cx), steps)
    }

    fn devices(
        &self,
        heading: &'static str,
        devices: &[Device],
        chosen: Option<String>,
        cx: &mut Context<Self>,
        choose: fn(&mut Choice, Option<String>),
    ) -> Div {
        let colors = palette(cx);
        let usual = ("What the computer uses".to_owned(), None);
        let there = devices.iter().map(|device| (device.name.clone(), Some(device.id.clone())));
        let rows = std::iter::once(usual).chain(there).enumerate().map(|(ix, (name, id))| {
            let on = chosen == id;
            pressable(div().id((heading, ix)), name.clone(), cx)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
                .flex()
                .items_center()
                .gap(px(10.))
                .min_h(px(40.))
                .px(px(12.))
                .rounded(RADIUS)
                .when(on, |el| el.bg(colors.thread.opacity(0.18)))
                .hover(|s| s.bg(colors.ink.opacity(0.1)))
                .child(div().flex_1().min_w_0().truncate().child(name))
                .when(on, |el| el.child(icon("check", 18., colors.thread)))
                .on_click(cx.listener(move |root, _, _, _| {
                    let mut choice = root.people.saved.choice.clone();
                    choose(&mut choice, id.clone());
                    root.handle.tell(Command::Sound(choice));
                }))
        });
        let rows: Vec<_> = rows.collect();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().pb(px(4.)).font_weight(FontWeight::SEMIBOLD).child(heading))
            .children(rows)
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

    fn about_me(&self, name: Entity<TextField>, line: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let colors = palette(cx);
        let saved = &self.people.saved;
        let save = button("save", "Save", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.save_me(cx)));
        let photo = button("photo", "Choose a photo", Tone::Quiet, cx)
            .on_click(cx.listener(|root, _, _, cx| root.choose_photo(cx)));
        let bare = (!self.my_profile().photo.is_empty()).then(|| {
            button("no-photo", "Remove it", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, _| {
                root.handle.tell(Command::Profile(Profile { photo: Vec::new(), ..root.my_profile() }));
            }))
        });
        let me = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(16.))
                    .children(self.me.map(|me| patch(me, 104.)))
                    .child(acts().flex_1().min_w_0().child(photo).children(bare)),
            )
            .child(well(name, cx))
            .child(div().flex().gap(px(8.)).child(well(line, cx).flex_1().min_w_0()).child(save))
            .child(
                div()
                    .text_color(colors.soft)
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .child("Anyone who knows your username sees your name, this line and your photo."),
            );
        let account = match &saved.username {
            Some(username) => {
                let renew = button("renew", "New password", Tone::Quiet, cx)
                    .on_click(cx.listener(|root, _, window, cx| root.open_account(Purpose::Renew, window, cx)));
                let leave = button("log-out", "Log out", Tone::Quiet, cx)
                    .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::LogOut)));
                let text = "Your username. Log in with it on your other devices, and they find each other.";
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(about(format!("@{username}"), text, cx))
                    .child(acts().child(renew).child(leave))
            }
            None => {
                let enter =
                    button("log-in", "Log in", Tone::Thread, cx).on_click(cx.listener(|root, _, window, cx| {
                        root.open_account(Purpose::Enter(Account::Mine), window, cx);
                    }));
                let text = "With an account, people find you by your username from anywhere.";
                row(about("You are not logged in", text, cx), enter)
            }
        };
        div().flex().flex_col().gap(px(24.)).child(me).child(account)
    }

    fn files(&self, cx: &mut Context<Self>) -> Div {
        let rushes = switch("rushes", "Send dropped files at once", self.people.saved.rushes, cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Rush(!root.people.saved.rushes))));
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
        let lists =
            button("open-lists", "Change", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.open_lists(cx)));
        let downloads = about("Files are saved in", self.people.saved.downloads.display().to_string(), cx);
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(match cfg!(target_os = "android") {
                true => downloads,
                false => row(downloads, folder),
            })
            .when(!cfg!(target_os = "android"), |el| {
                let text = "Otherwise what you drop on a chat waits above the field until you press Enter.";
                el.child(row(about("Send dropped files at once", text, cx), rushes))
            })
            .child(row(
                about("Friend lists", "Who belongs together, and whose files are saved by themselves.", cx),
                lists,
            ))
    }

    fn network(&self, relay: Entity<TextField>, cx: &mut Context<Self>) -> Div {
        let saved = &self.people.saved;
        let online = switch("online", "Reach people anywhere", saved.online, cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Online(!root.people.saved.online))));
        let hidden = switch("hidden", "Hide on this network", saved.hidden, cx)
            .on_click(cx.listener(|root, _, _, _| root.handle.tell(Command::Hide(!root.people.saved.hidden))));
        let peeks = switch("peeks", "Show what links lead to", !saved.plain_links, cx).on_click(
            cx.listener(|root, _, _, _| root.handle.tell(Command::PlainLinks(!root.people.saved.plain_links))),
        );
        let link = button("link", "Copy", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.copy_link(cx)));
        let keep =
            button("keep-relay", "Save", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.keep_relay(cx)));
        let own = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(about("A relay of your own", RELAY, cx))
            .child(div().flex().items_center().gap(px(12.)).child(well(relay, cx).flex_1().min_w_0()).child(keep));
        div()
            .flex()
            .flex_col()
            .gap(px(24.))
            .child(row(about("Reach people anywhere", ONLINE, cx), online).items_start())
            .child(
                row(
                    about(
                        "Hide on this network",
                        "Nobody on the same network sees you by themselves. You still see them.",
                        cx,
                    ),
                    hidden,
                )
                .items_start(),
            )
            .child(row(
                about(
                    "Your link",
                    "Connects without a username. It holds your IP address, so give it only to people you trust.",
                    cx,
                ),
                link,
            ))
            .child(row(about("Show what links lead to", PEEKS, cx), peeks).items_start())
            .when(saved.online, |el| el.child(own))
    }

    fn about_app(&self, cx: &mut Context<Self>) -> Div {
        div().flex().flex_col().gap(px(24.)).children(self.while_closed(cx)).child(self.version(cx))
    }
}
