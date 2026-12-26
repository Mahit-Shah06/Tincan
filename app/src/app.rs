use crate::clock;
use crate::cord::Cords;
use crate::hunt::Hunt;
use crate::input::{FieldEvent, TextField};
use crate::linen::{Places, patch, seam, sewing, show_photo};
use crate::links::open_link;
use crate::offline::Drift;
use crate::pane::{Pane, Part};
use crate::people::{Face, People, TYPES_FOR, now};
use crate::photo::{self, Previews};
use crate::screen::{Pop, Screens};
use crate::sheet::{Close, Purpose, Sheet, Tab};
use crate::theme::{follow_system, palette};
use crate::ui::*;
use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use gpui::{prelude::*, *};
use std::{
    collections::HashMap,
    path::PathBuf,
    time::{Duration, Instant},
};
use tincan_core::{
    Account, CAN_UPDATE, Command, Cue, EndpointId, Event, Flow, Handle, Link, Mood, Place, Reach, Standing,
    TransferKey, Update, What,
};

const MISSED: u64 = 15_000;
const SETTLES: Duration = Duration::from_millis(1200);
const LATEST: &str = "https://github.com/SpreadSheets600/Tincan/releases/latest";
const NOTES: &str = "https://github.com/SpreadSheets600/Tincan/releases/tag/v";
pub const RENEWS: bool = CAN_UPDATE && cfg!(not(any(target_os = "android", debug_assertions)));
pub const UPDATES: &str = if CAN_UPDATE { "Update" } else { "Get it" };
pub const STARTS: &str = if cfg!(target_os = "android") {
    "Your phone asks whether to install it."
} else {
    "It starts when you open Tincan again."
};
pub const BEGINS: &str = if cfg!(target_os = "android") { "Install" } else { "Restart" };

#[derive(Clone, Copy, PartialEq)]
pub enum Draft {
    New,
    Reply(u64),
    Edit(u64),
}

pub struct Root {
    pub handle: Handle,
    pub home: PathBuf,
    pub side_pane: Entity<Pane>,
    pub lines_pane: Entity<Pane>,
    pub pictures_pane: Entity<Pane>,
    pub own_pane: Entity<Pane>,
    pub people: People,
    pub me: Option<EndpointId>,
    pub page: Option<Place>,
    pub places: Places,
    pub cords: Option<Entity<Cords>>,
    pub composer: Entity<TextField>,
    pub tray: Option<crate::smile::Tray>,
    pub mention: Option<crate::mention::Mention>,
    pub held: Option<TransferKey>,
    pub find_field: Entity<TextField>,
    pub sheet: Option<Sheet>,
    pub unfolded: bool,
    pub hovered: Option<EndpointId>,
    pub focus: FocusHandle,
    pub muted: bool,
    pub deaf: bool,
    #[cfg(windows)]
    pub pc: crate::pc::Pc,
    #[cfg(target_os = "linux")]
    pub keys: crate::keys::Keys,
    pub sharing: Option<What>,
    pub unseen: bool,
    pub screens: Screens,
    pub filling: bool,
    pub own_fills: bool,
    pub pops: Vec<Pop>,
    pub popped: usize,
    pub controls: bool,
    pub hiding: Task<()>,
    pub drift: Drift,
    pub level: f32,
    second: u64,
    pub list: Option<usize>,
    pub picked: Option<u64>,
    pub folding: Option<(u64, Task<()>)>,
    pub swipe: Option<crate::swipe::Swipe>,
    pub draft: Draft,
    pub previews: Previews,
    pub peeks: crate::peek::Peeks,
    pub glide: Option<crate::glide::Glide>,
    pub gaze: Option<crate::gaze::Gaze>,
    pub attached: Vec<PathBuf>,
    pub hunt: Option<Hunt>,
    pub wanted: Option<u64>,
    pub recording: Option<(f32, Duration)>,
    pub listening: Option<(TransferKey, f32)>,
    pub newer: Option<String>,
    put_off: Option<String>,
    pub looking: bool,
    pub coming: Option<u8>,
    pub ready: Option<PathBuf>,
    unasked: bool,
    typed: Option<Instant>,
    pub sure: Option<&'static str>,
    pub said: Option<SharedString>,
    silence: Task<()>,
    missed: HashMap<Place, (EndpointId, bool)>,
    settling: Task<()>,
    pub shown: Option<AnyWindowHandle>,
    pub awake: bool,
    #[cfg(target_os = "linux")]
    pub perched: bool,
    #[cfg(target_os = "linux")]
    pub waits: bool,
    #[cfg(target_os = "linux")]
    pub opening: bool,
    watching: Vec<Subscription>,
    _quitting: Subscription,
}

fn is_missed(at: u64) -> bool {
    now().saturating_sub(at) > MISSED
}

impl Root {
    pub fn new(
        home: PathBuf,
        handle: Handle,
        mut events: UnboundedReceiver<Event>,
        #[cfg(windows)] pc: crate::pc::Pc,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                let Ok(shown) = this.read_with(cx, |root, _| root.shown) else { return };
                let mut event = Some(event);
                let mut hear = |window: Option<&mut Window>, cx: &mut App| {
                    let Some(event) = event.take() else { return Ok(()) };
                    this.update(cx, |root, cx| root.hear(event, window, cx))
                };
                let heard = shown.and_then(|shown| shown.update(cx, |_, window, cx| hear(Some(window), cx)).ok());
                if heard.unwrap_or_else(|| cx.update(|cx| hear(None, cx))).is_err() {
                    return;
                }
            }
        })
        .detach();
        let composer = cx.new(|cx| TextField::long("Write something", cx));
        let find_field = cx.new(|cx| TextField::new("Friend or username", cx));
        #[cfg(windows)]
        {
            let root = cx.weak_entity();
            window.on_window_should_close(cx, move |window, cx| {
                root.update(cx, |root, cx| root.may_close(window, cx)).unwrap_or(true)
            });
            let shown = window.window_handle();
            cx.on_system_notification_response(move |_, cx| {
                shown.update(cx, |_, window, _| crate::pc::show(window)).ok();
            });
        }
        #[cfg(target_os = "linux")]
        Self::hear_keys(&home, cx);
        let quitting = cx.on_app_quit(|root, _| {
            let closed = root.handle.quit();
            async move { drop(closed.await) }
        });
        let mut root = Self {
            handle,
            home,
            side_pane: Pane::new(Part::Side, cx),
            lines_pane: Pane::new(Part::Lines, cx),
            pictures_pane: Pane::new(Part::Pictures, cx),
            own_pane: Pane::new(Part::Own, cx),
            people: People::default(),
            me: None,
            page: None,
            places: Places::default(),
            cords: None,
            composer,
            tray: None,
            mention: None,
            held: None,
            find_field,
            sheet: None,
            unfolded: false,
            hovered: None,
            focus: cx.focus_handle(),
            muted: false,
            deaf: false,
            #[cfg(windows)]
            pc,
            #[cfg(target_os = "linux")]
            keys: crate::keys::Keys::default(),
            sharing: None,
            unseen: false,
            screens: Screens::default(),
            filling: false,
            own_fills: false,
            pops: Vec::new(),
            popped: 0,
            controls: true,
            hiding: Task::ready(()),
            drift: Drift::default(),
            level: 0.,
            second: 0,
            list: None,
            picked: None,
            folding: None,
            swipe: None,
            draft: Draft::New,
            previews: Previews::default(),
            peeks: crate::peek::Peeks::default(),
            glide: None,
            gaze: None,
            attached: Vec::new(),
            hunt: None,
            wanted: None,
            recording: None,
            listening: None,
            newer: None,
            put_off: None,
            looking: false,
            coming: None,
            ready: None,
            unasked: false,
            typed: None,
            sure: None,
            said: None,
            silence: Task::ready(()),
            missed: HashMap::new(),
            settling: Task::ready(()),
            shown: None,
            awake: false,
            #[cfg(target_os = "linux")]
            perched: false,
            #[cfg(target_os = "linux")]
            waits: crate::login::starts_hidden(),
            #[cfg(target_os = "linux")]
            opening: false,
            watching: Vec::new(),
            _quitting: quitting,
        };
        root.attach(window, cx);
        #[cfg(target_os = "linux")]
        {
            if root.waits {
                window.on_next_frame(|window, _| window.minimize_window());
            }
            root.settle(cx);
        }
        root
    }

    pub fn attach(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown = Some(window.window_handle());
        #[cfg(target_os = "linux")]
        {
            self.opening = false;
        }
        self.awake = window.is_window_active();
        follow_system(window.appearance(), cx);
        self.watching = vec![
            cx.subscribe_in(&self.composer, window, |root: &mut Self, _, event, window, cx| match event {
                FieldEvent::Submitted if root.put_mention(window, cx) => cx.notify(),
                FieldEvent::Submitted => root.say_it(window, cx),
                FieldEvent::Changed => {
                    root.look_for_mention(cx);
                    root.tell_typing(cx);
                }
                FieldEvent::Steered(by) => root.steer_mention(*by, cx),
                FieldEvent::Recalled => root.edit_last(window, cx),
                FieldEvent::Pasted(item) => root.paste(item, cx),
            }),
            cx.subscribe_in(&self.find_field, window, |root: &mut Self, field, event, window, cx| {
                let text = field.read(cx).text().to_owned();
                if matches!(event, FieldEvent::Submitted) || text.trim().parse::<Link>().is_ok() {
                    root.find(&text, window, cx);
                }
                cx.notify();
            }),
            cx.observe_window_activation(window, |root, window, cx| {
                root.awake = window.is_window_active();
                if let Some(place) = root.reading() {
                    root.people.talk(place).unread = 0;
                    cx.notify();
                }
                if root.sharing.is_some() {
                    root.preview_own();
                    cx.notify();
                }
            }),
            cx.observe_window_appearance(window, |_, window, cx| {
                follow_system(window.appearance(), cx);
                cx.notify();
            }),
            cx.on_focus_lost(window, |root, window, cx| window.focus(&root.focus, cx)),
        ];
        window.focus(&self.resting(cx), cx);
    }

    fn hear(&mut self, event: Event, mut window: Option<&mut Window>, cx: &mut Context<Self>) {
        let looking_at = self.chatting().or(self.reading());
        let (before, was_on) = match &event {
            Event::Call { place, .. } => (self.people.in_room(*place), self.people.on_call == Some(*place)),
            _ => (0, false),
        };
        self.people.hear(&event, looking_at);
        match &event {
            Event::Ready(me, saved) => {
                if let Some(window) = window.filter(|_| !saved.greeted) {
                    self.open_account(Purpose::Enter(Account::New), window, cx);
                }
                self.me = Some(*me);
                self.cords = Some(cx.new(|_| Cords::new(*me, self.places.clone())));
            }
            Event::Profile(id, profile) => show_photo(*id, photo::show(&profile.photo), cx),
            Event::Person { id, standing: Standing::Open, .. } => {
                let place = Place::Peer(*id);
                if let Some(window) = window
                    && self.page.is_none()
                    && !self.people.saved.knows(*id)
                {
                    self.go(Some(place), window, cx);
                }
                let face = self.people.face(*id);
                if self.people.is_new(*id) {
                    let note = format!(
                        "This is your first time together. Open the details at the top to check that it is really {}.",
                        face.name
                    );
                    self.people.greet(place, note);
                }
                if self.page != Some(place) {
                    self.say(format!("Connected to {}", face.name), cx);
                }
            }
            Event::Person { id, standing: Standing::Away(Some(why)), .. } => {
                let name = self.people.face(*id).name;
                let hint = match self.people.saved.online {
                    true => "",
                    false => " If you are on different networks, both of you need to be online. See the settings.",
                };
                let hint = if why == "They declined." { "" } else { hint };
                self.say(format!("{name} could not be reached. {why}{hint}"), cx);
            }
            Event::Person { id, standing: Standing::Asking, .. } => {
                let name = self.people.face(*id).name;
                self.alert(format!("ask-{id}"), format!("{name} wants to connect"), "", cx);
            }
            Event::Said(said) => {
                let mine = Some(said.from) == self.me;
                let calls_me = !mine && self.mentions_me(said.place, &said.text);
                let is_heard = !mine && (calls_me || !self.people.is_quiet(said.place));
                if is_heard && is_missed(said.at) {
                    self.miss(said.place, said.from, calls_me, cx);
                } else if is_heard {
                    let name = match calls_me {
                        true => format!("{} mentioned you", self.people.face(said.from).name),
                        false => self.people.face(said.from).name,
                    };
                    self.alert(format!("text-{}", said.from), name.clone(), &said.text, cx);
                    self.pop(said.place, said.from, name, &said.text, cx);
                }
                let ids = match mine {
                    true => self.people.others(said.place).into_iter().map(|face| face.id).collect(),
                    false => vec![said.from],
                };
                if let Some(cords) = &self.cords {
                    cords.update(cx, |cords, cx| ids.iter().for_each(|id| cords.pulse(*id, mine, cx)));
                }
            }
            Event::Typing(..) => {
                cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(TYPES_FOR).await;
                    this.update(cx, |_, cx| cx.notify()).ok();
                })
                .detach();
            }
            Event::Erased(_, mark) if matches!(self.draft, Draft::Reply(of) | Draft::Edit(of) if of == *mark) => {
                self.draft = Draft::New;
            }
            Event::Transfer(transfer)
                if !transfer.mine
                    && transfer.flow == Flow::Offered
                    && !self.people.is_quiet(transfer.place)
                    && is_missed(transfer.at) =>
            {
                self.miss(transfer.place, transfer.key.peer, false, cx);
            }
            Event::Transfer(transfer)
                if !transfer.mine && transfer.flow == Flow::Offered && !self.people.is_quiet(transfer.place) =>
            {
                let name = self.people.face(transfer.key.peer).name;
                let about = match transfer.voice() {
                    Some(lasted) => clock::lasted(lasted),
                    None if transfer.is_sticker() => "Sticker".into(),
                    None => format!("{} ({})", transfer.names.join(", "), size_text(transfer.bytes)),
                };
                let title = match self.people.saved.takes(transfer.key.peer) {
                    _ if transfer.voice().is_some() => format!("{name} sent you a voice message"),
                    _ if transfer.is_sticker() => format!("{name} sent you a sticker"),
                    true => format!("{name} sends you files"),
                    false => format!("{name} wants to send you files"),
                };
                self.alert(format!("file-{}", transfer.key.id), title.clone(), &about, cx);
                self.pop(transfer.place, transfer.key.peer, title, &about, cx);
            }
            #[cfg(target_os = "android")]
            Event::Transfer(transfer) if !transfer.mine && transfer.voice().is_none() && !transfer.is_sticker() => {
                if let Flow::Kept(paths) = &transfer.flow {
                    crate::android::show(paths);
                }
            }
            Event::Call { place, people, .. } => {
                self.muted &= self.people.on_call.is_some();
                self.deaf &= self.people.on_call.is_some();
                if self.people.on_call.is_none() {
                    self.sharing = None;
                    self.screens.change_own(None, cx);
                    self.stop_filling_nothing(window.as_deref_mut(), cx);
                }
                match self.people.in_room(*place) {
                    after if was_on && after > before => self.handle.tell(Command::Chime(Cue::Joined)),
                    after if was_on && after < before => self.handle.tell(Command::Chime(Cue::Left)),
                    _ => {}
                }
                if let Some(first) =
                    people.first().filter(|_| self.people.ringing().is_some_and(|(at, _)| at == *place))
                {
                    let title = format!("{} is calling", self.people.face(*first).name);
                    self.alert("call".into(), title, "", cx);
                }
                if let (Place::Group(id), [first, ..], 0) = (*place, people.as_slice(), before)
                    && !self.people.is_quiet(*place)
                {
                    let name = self.people.face(*first).name;
                    let title = format!("{name} is in the voice room of {}", self.people.title(*place));
                    self.alert(format!("room-{id}"), title.clone(), "", cx);
                    if self.page != Some(*place) {
                        self.say(title, cx);
                    }
                }
            }
            Event::Levels(levels) => {
                if let Some(cords) = self.cords.as_ref().filter(|_| !self.in_game()) {
                    cords.update(cx, |cords, cx| cords.hum(levels, cx));
                }
                let mine = levels.iter().find(|(id, _)| Some(*id) == self.me);
                self.level = mine.map_or(0., |(_, level)| *level);
                let second = self.people.answered.map_or(0, |since| since.elapsed().as_secs());
                let ticked = std::mem::replace(&mut self.second, second) != second;
                if self.people.speaks(levels)
                    || ticked
                    || matches!(self.sheet, Some(Sheet::Settings { tab: Tab::Sound, .. }))
                {
                    cx.notify();
                }
                return;
            }
            Event::Reach(reach) => self.reached(*reach, cx),
            Event::Refused(why) => self.account_refused(why.clone(), cx),
            Event::Renewed => {
                self.account_settled(cx);
                self.say("Your password is changed. Your other devices are logged out.", cx);
            }
            Event::Saved(saved) if saved.greeted => self.logged_in(cx),
            Event::Sought { name, exists: true } if self.people.saved.username.as_ref() == Some(name) => {}
            Event::Sought { name, exists: true } => self.say(format!("@{name} is asked, if they are online."), cx),
            Event::Sought { name, .. } => self.say(format!("Nobody is called @{name}."), cx),
            Event::Found { username, name, profile } => {
                self.found(username.clone(), name.clone(), profile.clone(), cx);
            }
            Event::Devices { microphones, speakers } => self.devices_found(microphones, speakers, cx),
            Event::Sources(sources) => self.sources_found(sources, cx),
            Event::Sharing(what) => {
                (self.sharing, self.unseen) = (*what, false);
                if what.is_none() {
                    self.screens.change_own(None, cx);
                    self.stop_filling_nothing(window.as_deref_mut(), cx);
                }
                self.preview_own();
            }
            Event::Screen(id, view) if Some(*id) == self.me => self.screens.change_own(view.clone(), cx),
            Event::Screen(id, view) => {
                self.screens.change(*id, view.clone(), cx);
                self.stop_filling_nothing(window, cx);
            }
            Event::Drawn(id) if Some(*id) == self.me => return self.own_pane.update(cx, |_, cx| cx.notify()),
            Event::Drawn(_) => return self.pictures_pane.update(cx, |_, cx| cx.notify()),
            Event::Recording(tape) => {
                let goes_on = self.recording.is_some() && tape.is_some();
                self.recording = *tape;
                if goes_on {
                    return self.composer.update(cx, |_, cx| cx.notify());
                }
            }
            Event::Listening(heard) => {
                let goes_on = self.listening.is_some() && heard.is_some();
                self.listening = *heard;
                if goes_on {
                    return self.lines_pane.update(cx, |_, cx| cx.notify());
                }
            }
            Event::Hits { place, sought, shown } => self.hits(*place, sought, shown, cx),
            Event::Older { place, .. } if self.page == Some(*place) => {
                if let Some(mark) = self.wanted.take()
                    && self.people.talk(*place).place_of(mark).is_some()
                {
                    self.jump(*place, mark);
                }
            }
            Event::Peeked(link, Some(peek)) => return self.peeked(link.clone(), peek.clone(), cx),
            Event::Peeked(..) => return,
            Event::Newer(newer) => self.hear_of_newer(newer, cx),
            Event::Update(update) => self.follow_update(update, cx),
            Event::Problem(text) => self.say(text.clone(), cx),
            _ => {}
        }
        #[cfg(windows)]
        self.keep_up();
        #[cfg(target_os = "android")]
        crate::android::stay_with(&self.people, !self.screens.is_empty());
        cx.notify();
    }

    #[cfg(any(windows, target_os = "linux"))]
    pub fn tell_it_stays(&self, cx: &App) {
        cx.show_system_notification(SystemNotification {
            tag: "hidden".into(),
            title: "Tincan keeps running".into(),
            body: "Friends still reach you. Open or quit it with the icon by the clock.".into(),
            actions: Vec::new(),
        });
    }

    fn alert(&self, tag: String, title: String, body: &str, cx: &App) {
        if self.is_busy() {
            return;
        }
        let away = !self.awake && self.chatting().is_none();
        if tag != "call" && !(away && cfg!(target_os = "android")) {
            self.handle.tell(Command::Chime(Cue::Received));
        }
        if away {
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

    fn miss(&mut self, place: Place, from: EndpointId, calls_me: bool, cx: &mut Context<Self>) {
        let missed = self.missed.entry(place).or_insert((from, calls_me));
        if calls_me || !missed.1 {
            *missed = (from, calls_me);
        }
        self.settling = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SETTLES).await;
            this.update(cx, |root, cx| root.tell_missed(cx)).ok();
        });
    }

    fn tell_missed(&mut self, cx: &mut Context<Self>) {
        for (place, (from, calls_me)) in std::mem::take(&mut self.missed) {
            let unread = self.people.unread(place);
            if unread == 0 {
                continue;
            }
            let title = self.people.title(place);
            let name = self.people.face(from).name;
            let text = match unread {
                _ if calls_me => format!("{name} mentioned you"),
                1 => "1 new message".into(),
                _ => format!("{unread} new messages"),
            };
            let tag = match place {
                Place::Peer(id) => format!("missed-{id}"),
                Place::Group(id) => format!("missed-{id}"),
            };
            self.alert(tag, title, &text, cx);
            self.pop(place, from, name, &text, cx);
        }
    }

    fn reading(&self) -> Option<Place> {
        self.page.filter(|_| self.awake && !self.filling)
    }

    pub fn is_busy(&self) -> bool {
        self.people.saved.mood == Mood::Busy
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

    pub fn look_for_newer(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        self.handle.tell(Command::Check);
        cx.notify();
    }

    fn hear_of_newer(&mut self, newer: &Result<Option<String>, String>, cx: &mut Context<Self>) {
        let is_asked = std::mem::take(&mut self.looking);
        match newer {
            Ok(Some(version)) if self.coming.is_none() => {
                self.newer = Some(version.clone());
                self.renew(cx);
            }
            Ok(None) if is_asked => self.say("You have the newest Tincan.", cx),
            Err(why) if is_asked => self.say(format!("GitHub did not say whether there is a newer one: {why}"), cx),
            _ => {}
        }
    }

    pub fn show_notes(&self, cx: &App) {
        let version = self.newer.as_deref().unwrap_or(env!("CARGO_PKG_VERSION"));
        open_link(&format!("{NOTES}{version}"), cx);
    }

    pub fn renew(&mut self, cx: &mut Context<Self>) {
        if let Some(version) = self.newer.clone()
            && RENEWS
            && !self.people.saved.asks_first
            && self.coming.is_none()
        {
            self.unasked = true;
            self.fetch(version, cx);
        }
    }

    pub fn get_newer(&mut self, cx: &mut Context<Self>) {
        let Some(version) = self.newer.clone().filter(|_| self.coming.is_none()) else { return };
        if !CAN_UPDATE {
            return open_link(LATEST, cx);
        }
        self.unasked = false;
        self.put_off = None;
        self.fetch(version, cx);
    }

    fn fetch(&mut self, version: String, cx: &mut Context<Self>) {
        self.coming = Some(0);
        self.handle.tell(Command::Update(version));
        cx.notify();
    }

    fn follow_update(&mut self, update: &Update, cx: &mut Context<Self>) {
        match update {
            Update::Part(part) => self.coming = Some(*part),
            Update::Ready(path) => {
                self.coming = Some(100);
                self.ready = Some(path.clone());
                let is_writing = !self.composer.read(cx).text().is_empty();
                if !self.unasked && self.people.on_call.is_none() && !is_writing {
                    self.use_newer(cx);
                }
            }
            Update::Failed(why) if self.unasked => {
                log::info!("could not update by itself: {why}");
                self.coming = None;
            }
            Update::Failed(why) => {
                self.coming = None;
                self.say(format!("Tincan could not update itself: {why}. Get it from the page."), cx);
                open_link(LATEST, cx);
            }
        }
    }

    #[cfg(target_os = "android")]
    pub fn use_newer(&mut self, _: &mut Context<Self>) {
        if let Some(package) = &self.ready {
            crate::android::install(package);
        }
    }

    #[cfg(not(target_os = "android"))]
    pub fn use_newer(&mut self, cx: &mut Context<Self>) {
        if let Some(program) = self.ready.clone() {
            crate::AGAIN.set(program).ok();
            cx.quit();
        }
    }

    pub fn go(&mut self, page: Option<Place>, window: &mut Window, cx: &mut Context<Self>) {
        if self.page != page {
            self.drop_draft(window, cx);
            self.drop_attached();
            self.drop_tape();
            self.look_away(cx);
            self.previews.clear(cx);
            self.peeks.tidy(cx);
            self.glide = None;
        }
        if !self.find_field.read(cx).text().is_empty() {
            self.find_field.update(cx, |field, cx| field.set_text("", window, cx));
        }
        self.page = page;
        self.look_for_mention(cx);
        self.drop_tray(cx);
        self.held = None;
        self.picked = None;
        self.folding = None;
        self.hunt = None;
        self.wanted = None;
        self.close_sheet(cx);
        self.hovered = None;
        if let Some(place) = page {
            self.people.talk(place).unread = 0;
        }
        window.focus(&self.resting(cx), cx);
        cx.notify();
    }

    pub fn resting(&self, cx: &App) -> FocusHandle {
        match self.page.filter(|_| !cfg!(target_os = "android")) {
            Some(_) => self.composer.focus_handle(cx),
            None => self.focus.clone(),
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
        } else if let Some(place) = self.people.seek(&text.to_lowercase()) {
            return self.go(Some(place), window, cx);
        } else {
            self.handle.tell(Command::Look(text.trim_start_matches('@').to_lowercase()));
            if self.people.online != Reach::Online {
                return;
            }
        }
        self.find_field.update(cx, |field, cx| field.set_text("", window, cx));
    }

    pub fn say_it(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let text = self.composer.read(cx).text().trim().to_owned();
        let Some(place) = self.page else { return };
        let is_kept = self.can_write(place);
        if is_kept && !self.attached.is_empty() {
            let paths = std::mem::take(&mut self.attached);
            self.send(place, paths, cx);
        }
        if text.is_empty() {
            return cx.notify();
        }
        self.handle.tell(match self.draft {
            Draft::New => Command::Say(place, text),
            Draft::Reply(to) => Command::Reply(place, to, text),
            Draft::Edit(of) => Command::Edit(place, of, text),
        });
        if is_kept {
            if !matches!(self.draft, Draft::Edit(_)) {
                self.handle.tell(Command::Chime(Cue::Sent));
            }
            self.draft = Draft::New;
            self.typed = None;
            self.composer.update(cx, |field, cx| field.set_text("", window, cx));
        }
    }

    pub fn start_draft(&mut self, draft: Draft, window: &mut Window, cx: &mut Context<Self>) {
        self.drop_draft(window, cx);
        if let (Draft::Edit(of), Some(place)) = (draft, self.page)
            && let Some((_, text)) = self.people.talk(place).said(of)
        {
            let text = text.clone();
            self.composer.update(cx, |field, cx| field.set_text(text, window, cx));
        }
        self.draft = draft;
        self.put_away(cx);
        window.focus(&self.composer.focus_handle(cx), cx);
        cx.notify();
    }

    fn edit_last(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(place) = self.page.filter(|place| self.can_write(*place)) else { return };
        if self.draft != Draft::New || !self.attached.is_empty() {
            return;
        }
        let me = self.me;
        let last = self.people.talk(place).entries.iter().rev().find_map(|entry| match &entry.what {
            crate::people::What::Text(said, _) if me == Some(said.from) => Some(said.mark),
            _ => None,
        });
        if let Some(mark) = last {
            self.start_draft(Draft::Edit(mark), window, cx);
        }
    }

    pub fn drop_draft(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(std::mem::replace(&mut self.draft, Draft::New), Draft::Edit(_)) {
            self.composer.update(cx, |field, cx| field.set_text("", window, cx));
        }
        cx.notify();
    }

    fn tell_typing(&mut self, cx: &mut Context<Self>) {
        let Some(place) = self.page.filter(|_| !self.composer.read(cx).text().is_empty()) else { return };
        if self.typed.is_none_or(|typed| typed.elapsed() > TYPES_FOR / 2) {
            self.typed = Some(Instant::now());
            self.handle.tell(Command::Typing(place));
        }
    }

    pub fn can_wait(&self, place: Place) -> bool {
        match place {
            Place::Peer(id) => self.people.saved.knows(id),
            Place::Group(id) => self.people.saved.group(id).is_some(),
        }
    }

    pub fn can_write(&self, place: Place) -> bool {
        self.can_wait(place) || self.people.others(place).iter().any(Face::is_open)
    }

    #[cfg(windows)]
    fn chatting(&self) -> Option<Place> {
        self.pc.chatting
    }

    #[cfg(not(windows))]
    fn chatting(&self) -> Option<Place> {
        None
    }

    #[cfg(windows)]
    fn in_game(&self) -> bool {
        self.pc.game.is_some()
    }

    #[cfg(not(windows))]
    fn in_game(&self) -> bool {
        false
    }

    pub fn send(&mut self, place: Place, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.can_write(place) && !self.people.others(place).iter().any(Face::is_here) {
            let name = self.people.title(place);
            return self.say(format!("{name} is offline. Files wait only for friends."), cx);
        }
        self.handle.tell(Command::Send(place, paths));
        self.handle.tell(Command::Chime(Cue::Sent));
    }

    pub fn choose(&mut self, place: Option<Place>, folders: bool, cx: &mut Context<Self>) {
        let options =
            PathPromptOptions { files: !folders, directories: folders, multiple: true, prompt: Some("Send".into()) };
        let chosen = cx.prompt_for_paths(options);
        cx.spawn(async move |this, cx| match chosen.await {
            Ok(Ok(Some(paths))) => {
                this.update(cx, |root, cx| match place {
                    Some(place) => root.send(place, paths, cx),
                    None => root.open_send(paths, cx),
                })
                .ok();
            }
            Ok(Err(error)) => {
                this.update(cx, |root, cx| root.say(format!("Files could not be chosen: {error:#}"), cx)).ok();
            }
            _ => {}
        })
        .detach();
    }

    pub fn may_call(&mut self, place: Place, cx: &mut Context<Self>) -> bool {
        if matches!(place, Place::Peer(id) if !self.people.face(id).is_here()) {
            let name = self.people.title(place);
            self.say(format!("{name} is offline and cannot pick up."), cx);
            return false;
        }
        self.drop_tape();
        self.muted = false;
        self.deaf = false;
        true
    }

    pub fn call(&mut self, place: Place, window: &mut Window, cx: &mut Context<Self>) {
        if !self.may_call(place, cx) {
            return;
        }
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

    pub fn mute_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, label) = if self.muted { ("mic-off", "Unmute") } else { ("mic", "Mute") };
        icon_button("mute", name, label, cx)
            .aria_toggled(if self.muted { Toggled::True } else { Toggled::False })
            .when(self.muted, |el| el.bg(palette(cx).ink.opacity(0.14)))
            .on_click(cx.listener(|root, _, _, cx| root.toggle_mute(cx)))
    }

    pub fn deafen_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let (name, label) =
            if self.deaf { ("headphone-off", "Hear them again") } else { ("headphones", "Hear nobody") };
        icon_button("deafen", name, label, cx)
            .aria_toggled(if self.deaf { Toggled::True } else { Toggled::False })
            .when(self.deaf, |el| el.bg(palette(cx).ink.opacity(0.14)))
            .on_click(cx.listener(|root, _, _, cx| root.toggle_deaf(cx)))
    }

    pub fn toggle_mute(&mut self, cx: &mut Context<Self>) {
        self.muted = !self.muted;
        self.handle.tell(Command::Mute(self.muted));
        cx.notify();
    }

    pub fn toggle_deaf(&mut self, cx: &mut Context<Self>) {
        self.deaf = !self.deaf;
        self.handle.tell(Command::Deafen(self.deaf));
        cx.notify();
    }

    pub fn end_button(&self, place: Place, cx: &mut Context<Self>) -> Stateful<Div> {
        let colors = palette(cx);
        let label = match place {
            Place::Peer(_) => "End the call",
            Place::Group(_) => "Leave the voice room",
        };
        pressable(div().id("end"), label, cx)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(40.))
            .rounded(RADIUS)
            .bg(colors.thread)
            .hover(|s| s.opacity(0.88))
            .active(|s| s.opacity(0.7))
            .tooltip(move |_, cx| cx.new(|_| Tip(label)).into())
            .child(icon("phone-off", 20., colors.on_thread))
            .on_click(cx.listener(move |root, _, _, _| root.handle.tell(Command::EndCall(place))))
    }

    fn elsewhere(&self) -> Option<Place> {
        self.people.on_call.filter(|place| self.page != Some(*place))
    }

    pub fn above(&self, window: &Window) -> Pixels {
        if self.elsewhere().is_some() { Pixels::ZERO } else { edges(window).top }
    }

    fn call_elsewhere(&self, window: &Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let place = self.elsewhere()?;
        let faces = self.people.others(place);
        let back = pressable(div().id("back"), "Back to the call", cx)
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(12.))
            .rounded(RADIUS)
            .px(px(6.))
            .child(cluster(&faces, 40.))
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("On a call with {}", self.people.title(place))),
            )
            .on_click(cx.listener(move |root, _, window, cx| root.go(Some(place), window, cx)));
        let pill =
            felt(18., cx).id("elsewhere").flex().min_w_0().items_center().gap(px(14.)).p(px(10.)).child(back).child(
                div().flex().flex_none().gap(px(6.)).child(self.mute_button(cx)).child(self.end_button(place, cx)),
            );
        let centred = div().flex().flex_none().justify_center().px(px(12.)).pt(px(4.) + edges(window).top).pb(px(10.));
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
            cards.push(self.ask(
                ("ask", cards.len()),
                by,
                match self.people.on_call {
                    Some(_) => format!("{name} is calling you. Answering ends the call you are in."),
                    None => format!("{name} is calling you"),
                },
                ("Answer", "Not now", None),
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
                true => format!("{who} wants to connect from a device that is new to you. Ask them about it first."),
                false => format!("{who} wants to connect"),
            };
            let befriend = button("friend", "Let in and be friends", Tone::Quiet, cx).on_click(cx.listener(
                move |root, _, _, _| {
                    root.handle.tell(Command::Befriend(id));
                    root.handle.tell(Command::Admit(id, true));
                },
            ));
            let note = "Friends connect without asking, and save each other's files by themselves.";
            let note = div().text_size(px(13.)).line_height(px(17.)).text_color(palette(cx).soft).child(note);
            let more = div().flex().flex_col().items_start().gap(px(8.)).child(befriend).child(note);
            cards.push(self.ask(
                ("ask", cards.len()),
                id,
                text,
                ("Let in", "Not now", Some(more)),
                move |root, yes, _, _| root.handle.tell(Command::Admit(id, yes)),
                cx,
            ));
        }
        for id in self.people.wants.clone() {
            cards.push(self.ask(
                ("ask", cards.len()),
                id,
                format!(
                    "{} wants to be friends. Friends connect without asking, and save each other's files by themselves.",
                    self.people.face(id).name
                ),
                ("Be friends", "Not now", None),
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
                ("Join", "Not now", None),
                move |root, yes, _, _| {
                    root.people.invites.retain(|(group, _)| group.id != id);
                    root.handle.tell(Command::Join(id, yes));
                },
                cx,
            ));
        }
        cards.extend(self.fresh(cx));
        let wide = (window.viewport_size().width - px(24.)).min(px(380.));
        div()
            .absolute()
            .top(px(48.) + edges(window).top + self.drift_room())
            .right(px(12.))
            .w(wide)
            .flex()
            .flex_col()
            .gap(px(10.))
            .children(cards)
    }

    fn fresh(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let version = self.newer.as_ref().filter(|_| self.newer != self.put_off)?;
        let is_ready = self.ready.is_some();
        if self.unasked && self.coming.is_some() && !is_ready {
            return None;
        }
        let colors = palette(cx);
        let (heading, news) = match self.coming {
            None => (format!("Tincan {version} is out"), format!("You have {}.", env!("CARGO_PKG_VERSION"))),
            Some(_) if is_ready => (format!("Tincan {version} is ready"), STARTS.to_owned()),
            Some(part) => (format!("Getting Tincan {version}"), format!("{part}%")),
        };
        let act = match self.coming {
            None => Some(
                button("update", UPDATES, Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.get_newer(cx))),
            ),
            Some(_) => is_ready.then(|| {
                button("begin", BEGINS, Tone::Thread, cx).on_click(cx.listener(|root, _, _, cx| root.use_newer(cx)))
            }),
        };
        let bar = self
            .coming
            .filter(|_| !is_ready)
            .map(|part| sewing(f32::from(part) / 100., colors.thread, colors.ink.opacity(0.35)));
        let notes =
            button("notes", "What is new", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| root.show_notes(cx)));
        let later = button("later", "Later", Tone::Quiet, cx).on_click(cx.listener(|root, _, _, cx| {
            root.put_off = root.newer.clone();
            cx.notify();
        }));
        let card = felt(18., cx)
            .id("fresh")
            .occlude()
            .flex()
            .flex_col()
            .gap(px(14.))
            .w_full()
            .p(px(18.))
            .child(
                div()
                    .child(title(heading, 20.))
                    .child(div().mt(px(3.)).text_size(px(14.)).text_color(colors.soft).child(news)),
            )
            .children(bar)
            .child(div().flex().flex_wrap().gap(px(8.)).children(act).child(notes).child(later));
        Some(arriving("card-fresh", card).into_any_element())
    }

    fn ask(
        &self,
        id: (&'static str, usize),
        from: EndpointId,
        text: String,
        (yes, no, more): (&'static str, &'static str, Option<Div>),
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
                    )
                    .children(more),
            );
        let key = ElementId::Name(format!("card-{from}-{}", id.1).into());
        arriving(key, card).into_any_element()
    }

    fn titlebar(&self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement + use<> {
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
            .child(
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .pl(px(18.))
                    .child(title("Tincan", 17.).text_color(colors.on_tin))
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(colors.on_tin.opacity(0.7))
                            .child(env!("CARGO_PKG_VERSION")),
                    )
                    .when(self.may_have_side(window), |el| el.child(self.fold_button(colors.on_tin, cx))),
            )
            .child(handle)
            .child(control("Minimise", "minus", WindowControlArea::Min, |window| window.minimize_window()))
            .child(control(grow, "square", WindowControlArea::Max, |window| window.zoom_window()))
            .child(control("Close", "x", WindowControlArea::Close, |window| window.remove_window()))
    }
}

pub fn cluster(faces: &[Face], side: f32) -> Div {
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
        let side = self.side(window);
        let edges = edges(window);
        let below = px(if self.elsewhere().is_some() { 112. } else { 50. }) + edges.top;
        let said = self.said.clone().map(|text| {
            let toast = div()
                .relative()
                .px(px(22.))
                .py(px(14.))
                .min_w_0()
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
                } else if root.gaze.is_some() {
                    root.look_away(cx);
                } else if root.filling {
                    root.fill(false, window, cx);
                } else if root.unfolded {
                    root.fold(cx);
                } else if root.sheet.is_some() {
                    root.close_sheet(cx);
                } else if root.drop_mention(cx) {
                } else if root.tray.is_some() {
                    root.close_tray(window, cx);
                } else if root.hunt.is_some() {
                    root.end_hunt(window, cx);
                } else if root.recording.is_some() {
                    root.drop_tape();
                } else if root.draft != Draft::New {
                    root.drop_draft(window, cx);
                } else if root.sought(cx).is_some() {
                    root.go(root.page, window, cx);
                } else {
                    match root.page {
                        Some(_) => root.go(None, window, cx),
                        None => cx.propagate(),
                    }
                }
                cx.notify();
            }))
            .on_action(cx.listener(Self::search))
            .on_action(cx.listener(Self::search_here))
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
            .child(self.drift_bar(window, cx))
            .children(self.call_elsewhere(window, cx))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .children(side)
                    .child(div().relative().flex_1().min_w_0().h_full().child(page)),
            )
            .children(self.filled(window, cx))
            .children(self.gazing(window, cx))
            .children(said)
            .child(self.asks(window, cx))
            .children(sheet)
    }
}
