mod moves;
mod post;

use crate::{
    desk::{self, Ask, Note, Whom, is_password, is_username},
    disk::Disk,
    files::{self, End, Intake, Item, Mark, Taken},
    link::Link,
    newer,
    node::{self, Heard, Meeting, Net, Opened, Road, Signal, Welcome},
    overhear::{CAN_OVERHEAR, Overheard},
    peek::{self, Peek},
    saved::{self, Choice, Friend, Group, List, Mood, Play, Profile, Saved},
    screen::{self, Preview, SCREEN, Share, Source, Style, View, What},
    talks::{Body, Bundle, LONGEST_FILE_NAME, MOST_NAMES, Reaction, Said, Shown, Stamp, Talks, now},
    tape::{self, Recorder},
    voice::{self, Cue, Device, Kind, Listeners, Mixer, Sound},
    wire::{self, FILES, LONGEST_NAME, Message, Room},
};
use anyhow::{Context, Result, ensure};
use data_encoding::BASE64;
use futures::channel::mpsc as outward;
use iroh::{
    EndpointAddr, EndpointId, RelayUrl, SecretKey, TransportAddr,
    endpoint::{Connection, ConnectionError, RecvStream, SendStream, VarInt},
};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant, SystemTime},
};
use tokio::{
    sync::{Semaphore, mpsc, oneshot},
    task::{AbortHandle, JoinHandle},
    time::{MissedTickBehavior, interval, sleep, timeout},
};

const MOST_OFFERS: usize = 32;
const MOST_ASKING: usize = 8;
const MOST_PEEKS: usize = 4;
const AGAIN: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_millis(100);
const RINGS_FOR: Duration = Duration::from_secs(120);
const UNANSWERED: Duration = Duration::from_secs(30);
const IDLE: Duration = Duration::from_secs(60);
const MENDS_AFTER: Duration = Duration::from_secs(1);
const CHECK: Duration = Duration::from_secs(6 * 60 * 60);
const BEAT: Duration = Duration::from_millis(40);
const REDIAL: Duration = Duration::from_secs(2);
const GIVES_UP: Duration = Duration::from_secs(45);
const GLANCE: Duration = Duration::from_secs(5);
const ASLEEP: Duration = Duration::from_secs(30);
const KEPT_WITHIN: Duration = Duration::from_secs(5);
const WATCHING: Duration = Duration::from_millis(200);
const LINGERS: Duration = Duration::from_secs(10);
const GOODBYE: &[u8] = b"bye";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Place {
    Peer(EndpointId),
    Group(u64),
}

#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    Calling,
    Waiting,
    Asking,
    Open,
    Away(Option<String>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransferKey {
    pub peer: EndpointId,
    pub id: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Flow {
    Queued,
    Offered,
    Going,
    Paused,
    Waiting,
    Kept(Vec<PathBuf>),
    Declined,
    Stopped(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Transfer {
    pub key: TransferKey,
    pub place: Place,
    pub mine: bool,
    pub names: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    pub at: u64,
    pub flow: Flow,
}

impl Transfer {
    pub fn voice(&self) -> Option<Duration> {
        let [name] = &self.names[..] else { return None };
        tape::length(name).filter(|_| self.files == 1 && self.bytes <= tape::MOST_BYTES)
    }

    pub fn is_sticker(&self) -> bool {
        let [name] = &self.names[..] else { return false };
        self.files == 1 && self.bytes <= crate::sticker::LARGEST_STICKER && crate::sticker::is_sticker(name)
    }

    pub fn title(&self) -> String {
        match &self.names[..] {
            _ if self.voice().is_some() => "Voice message".into(),
            _ if self.is_sticker() => "Sticker".into(),
            [one] => one.clone(),
            [first, rest @ ..] => format!("{first} and {} more", rest.len()),
            [] => "Files".into(),
        }
    }

    fn is_small_talk(&self) -> bool {
        self.voice().is_some() || self.is_sticker()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Nearby {
    pub id: EndpointId,
    pub name: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Reach {
    #[default]
    Off,
    Trying,
    Online,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Account {
    New,
    Mine,
}

pub enum Command {
    Rename(String),
    Online(bool),
    Relay(Option<RelayUrl>),
    Retry,
    Hide(bool),
    Renew(bool),
    Mood(Mood),
    Nick(EndpointId, String),
    Enter { account: Account, name: String, password: String },
    Password(String),
    LogOut,
    Look(String),
    Find(String),
    Profile(Profile),
    Lists(Vec<List>),
    Takes(Vec<EndpointId>, bool),
    Downloads(PathBuf),
    Follow(Link),
    Meet(EndpointId),
    Admit(EndpointId, bool),
    Befriend(EndpointId),
    Unfriend(EndpointId),
    HangUp(EndpointId),
    Say(Place, String),
    Reply(Place, u64, String),
    Edit(Place, u64, String),
    Erase(Place, u64),
    React(Place, u64, Reaction, bool),
    Typing(Place),
    Clear(Place),
    Quiet(Place, bool),
    Back(Place, Option<u64>),
    Seek(Place, String),
    Send(Place, Vec<PathBuf>),
    Take(TransferKey, bool),
    Stop(TransferKey),
    Pause(TransferKey),
    Resume(TransferKey),
    Gather(String, Vec<EndpointId>),
    Add(u64, EndpointId),
    Join(u64, bool),
    Leave(u64),
    RenameGroup(u64, String),
    Call(Place),
    EndCall(Place),
    Mute(bool),
    Deafen(bool),
    Hold(bool),
    Play(Play),
    Fold(bool),
    Tuck(bool),
    Chime(Cue),
    Hush(bool),
    Hear(Cue, bool),
    Rush(bool),
    PlainLinks(bool),
    Peek(String),
    Volume(EndpointId, Kind, f32),
    Devices,
    Sound(Choice),
    TestMic(bool),
    Record(bool),
    Speak(Place),
    Listen(Option<TransferKey>),
    Sources,
    Share(Option<What>),
    Preview(Preview),
    Silent(bool),
    Smooth(bool),
    Pace(u32),
    Check,
    Update(String),
    Quit(oneshot::Sender<()>),
}

#[derive(Clone, Debug)]
pub enum Update {
    Part(u8),
    Ready(PathBuf),
    Failed(String),
}

#[derive(Clone, Debug)]
pub enum Event {
    Ready(EndpointId, Saved),
    Older { place: Place, shown: Vec<Shown>, more: bool },
    Hits { place: Place, sought: String, shown: Vec<Shown> },
    Saved(Saved),
    Link(Link),
    Reach(Reach),
    Refused(String),
    Renewed,
    Found { username: String, name: Option<String>, profile: Profile },
    Sought { name: String, exists: bool },
    Profile(EndpointId, Profile),
    Known { id: EndpointId, username: String, changed: bool },
    Nearby(Vec<Nearby>),
    Online(HashSet<EndpointId>),
    Person { id: EndpointId, name: String, standing: Standing },
    Signal(EndpointId, Signal),
    WantsFriend(EndpointId),
    Mood(EndpointId, Mood),
    Said(Said),
    Changed(Said),
    Erased(Place, u64),
    Typing(Place, EndpointId),
    Arrived { place: Place, mark: u64 },
    Cleared(Place),
    Transfer(Transfer),
    Progress(TransferKey, u64),
    Invited { group: Group, by: EndpointId },
    Call { place: Place, people: Vec<EndpointId>, mine: bool, lost: bool },
    Levels(Vec<(EndpointId, f32)>),
    Muted(EndpointId, bool),
    Recording(Option<(f32, Duration)>),
    Listening(Option<(TransferKey, f32)>),
    Devices { microphones: Vec<Device>, speakers: Vec<Device> },
    Sources(Vec<Source>),
    Sharing(Option<What>),
    Screen(EndpointId, Option<View>),
    Drawn(EndpointId),
    Peeked(String, Option<Arc<Peek>>),
    Newer(Result<Option<String>, String>),
    Update(Update),
    Problem(String),
}

pub struct Handle(mpsc::UnboundedSender<Command>);

impl Handle {
    pub fn start(folder: PathBuf, first: Saved) -> Result<(Self, outward::UnboundedReceiver<Event>)> {
        std::fs::create_dir_all(&folder).with_context(|| format!("{} could not be made", folder.display()))?;
        newer::tidy();
        let mut saved = Saved::read(&folder)?;
        if saved.name.is_empty() {
            saved = first;
        }
        let key = saved::secret(&folder)?;
        let (commands, received) = mpsc::unbounded_channel();
        let (events, shown) = outward::unbounded();
        let runtime =
            tokio::runtime::Builder::new_multi_thread().worker_threads(4).enable_all().thread_name("tincan").build()?;
        std::thread::Builder::new().name("tincan-hub".into()).spawn(move || {
            let failed = events.clone();
            if let Err(error) = runtime.block_on(run(folder, key, saved, received, events)) {
                failed.unbounded_send(Event::Problem(format!("Tincan could not use the network: {error:#}"))).ok();
            }
        })?;
        Ok((Self(commands), shown))
    }

    pub fn tell(&self, command: Command) {
        if self.0.send(command).is_err() {
            log::warn!("the network has already closed");
        }
    }

    pub fn quit(&self) -> oneshot::Receiver<()> {
        let (done, closed) = oneshot::channel();
        self.tell(Command::Quit(done));
        closed
    }
}

struct Peer {
    conn: Connection,
    name: String,
    addr: EndpointAddr,
    out: mpsc::UnboundedSender<Message>,
    mine: bool,
    open: bool,
    quiet: bool,
    road: Arc<Road>,
    last: Cell<Instant>,
    wants_friend: bool,
    asked_friend: bool,
}

struct Job {
    transfer: Transfer,
    done: Arc<AtomicU64>,
    told: u64,
    items: Arc<Vec<Item>>,
    intake: Option<Intake>,
    keeping: Option<JoinHandle<()>>,
    task: Option<AbortHandle>,
    run: u32,
    taking: u64,
    cut: Option<Instant>,
}

impl Job {
    fn new(transfer: Transfer, items: Arc<Vec<Item>>) -> Self {
        Self {
            transfer,
            done: Arc::default(),
            told: 0,
            items,
            intake: None,
            keeping: None,
            task: None,
            run: 0,
            taking: random(),
            cut: None,
        }
    }

    fn is_fetched(&self) -> bool {
        matches!(self.transfer.place, Place::Group(_)) && !self.transfer.mine
    }

    fn is_lively(&self) -> bool {
        matches!(self.transfer.flow, Flow::Offered | Flow::Going | Flow::Waiting)
    }

    fn halt(&mut self, flow: Flow) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.run += 1;
        self.cut = None;
        self.transfer.flow = flow;
    }
}

struct Call {
    place: Place,
    sound: Sound,
    muted: bool,
    deaf: bool,
    held: bool,
    share: Option<(Share, What)>,
    overheard: Option<Overheard>,
}

impl Call {
    fn is_quiet(&self) -> bool {
        self.muted || self.deaf
    }
}

struct Desk {
    asks: mpsc::UnboundedSender<Ask>,
    task: AbortHandle,
}

#[derive(Clone, Copy, PartialEq)]
enum Aim {
    Look,
    Visit,
    Connect,
}

enum News {
    Failed(EndpointId, bool, String),
    Message(EndpointId, usize, Message),
    Stream(EndpointId, u8, u64, RecvStream),
    Closed { id: EndpointId, conn: usize, why: String, on_purpose: bool },
    Gathered(Place, Result<(Vec<Item>, [u8; 32])>),
    Sent(TransferKey, u32, Result<End>),
    Taken(TransferKey, u32, End),
    Received(TransferKey, u64, Result<Taken>),
    Answering(EndpointId, Option<Meeting>, bool),
    Proven(Result<Ask>),
    Trouble(String),
    ShareEnded(Result<()>),
}

struct Hub {
    folder: PathBuf,
    key: SecretKey,
    saved: Saved,
    net: Net,
    events: outward::UnboundedSender<Event>,
    heard: mpsc::Sender<Heard>,
    news: mpsc::Sender<News>,
    peers: HashMap<EndpointId, Peer>,
    calling: HashMap<EndpointId, AbortHandle>,
    desk: Option<Desk>,
    reach: Reach,
    welcome: Welcome,
    knocks: HashMap<EndpointId, String>,
    let_in: HashSet<EndpointId>,
    sought: HashMap<Whom, (Instant, Aim)>,
    entering: Option<Ask>,
    usernames: HashMap<EndpointId, String>,
    refused: HashSet<EndpointId>,
    nearby: HashMap<EndpointId, (String, EndpointAddr)>,
    invites: HashMap<u64, Group>,
    jobs: HashMap<TransferKey, Job>,
    calls: HashMap<Place, HashSet<EndpointId>>,
    call: Option<Call>,
    test: Option<Sound>,
    recorder: Option<Recorder>,
    listening: Option<(TransferKey, Option<Sound>)>,
    ringer: Option<(Sound, Instant)>,
    mixer: Arc<Mixer>,
    listeners: Arc<Listeners>,
    disk: Disk,
    talks: Talks,
    told: HashMap<Place, Option<Stamp>>,
    due: HashMap<(u64, u64), HashSet<EndpointId>>,
    faces: HashMap<EndpointId, Profile>,
    renamed: bool,
    online: HashSet<EndpointId>,
    own: HashSet<EndpointId>,
    fond: HashSet<EndpointId>,
    wanted: HashMap<EndpointId, Instant>,
    owed: HashSet<EndpointId>,
    dropped: HashMap<EndpointId, Instant>,
    hung: Option<(EndpointId, Instant)>,
    ringing: Option<EndpointId>,
    peeking: Arc<Semaphore>,
}

async fn run(
    folder: PathBuf,
    key: SecretKey,
    saved: Saved,
    mut commands: mpsc::UnboundedReceiver<Command>,
    events: outward::UnboundedSender<Event>,
) -> Result<()> {
    let (heard, mut hears) = mpsc::channel(256);
    let (news, mut arrives) = mpsc::channel(256);
    let welcome = Welcome::default();
    let net = Net::open(key.clone(), &saved, welcome.clone(), heard.clone()).await?;
    let failed = events.clone();
    let disk = Disk::start(move |trouble| drop(failed.unbounded_send(Event::Problem(trouble))))?;
    let talks = Talks::read(&folder, disk.clone())?;
    let known =
        |(id, _): &(EndpointId, Profile)| *id == key.public() || saved.knows(*id) || saved.names.contains_key(id);
    let faces = Profile::all(&folder).into_iter().filter(known).collect();
    let mut hub = Hub {
        folder,
        key,
        saved,
        net,
        events,
        heard,
        news,
        peers: HashMap::new(),
        calling: HashMap::new(),
        desk: None,
        reach: Reach::Off,
        welcome,
        knocks: HashMap::new(),
        let_in: HashSet::new(),
        sought: HashMap::new(),
        entering: None,
        usernames: HashMap::new(),
        refused: HashSet::new(),
        nearby: HashMap::new(),
        invites: HashMap::new(),
        jobs: HashMap::new(),
        calls: HashMap::new(),
        call: None,
        test: None,
        recorder: None,
        listening: None,
        ringer: None,
        mixer: Arc::default(),
        listeners: Arc::default(),
        disk,
        talks,
        told: HashMap::new(),
        due: HashMap::new(),
        faces,
        renamed: false,
        online: HashSet::new(),
        own: HashSet::new(),
        fond: HashSet::new(),
        wanted: HashMap::new(),
        owed: HashSet::new(),
        dropped: HashMap::new(),
        hung: None,
        ringing: None,
        peeking: Arc::new(Semaphore::new(MOST_PEEKS)),
    };
    hub.keep_port();
    hub.keep();
    hub.tell(Event::Ready(hub.me(), hub.saved.clone()));
    hub.restore();
    hub.tell_past();
    hub.report();
    hub.owe_everyone();
    hub.visit_desk();
    let mut tick = interval(TICK);
    let mut again = interval(AGAIN);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut beat = interval(BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    again.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut redial = interval(REDIAL);
    redial.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut glance = interval(GLANCE);
    glance.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut check = interval(CHECK);
    check.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut awake = SystemTime::now();
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Quit(done)) => {
                    hub.close().await;
                    done.send(()).ok();
                    return Ok(());
                }
                Some(command) => hub.obey(command).await?,
                None => {
                    hub.close().await;
                    return Ok(());
                }
            },
            Some(heard) = hears.recv() => {
                hub.hear(heard);
                if std::mem::take(&mut hub.renamed) {
                    hub.reopen().await?;
                }
            }
            Some(news) = arrives.recv() => hub.learn(news),
            _ = tick.tick(), if hub.is_moving() => {
                hub.report();
                hub.mend();
            }
            _ = beat.tick(), if hub.is_loud() => {
                hub.tell_levels();
                hub.tell_tapes();
            }
            _ = redial.tick(), if !hub.dropped.is_empty() => hub.redial(),
            _ = again.tick() => {
                hub.rest();
                hub.go_on();
            }
            _ = check.tick(), if hub.saved.online => hub.look_for_newer(),
            _ = glance.tick() => {
                if std::mem::replace(&mut awake, SystemTime::now()).elapsed().is_ok_and(|gap| gap > ASLEEP) {
                    hub.net.endpoint.network_change().await;
                    hub.visit_desk();
                }
            }
        }
    }
}

impl Hub {
    fn me(&self) -> EndpointId {
        self.key.public()
    }

    fn myself(&self) -> Friend {
        Friend { name: self.saved.name.clone(), addr: self.net.endpoint.addr() }
    }

    fn tell(&self, event: Event) {
        self.events.unbounded_send(event).ok();
    }

    fn look_for_newer(&self) {
        let events = self.events.clone();
        tokio::spawn(async move {
            let newer = newer::newer().await.map_err(|error| format!("{error:#}"));
            if let Err(error) = &newer {
                log::info!("no word of a newer version: {error}");
            }
            events.unbounded_send(Event::Newer(newer)).ok();
        });
    }

    fn update(&self, version: String) {
        let (events, home) = (self.events.clone(), self.folder.clone());
        tokio::spawn(async move {
            let told = |part| drop(events.unbounded_send(Event::Update(Update::Part(part))));
            let update = match newer::fetch(&version, home, told).await {
                Ok(path) => Update::Ready(path),
                Err(error) => Update::Failed(format!("{error:#}")),
            };
            events.unbounded_send(Event::Update(update)).ok();
        });
    }

    fn peek(&self, link: String) {
        let (events, peeking) = (self.events.clone(), self.peeking.clone());
        tokio::spawn(async move {
            let Ok(_turn) = peeking.acquire().await else { return };
            let peek = peek::peek(&link).await;
            if let Err(error) = &peek {
                log::debug!("nothing to show of a link: {error:#}");
            }
            events.unbounded_send(Event::Peeked(link, peek.ok().map(Arc::new))).ok();
        });
    }

    fn problem(&self, text: impl Into<String>) {
        self.tell(Event::Problem(text.into()));
    }

    fn keep(&self) {
        let known = self.saved.known().map(Friend::id).chain(self.let_in.iter().chain(&self.own).copied());
        *self.welcome.lock().unwrap() = known.collect();
        self.saved.write(&self.folder, &self.disk);
    }

    async fn close(mut self) {
        if let Some(place) = self.call.as_ref().map(|call| call.place) {
            self.end_call(place);
            sleep(TICK).await;
        }
        let mut keeping = Vec::new();
        for (_, mut job) in self.jobs.drain() {
            if let Some(intake) = job.intake.take().filter(|_| matches!(job.transfer.place, Place::Peer(_))) {
                intake.stays.store(true, Ordering::Relaxed);
            }
            if let Some(task) = job.task {
                task.abort();
            }
            keeping.extend(job.keeping);
        }
        for kept in keeping {
            timeout(KEPT_WITHIN, kept).await.ok();
        }
        self.disk.settle();
        self.net.close().await;
    }

    fn is_moving(&self) -> bool {
        self.jobs.values().any(|job| job.transfer.flow == Flow::Going || job.cut.is_some())
    }

    fn keep_and_tell(&self) {
        self.keep();
        self.tell(Event::Saved(self.saved.clone()));
    }

    fn keep_port(&mut self) {
        self.saved.port = self.net.port();
    }

    async fn reopen(&mut self) -> Result<()> {
        for id in self.peers.keys().copied().collect::<Vec<_>>() {
            self.lose(id, None);
        }
        self.nearby.clear();
        self.tell(Event::Nearby(Vec::new()));
        self.net.endpoint.close().await;
        self.net = Net::open(self.key.clone(), &self.saved, self.welcome.clone(), self.heard.clone()).await?;
        self.keep_port();
        self.keep_and_tell();
        self.visit_desk();
        self.owe_everyone();
        self.go_on();
        Ok(())
    }

    fn visit_desk(&mut self) {
        if let Some(desk) = self.desk.take() {
            desk.task.abort();
        }
        if !self.saved.online {
            return self.reached(Reach::Off);
        }
        let (asks, asked) = mpsc::unbounded_channel();
        let task = tokio::spawn(desk::stay(self.key.clone(), asked, self.heard.clone())).abort_handle();
        self.desk = Some(Desk { asks, task });
        self.reached(Reach::Trying);
    }

    fn reached(&mut self, reach: Reach) {
        self.reach = reach;
        if reach != Reach::Online {
            self.online.clear();
            self.tell(Event::Online(HashSet::new()));
            for id in self.saved.known().map(Friend::id) {
                self.tell(Event::Mood(id, Mood::Ready));
            }
        }
        self.tell(Event::Reach(reach));
    }

    fn ask(&self, ask: Ask) {
        if let Some(desk) = self.desk.as_ref().filter(|_| self.reach == Reach::Online) {
            desk.asks.send(ask).ok();
        }
    }

    fn knock(&mut self, to: Whom, aim: Aim) {
        self.sought.retain(|_, (since, _)| since.elapsed() < RINGS_FOR);
        if self.reach == Reach::Online {
            self.sought.insert(to.clone(), (Instant::now(), aim));
            self.ask(Ask::Knock { to, look: aim != Aim::Connect });
        }
    }

    fn look_for_everyone(&mut self) {
        let me = self.me();
        let known: HashSet<_> = self.saved.known().map(Friend::id).filter(|id| *id != me).collect();
        known.into_iter().for_each(|id| self.knock(Whom::Key(id), Aim::Look));
        if let Some(name) = self.saved.username.clone() {
            self.knock(Whom::Name(name), Aim::Look);
        }
    }

    fn is_here(&self, id: EndpointId) -> bool {
        self.online.contains(&id) || self.nearby.contains_key(&id) || self.peers.get(&id).is_some_and(|peer| peer.open)
    }

    fn mark_online(&mut self, id: EndpointId) {
        if self.online.insert(id) {
            self.tell(Event::Online(self.online.clone()));
            self.owe_newcomer(id);
        }
    }

    fn owe_newcomer(&mut self, id: EndpointId) {
        let shares_group = self.saved.groups.iter().any(|group| group.has(id));
        if shares_group || (self.saved.mood != Mood::Ready && self.saved.friend(id).is_some()) {
            self.owed.insert(id);
        }
    }

    fn change_mood(&mut self, mood: Mood) {
        self.saved.mood = mood;
        self.keep_and_tell();
        self.tell_friends(Message::Mood(mood));
    }

    fn tell_friends(&mut self, message: Message) {
        let known = self.saved.friends.iter().map(Friend::id);
        for id in known.chain(self.peers.keys().copied()).collect::<HashSet<_>>() {
            let is_friend = self.saved.friend(id).is_some();
            if self.peers.get(&id).is_some_and(|peer| peer.open) {
                if is_friend || matches!(message, Message::Profile(_)) {
                    self.say(id, message.clone());
                }
            } else if is_friend && self.is_here(id) {
                self.owed.insert(id);
                self.visit(id);
            }
        }
    }

    fn is_due(&self, id: EndpointId) -> bool {
        self.wanted.contains_key(&id) || self.owed.contains(&id)
    }

    fn visit(&mut self, id: EndpointId) {
        if self.peers.contains_key(&id) {
            return;
        }
        if self.online.contains(&id) && !self.sought.get(&Whom::Key(id)).is_some_and(|(_, aim)| *aim != Aim::Look) {
            self.knock(Whom::Key(id), Aim::Visit);
        }
        if let Some((name, addr)) = self.whereabouts(id) {
            self.call(addr, name, false);
        }
    }

    fn connect(&mut self, id: EndpointId) -> bool {
        self.refused.remove(&id);
        self.admit(id);
        if self.peers.get(&id).is_some_and(|peer| peer.open) {
            self.wanted.insert(id, Instant::now());
            self.stay(id);
            return true;
        }
        let known = self.whereabouts(id);
        if known.is_none() && !self.online.contains(&id) {
            self.problem("They are not here any more.");
            return false;
        }
        self.wanted.insert(id, Instant::now());
        self.knock(Whom::Key(id), Aim::Connect);
        match known {
            Some((name, addr)) if !(addr.is_empty() && self.online.contains(&id)) => self.call(addr, name, true),
            _ => self.tell(Event::Person { id, name: self.name(id), standing: Standing::Calling }),
        }
        true
    }

    fn stay(&mut self, id: EndpointId) {
        let Some(peer) = self.peers.get_mut(&id).filter(|peer| peer.quiet) else { return };
        peer.quiet = false;
        self.say(id, Message::Stay);
        self.settled_in(id);
    }

    fn settled_in(&mut self, id: EndpointId) {
        self.wanted.insert(id, Instant::now());
        self.tell(Event::Person { id, name: self.name(id), standing: Standing::Open });
        if self.ringing.take_if(|ringing| *ringing == id).is_some() {
            self.join_call(Place::Peer(id));
        }
    }

    fn part(&mut self, id: EndpointId) {
        self.wanted.remove(&id);
        self.fond.remove(&id);
        self.drop_queued(id);
        self.ringing.take_if(|ringing| *ringing == id);
        if let Some(calling) = self.calling.remove(&id) {
            calling.abort();
        }
        if !self.peers.contains_key(&id) {
            self.tell(Event::Person { id, name: self.name(id), standing: Standing::Away(None) });
        }
    }

    fn owe_everyone(&mut self) {
        let me = self.me();
        let members = self.saved.groups.iter().flat_map(|group| &group.members).map(Friend::id);
        self.owed.extend(members.chain(self.talks.waited_for()).filter(|id| *id != me));
    }

    fn go_on(&mut self) {
        for id in self.wanted.keys().chain(&self.owed).copied().collect::<Vec<_>>() {
            self.visit(id);
        }
    }

    fn rest(&mut self) {
        let unanswered = |(whom, (since, aim)): (&Whom, &(Instant, Aim))| match whom {
            Whom::Key(id) if *aim == Aim::Connect && since.elapsed() > UNANSWERED => Some(*id),
            _ => None,
        };
        for id in self.sought.iter().filter_map(unanswered).collect::<Vec<_>>() {
            if self.online.contains(&id) && !self.peers.contains_key(&id) && !self.calling.contains_key(&id) {
                self.sought.remove(&Whom::Key(id));
                self.part(id);
                let standing = Standing::Away(Some("There was no answer.".into()));
                self.tell(Event::Person { id, name: self.name(id), standing });
            }
        }
        self.wanted.retain(|id, since| {
            if self.peers.contains_key(id) || self.jobs.iter().any(|(key, job)| key.peer == *id && job.is_lively()) {
                *since = Instant::now();
            }
            since.elapsed() < RINGS_FOR
        });
        let talking = self.call.as_ref().map(|call| self.present(call.place)).unwrap_or_default();
        let busy = |id: &EndpointId| {
            talking.contains(id)
                || self.calls.values().any(|people| people.contains(id))
                || self.jobs.iter().any(|(key, job)| key.peer == *id && job.is_lively())
        };
        let idle = |peer: &Peer| peer.quiet && peer.open && peer.last.get().elapsed() > IDLE;
        let idle: Vec<_> = self.peers.iter().filter(|(id, peer)| idle(peer) && !busy(id)).map(|(id, _)| *id).collect();
        idle.into_iter().for_each(|id| self.lose(id, None));
    }

    fn noted(&mut self, note: Note) {
        match note {
            Note::In { name, relays } => {
                self.reached(Reach::Online);
                if let Some(ours) = relays.map(|told| node::fit_ones(&told)).filter(|ours| *ours != self.saved.ours) {
                    self.saved.ours = ours.clone();
                    self.net.ours.send_replace(ours);
                    self.keep_and_tell();
                }
                if name != self.saved.username {
                    self.own.clear();
                    self.saved.username = name;
                    self.keep_and_tell();
                }
                if let Some(ask) = self.entering.take() {
                    self.ask(ask);
                } else {
                    self.compare_profile();
                }
                self.look_for_everyone();
            }
            Note::Welcome { name } => {
                self.saved.username = Some(name.clone());
                self.saved.greeted = true;
                self.saved.unpublished = false;
                self.keep_and_tell();
                self.compare_profile();
                self.knock(Whom::Name(name), Aim::Look);
            }
            Note::Published => {
                self.saved.unpublished = false;
                self.keep();
            }
            Note::Who { name, title, line, photo } => {
                let photo = BASE64.decode(photo.as_bytes()).unwrap_or_default();
                let profile = Some(Profile { line, photo }).filter(Profile::is_sound).unwrap_or_default();
                let title = title.map(|title| wire::tidy(&title));
                if self.saved.username.as_ref() != Some(&name) {
                    self.tell(Event::Found { username: name, name: title, profile });
                } else if !self.saved.unpublished {
                    match title {
                        Some(title) => self.adopt(title, profile),
                        None => self.publish(),
                    }
                }
            }
            Note::Taken { name } => {
                self.refuse(format!("@{name} is taken. Try another one, or log in if it is yours."))
            }
            Note::Wrong => self.refuse("That username and password do not go together."),
            Note::Locked => self.refuse("That was tried too often. Wait an hour and try again."),
            Note::Renewed => {
                self.forget_own();
                self.tell(Event::Renewed);
            }
            Note::Knocked { to: Whom::Name(name) } => self.tell(Event::Sought { name, exists: true }),
            Note::Nobody { to } => {
                self.sought.remove(&to);
                if let Whom::Name(name) = to {
                    self.tell(Event::Sought { name, exists: false });
                }
            }
            Note::Knock { key, name, look } => self.knocked(key, name, look),
            Note::Answered { key, name, relay, home } => self.answered(key, name, relay, home),
            Note::Gone { key } => {
                if self.online.remove(&key) {
                    self.tell(Event::Mood(key, Mood::Ready));
                    self.tell(Event::Online(self.online.clone()));
                }
            }
            Note::Settled { key } => {
                if let Some(name) = self.knocks.remove(&key) {
                    self.tell(Event::Person { id: key, name, standing: Standing::Away(None) });
                }
            }
            Note::Slower => self.problem("That was a lot at once. Wait a minute and try again."),
            Note::Shut => {
                self.reached(Reach::Trying);
                if self.entering.take().is_some() {
                    self.refuse("The server cannot be reached. Check your internet and try again.");
                }
            }
            Note::Knocked { .. } | Note::Now { .. } => {}
        }
    }

    fn compare_profile(&self) {
        match self.saved.username.clone() {
            Some(name) if !self.saved.unpublished => self.ask(Ask::Who { name }),
            _ => self.publish(),
        }
    }

    fn publish(&self) {
        if self.saved.username.is_some() {
            let Profile { line, photo } = self.faces.get(&self.me()).cloned().unwrap_or_default();
            self.ask(Ask::Profile { title: self.saved.name.clone(), line, photo: BASE64.encode(&photo) });
        }
    }

    fn adopt(&mut self, name: String, profile: Profile) {
        if self.faces.get(&self.me()).cloned().unwrap_or_default() != profile {
            self.show_face(self.me(), profile);
        }
        if self.saved.name != name {
            self.saved.name = name;
            self.renamed = true;
        }
    }

    fn show_face(&mut self, id: EndpointId, profile: Profile) {
        profile.write(&self.folder, id, &self.disk);
        self.faces.insert(id, profile.clone());
        self.tell(Event::Profile(id, profile));
    }

    fn refuse(&self, why: impl Into<String>) {
        self.tell(Event::Refused(why.into()));
    }

    fn prove(&self, name: String, password: String, ask: impl FnOnce(String, String) -> Ask + Send + 'static) {
        let news = self.news.clone();
        tokio::task::spawn_blocking(move || {
            let proven = desk::proof(&name, &password).map(|proof| ask(name, proof));
            news.blocking_send(News::Proven(proven)).ok();
        });
    }

    fn knocked(&mut self, id: EndpointId, username: Option<String>, look: bool) {
        if id == self.me() || self.refused.contains(&id) {
            return;
        }
        let username = username.filter(|name| is_username(name));
        let own = username.is_some() && username == self.saved.username;
        if self.saved.knows(id) || own {
            self.learn_username(id, username);
            if own {
                self.meet_own(id);
            }
            self.mark_online(id);
            if self.is_due(id) {
                self.visit(id);
            }
            return self.answer(id, false);
        }
        if self.let_in.contains(&id) {
            return self.answer(id, false);
        }
        let Some(username) = username.filter(|_| !look) else { return };
        if self.peers.contains_key(&id) || self.knocks.contains_key(&id) || self.knocks.len() >= MOST_ASKING {
            return;
        }
        self.knocks.insert(id, username.clone());
        self.learn_username(id, Some(username.clone()));
        self.tell(Event::Person { id, name: username, standing: Standing::Asking });
    }

    fn forget_own(&mut self) {
        let mut own = std::mem::take(&mut self.own);
        let named = self.saved.usernames.iter().filter(|(_, name)| Some(*name) == self.saved.username.as_ref());
        own.extend(named.map(|(id, _)| *id));
        self.saved.friends.retain(|friend| !own.contains(&friend.id()));
        for id in own {
            self.saved.usernames.remove(&id);
            self.let_in.remove(&id);
            self.lose(id, None);
        }
        self.keep_and_tell();
    }

    fn meet_own(&mut self, id: EndpointId) {
        if self.own.insert(id) && !self.saved.knows(id) {
            self.keep();
            if !self.peers.contains_key(&id) {
                self.tell(Event::Person { id, name: self.name(id), standing: Standing::Away(None) });
            }
        }
        self.admit(id);
    }

    fn answer(&self, id: EndpointId, settles: bool) {
        let meeting = node::meeting_point(self.net.endpoint.clone(), self.net.public.clone(), id);
        let news = self.news.clone();
        tokio::spawn(async move {
            news.send(News::Answering(id, meeting.await, settles)).await.ok();
        });
    }

    fn answered(&mut self, id: EndpointId, username: Option<String>, relay: RelayUrl, home: Option<RelayUrl>) {
        let username = username.filter(|name| is_username(name));
        let own = username.is_some() && username == self.saved.username;
        let by_name = username.clone().and_then(|name| {
            if own { self.sought.get(&Whom::Name(name)).copied() } else { self.sought.remove(&Whom::Name(name)) }
        });
        let by_key = self.sought.remove(&Whom::Key(id));
        let asked = by_key.or(by_name).filter(|(since, _)| since.elapsed() < RINGS_FOR);
        let Some((_, aim)) = asked else { return };
        if id == self.me() || !self.trusts(id, &relay) {
            return;
        }
        self.learn_username(id, username.clone());
        if own {
            self.meet_own(id);
        }
        if self.saved.knows(id) || own {
            self.mark_online(id);
        }
        if aim == Aim::Look && !self.is_due(id) {
            return;
        }
        if aim == Aim::Connect {
            self.refused.remove(&id);
            self.wanted.insert(id, Instant::now());
            if by_key.is_none() && !own {
                self.fond.insert(id);
            }
        }
        if let Some(earlier) = self.calling.remove(&id) {
            earlier.abort();
        }
        let known = self.whereabouts(id);
        let name = known.as_ref().map(|(name, _)| name.clone()).or(username).unwrap_or_default();
        let addr = known.map_or(EndpointAddr::new(id), |(_, addr)| addr);
        let addr = self.meet_at(addr, relay, home);
        self.call(addr, name, aim == Aim::Connect);
    }

    fn meet_at(&self, mut addr: EndpointAddr, public: RelayUrl, home: Option<RelayUrl>) -> EndpointAddr {
        let ours = &self.saved.ours;
        let is_old = |relay: &RelayUrl| node::is_public(relay) || ours.contains(relay);
        addr.addrs.retain(|addr| !matches!(addr, TransportAddr::Relay(relay) if is_old(relay)));
        let Some(home) = home.filter(|home| ours.contains(home)) else { return addr.with_relay_url(public) };
        let is_there = self.net.endpoint.addr().relay_urls().any(|relay| ours.contains(relay));
        let addr = addr.with_relay_url(home);
        if is_there { addr } else { addr.with_relay_url(public) }
    }

    fn learn_username(&mut self, id: EndpointId, username: Option<String>) {
        let Some(username) = username else { return };
        self.usernames.insert(id, username.clone());
        let noted = self.saved.usernames.get(&id) == Some(&username);
        let mut others = self.saved.usernames.iter().filter(|(other, name)| **other != id && **name == username);
        let own = self.saved.username.as_ref() == Some(&username);
        let changed = !noted && !own && others.any(|(other, _)| self.saved.knows(*other));
        if !changed && !noted && self.saved.knows(id) {
            self.saved.usernames.retain(|_, name| *name != username);
            self.saved.usernames.insert(id, username.clone());
            self.keep_and_tell();
        }
        self.tell(Event::Known { id, username, changed });
    }

    async fn obey(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Rename(name) => {
                self.saved.name = wire::tidy(&name);
                self.saved.unpublished = true;
                return self.reopen().await;
            }
            Command::Online(on) => {
                self.saved.greeted = true;
                if on != self.saved.online {
                    self.saved.online = on;
                    return self.reopen().await;
                }
                self.keep_and_tell();
            }
            Command::Relay(relay) if relay == self.saved.relay => {}
            Command::Relay(relay) => {
                self.saved.relay = relay;
                return self.reopen().await;
            }
            Command::Retry if self.reach == Reach::Trying => self.visit_desk(),
            Command::Retry => {}
            Command::Hide(hidden) => {
                self.saved.hidden = hidden;
                return self.reopen().await;
            }
            Command::Renew(renews) => {
                self.saved.asks_first = !renews;
                self.keep_and_tell();
            }
            Command::Mood(mood) => self.change_mood(mood),
            Command::Nick(id, nick) => {
                match wire::plain(nick.trim(), LONGEST_NAME) {
                    nick if nick.is_empty() => drop(self.saved.nicks.remove(&id)),
                    nick => drop(self.saved.nicks.insert(id, nick)),
                }
                self.keep_and_tell();
            }
            Command::Enter { name, .. } if !is_username(&name) => {
                self.refuse("A username has 3 to 20 letters, digits or _, and starts with a letter.");
            }
            Command::Enter { password, .. } | Command::Password(password) if !is_password(&password) => {
                self.refuse("A password has at least 10 characters.");
            }
            Command::Enter { account, name, password } => {
                self.prove(name, password, move |name, proof| match account {
                    Account::New => Ask::Join { name, proof },
                    Account::Mine => Ask::Enter { name, proof },
                });
                if !self.saved.online {
                    self.saved.online = true;
                    return self.reopen().await;
                }
            }
            Command::Password(password) => match self.saved.username.clone().filter(|_| self.reach == Reach::Online) {
                Some(name) => self.prove(name, password, |_, proof| Ask::Renew { proof }),
                None => self.refuse("Get online first, then change your password."),
            },
            Command::LogOut if self.reach == Reach::Online => self.ask(Ask::Leave),
            Command::LogOut => self.problem("Get online first, then log out."),
            Command::Look(name) if self.saved.username.as_ref() == Some(&name) => {
                self.knock(Whom::Name(name), Aim::Look);
                self.problem("That is you. Your other devices show up by themselves while Tincan is open on them.");
            }
            Command::Look(name) | Command::Find(name) if self.reach != Reach::Online || !is_username(&name) => {
                self.problem(match self.reach {
                    Reach::Off => "Finding a username needs the internet. Switch it on in the settings.",
                    Reach::Trying => "Tincan is still trying to get online. Try again in a moment.",
                    Reach::Online => "Usernames have 3 to 20 small letters, digits or _.",
                });
            }
            Command::Look(name) => self.ask(Ask::Who { name }),
            Command::Find(name) => self.knock(Whom::Name(name), Aim::Connect),
            Command::Profile(profile) if !profile.is_sound() => {
                self.problem("This photo or line cannot be used. Try another one.");
            }
            Command::Profile(profile) => {
                self.show_face(self.me(), profile.clone());
                self.tell_friends(Message::Profile(profile));
                self.saved.unpublished = true;
                self.keep();
                self.publish();
            }
            Command::Lists(mut lists) => {
                lists.iter_mut().for_each(|list| list.name = wire::tidy(&list.name));
                self.saved.lists = lists;
                self.keep_and_tell();
            }
            Command::Takes(ids, takes) => {
                if takes {
                    self.saved.asks.retain(|id| !ids.contains(id));
                } else {
                    self.saved.asks.extend(ids);
                }
                self.keep_and_tell();
            }
            Command::Downloads(folder) => {
                self.saved.downloads = folder;
                self.keep_and_tell();
            }
            Command::Follow(link) if link.addr.id == self.me() => self.problem("This is your own link."),
            Command::Follow(link) => {
                self.refused.remove(&link.addr.id);
                self.wanted.insert(link.addr.id, Instant::now());
                self.stay(link.addr.id);
                self.knock(Whom::Key(link.addr.id), Aim::Connect);
                self.learn_relay(&link.addr);
                self.call(link.addr, link.name, true);
            }
            Command::Meet(id) => drop(self.connect(id)),
            Command::Admit(id, true) => {
                if let Some(name) = self.knocks.remove(&id) {
                    self.tell(Event::Person { id, name, standing: Standing::Calling });
                    self.let_in.insert(id);
                    self.keep();
                    self.answer(id, true);
                }
                self.admit(id);
            }
            Command::Admit(id, false) => {
                self.refused.insert(id);
                self.let_in.remove(&id);
                self.fond.remove(&id);
                if let Some(name) = self.knocks.remove(&id) {
                    self.tell(Event::Person { id, name, standing: Standing::Away(None) });
                }
                self.say(id, Message::Decline);
                self.lose(id, None);
            }
            Command::Befriend(id) => {
                self.befriend(id);
            }
            Command::Unfriend(id) => {
                self.saved.friends.retain(|friend| friend.id() != id);
                self.saved.asks.remove(&id);
                self.saved.nicks.remove(&id);
                self.saved.lists.iter_mut().for_each(|list| list.members.retain(|member| *member != id));
                self.refused.insert(id);
                self.let_in.remove(&id);
                self.fond.remove(&id);
                if !self.saved.knows(id) {
                    self.saved.usernames.remove(&id);
                }
                self.part(id);
                self.lose(id, None);
                self.keep_and_tell();
            }
            Command::HangUp(id) => {
                self.part(id);
                self.lose(id, None);
            }
            Command::Say(place, text) => self.speak(place, Body::Text(text)),
            Command::Reply(place, to, text) => self.speak(place, Body::Reply { to, text }),
            Command::Edit(place, of, text) if self.wrote(place, of) => self.speak(place, Body::Edit { of, text }),
            Command::Erase(place, of) if self.wrote(place, of) => self.speak(place, Body::Erase { of }),
            Command::Edit(..) | Command::Erase(..) => {}
            Command::React(place, of, with, on) => self.speak(place, Body::React { of, with, on }),
            Command::Typing(place) => {
                for id in self.present(place) {
                    self.say(id, Message::Typing { room: room(place) });
                }
            }
            Command::Clear(place) => self.clear(place),
            Command::Quiet(place, quiet) => {
                if quiet {
                    self.saved.quiet.insert(place);
                } else {
                    self.saved.quiet.remove(&place);
                }
                self.keep_and_tell();
            }
            Command::Back(place, to) => self.tell_page(place, to),
            Command::Seek(place, sought) => {
                let mut shown = self.talks.seek(place, self.me(), &sought);
                self.refresh(&mut shown);
                self.tell(Event::Hits { place, sought, shown });
            }
            Command::Send(place, paths) => self.gather_for(place, move || Ok(paths)),
            Command::Take(key, yes) if self.bundle(key).is_some() => self.take_bundle(key, yes),
            Command::Take(key, yes) => self.take(key, yes),
            Command::Stop(key) if self.bundle(key).is_some() => self.stop_bundle(key),
            Command::Stop(key) => {
                self.say(key.peer, Message::Stop { id: key.id });
                self.finish(key, Flow::Stopped("You stopped it.".into()));
            }
            Command::Pause(key) => {
                let key = self.on_the_way(key);
                if self.halt(key, Flow::Paused) {
                    self.say(key.peer, Message::Pause { id: key.id });
                }
            }
            Command::Resume(key) => {
                let key = self.on_the_way(key);
                if self.present(Place::Peer(key.peer)).is_empty() {
                    self.problem("They are not connected. It goes on by itself when they are back.");
                } else {
                    self.resume(key);
                }
            }
            Command::Gather(name, ids) => self.gather(name, ids),
            Command::Add(id, person) => self.add(id, person),
            Command::Join(id, yes) => self.join(id, yes),
            Command::Leave(id) => self.leave(id),
            Command::RenameGroup(id, name) => self.rename(id, &name),
            Command::Call(place) => self.join_call(place),
            Command::EndCall(place) => self.end_call(place),
            Command::Mute(muted) => self.quieten(|call| call.muted = muted),
            Command::Deafen(deaf) => self.quieten(|call| call.deaf = deaf),
            Command::Hold(held) => self.quieten(|call| call.held = held),
            Command::Play(play) => {
                if play.push != self.saved.play.push {
                    self.quieten(|call| call.held = play.push);
                }
                self.saved.play = play;
                self.keep_and_tell();
            }
            Command::Fold(folded) => {
                self.saved.folded = folded;
                self.keep_and_tell();
            }
            Command::Tuck(tucked) => {
                self.saved.tucked = tucked;
                self.keep_and_tell();
            }
            Command::Chime(cue) => self.chime(cue),
            Command::Rush(rushes) => {
                self.saved.rushes = rushes;
                self.keep_and_tell();
            }
            Command::PlainLinks(plain) => {
                self.saved.plain_links = plain;
                self.keep_and_tell();
            }
            Command::Peek(link) => self.peek(link),
            Command::Hush(hushed) => {
                self.saved.hushed = hushed;
                self.keep_and_tell();
            }
            Command::Hear(cue, heard) => {
                match heard {
                    true => self.saved.unheard.remove(&cue.switch()),
                    false => self.saved.unheard.insert(cue.switch()),
                };
                self.keep_and_tell();
            }
            Command::Volume(id, kind, volume) => {
                self.mixer.set_volume(id, kind, volume);
                if kind == Kind::Voice {
                    self.saved.volumes.insert(id, volume);
                    self.keep_and_tell();
                }
            }
            Command::Devices => {
                let events = self.events.clone();
                tokio::task::spawn_blocking(move || {
                    let (microphones, speakers) = voice::devices();
                    events.unbounded_send(Event::Devices { microphones, speakers }).ok();
                });
            }
            Command::Sound(choice) => {
                for sound in self.call.iter().map(|call| &call.sound).chain(&self.test) {
                    sound.choose(choice.clone());
                }
                self.ringer = None;
                self.saved.choice = choice;
                self.keep_and_tell();
            }
            Command::TestMic(on) => self.test_mic(on),
            Command::Record(on) => self.record(on),
            Command::Speak(place) => {
                if let Some(recorder) = self.recorder.take() {
                    self.tell(Event::Recording(None));
                    let folder = self.folder.join("voices").join(now().to_string());
                    self.gather_for(place, move || Ok(vec![tape::keep(&folder, &recorder.stop())?]));
                }
            }
            Command::Listen(key) => self.listen(key),
            Command::Sources => {
                let events = self.events.clone();
                tokio::task::spawn_blocking(move || events.unbounded_send(Event::Sources(screen::sources())).ok());
            }
            Command::Share(what) => self.share(what),
            Command::Preview(preview) => {
                if let Some((share, _)) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
                    share.mirror(preview);
                }
            }
            Command::Silent(silent) => {
                self.saved.silent = silent;
                self.keep_and_tell();
                self.overhear();
            }
            Command::Smooth(smooth) => {
                (self.saved.smooth, self.saved.pace) = (smooth, None);
                self.restyle();
            }
            Command::Pace(pace) => {
                self.saved.pace = Some(pace);
                self.restyle();
            }
            Command::Check => self.look_for_newer(),
            Command::Update(version) => self.update(version),
            Command::Quit(_) => {}
        }
        Ok(())
    }

    fn whereabouts(&self, id: EndpointId) -> Option<(String, EndpointAddr)> {
        let known = self.saved.known().find(|person| person.id() == id);
        match (self.nearby.get(&id), known) {
            (Some((name, addr)), known) => {
                let more = known.into_iter().flat_map(|person| person.addr.addrs.iter().cloned());
                Some((name.clone(), addr.clone().with_addrs(more)))
            }
            (None, Some(person)) => Some((person.name.clone(), person.addr.clone())),
            (None, None) => None,
        }
    }

    fn trusts(&self, id: EndpointId, relay: &RelayUrl) -> bool {
        let told = [self.saved.relay.as_ref(), self.saved.relays.get(&id)];
        node::is_public(relay) || self.saved.ours.contains(relay) || told.contains(&Some(relay))
    }

    fn learn_relay(&mut self, addr: &EndpointAddr) {
        let is_theirs =
            |relay: &&RelayUrl| !node::is_public(relay) && !self.saved.ours.contains(relay) && node::is_fit(relay);
        match addr.relay_urls().find(is_theirs) {
            Some(relay) => self.saved.relays.insert(addr.id, relay.clone()),
            None => self.saved.relays.remove(&addr.id),
        };
    }

    fn call(&mut self, mut addr: EndpointAddr, name: String, loud: bool) {
        let id = addr.id;
        addr.addrs.retain(|addr| !matches!(addr, TransportAddr::Relay(relay) if !self.trusts(id, relay)));
        if self.peers.contains_key(&id) {
            return;
        }
        if loud {
            self.tell(Event::Person { id, name, standing: Standing::Calling });
        }
        if self.calling.contains_key(&id) && !loud {
            return;
        }
        let quiet = !self.wanted.contains_key(&id);
        let calling = node::call(self.net.endpoint.clone(), addr, self.saved.name.clone(), quiet);
        let (heard, news) = (self.heard.clone(), self.news.clone());
        let calling = tokio::spawn(async move {
            match calling.await {
                Ok(opened) => drop(heard.send(Heard::Opened(Box::new(opened))).await),
                Err(error) => drop(news.send(News::Failed(id, loud, format!("{error:#}"))).await),
            }
        });
        if let Some(earlier) = self.calling.insert(id, calling.abort_handle()) {
            earlier.abort();
        }
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Addr(addr) => self.tell(Event::Link(Link { name: self.saved.name.clone(), addr })),
            Heard::Near(id, name, addr) if id != self.me() => {
                let new = self.nearby.insert(id, (name, addr)).is_none();
                self.tell_nearby();
                if new {
                    self.owe_newcomer(id);
                }
                if self.is_due(id) {
                    self.visit(id);
                }
            }
            Heard::Near(..) => {}
            Heard::Far(id) => {
                self.nearby.remove(&id);
                self.tell_nearby();
            }
            Heard::Opened(opened) => self.opened(*opened),
            Heard::Desk(note) => self.noted(note),
        }
    }

    fn tell_nearby(&self) {
        let mut near: Vec<_> =
            self.nearby.iter().map(|(id, (name, _))| Nearby { id: *id, name: name.clone() }).collect();
        near.sort_by(|a, b| a.name.cmp(&b.name).then(a.id.cmp(&b.id)));
        self.tell(Event::Nearby(near));
    }

    fn opened(&mut self, opened: Opened) {
        let Opened { conn, send, recv, name, addr, mine, quiet, phone } = opened;
        let id = conn.remote_id();
        let called = self.calling.contains_key(&id);
        if mine {
            self.calling.remove(&id);
        }
        let asking = self.peers.values().filter(|peer| !peer.open && !peer.mine).count();
        let met = self.peers.get(&id).is_some_and(|old| old.mine || old.open);
        let own = self.own.contains(&id) && !self.refused.contains(&id);
        let dropped = self.dropped.contains_key(&id);
        let expected = self.saved.knows(id) || self.let_in.contains(&id) || own || called || met || dropped;
        let invited = self.invites.values().any(|group| group.has(id)) && !self.peers.contains_key(&id);
        if !mine && !expected && (quiet || self.refused.contains(&id) || asking >= MOST_ASKING || invited) {
            return conn.close(VarInt::from_u32(2), b"not now");
        }
        if let Some(old) = self.peers.get(&id) {
            let caller = |mine| if mine { self.me() } else { id };
            if old.mine != mine && old.conn.close_reason().is_none() && caller(old.mine) < caller(mine) {
                return conn.close(VarInt::from_u32(3), b"already connected");
            }
            self.hold_call(id);
            self.lose(id, None);
        }

        let (out, outgoing) = mpsc::unbounded_channel();
        tokio::spawn(write_all(send, outgoing));
        tokio::spawn(read_all(conn.clone(), recv, self.news.clone()));
        let (events, road) = (self.events.clone(), Arc::new(Road::to(&conn)));
        tokio::spawn(node::follow_path(conn.clone(), road.clone(), self.saved.ours.clone(), move |signal| {
            events.unbounded_send(Event::Signal(id, signal)).ok();
        }));
        let peer = Peer {
            conn,
            name: name.clone(),
            addr,
            out,
            mine,
            open: false,
            quiet,
            road,
            last: Cell::new(Instant::now()),
            wants_friend: false,
            asked_friend: false,
        };
        if phone {
            self.saved.phones.insert(id)
        } else {
            self.saved.phones.remove(&id)
        };
        self.peers.insert(id, peer);
        if mine {
            if !self.saved.knows(id) {
                self.tell(Event::Person { id, name, standing: Standing::Waiting });
            }
        } else if expected {
            self.admit(id);
        } else {
            self.tell(Event::Person { id, name, standing: Standing::Asking });
        }
    }

    fn admit(&mut self, id: EndpointId) {
        if self.peers.get(&id).is_some_and(|peer| !peer.mine && !peer.open) {
            self.say(id, Message::Accept);
            self.open(id);
        }
    }

    fn open(&mut self, id: EndpointId) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        peer.open = true;
        let (name, addr, quiet) = (peer.name.clone(), peer.addr.clone(), peer.quiet);
        tokio::spawn(take_streams(peer.conn.clone(), self.news.clone()));
        tokio::spawn(take_voice(peer.conn.clone(), self.mixer.clone()));
        self.learn_relay(&addr);
        if self.saved.knows(id) {
            self.saved.refresh(&name, &addr);
            self.keep_and_tell();
        } else {
            self.tell(Event::Saved(self.saved.clone()));
        }
        self.knocks.remove(&id);
        if !quiet {
            self.settled_in(id);
        } else if self.wanted.contains_key(&id) {
            self.stay(id);
        }
        if (self.fond.remove(&id) || self.own.contains(&id)) && self.saved.friend(id).is_none() {
            self.befriend(id);
        }
        let waiting = self.jobs.iter().filter(|(key, job)| key.peer == id && job.transfer.flow == Flow::Waiting);
        for key in waiting.map(|(key, _)| *key).collect::<Vec<_>>() {
            self.resume(key);
        }
        self.offer_queued(id);
        if let Some(place) =
            self.call.as_ref().map(|call| call.place).filter(|place| self.present(*place).contains(&id))
        {
            self.say(id, Message::Call { room: room(place), on: true });
        }
        self.catch_up(id);
    }

    fn lose(&mut self, id: EndpointId, why: Option<String>) {
        let Some(peer) = self.peers.remove(&id) else { return };
        let (conn, out) = (peer.conn, peer.out);
        tokio::spawn(async move {
            sleep(TICK).await;
            conn.close(VarInt::from_u32(0), GOODBYE);
            drop(out);
        });
        let keys: Vec<_> = self.jobs.keys().filter(|key| key.peer == id).copied().collect();
        for key in keys {
            let job = &self.jobs[&key];
            match job.transfer.flow {
                _ if job.is_fetched() => self.next_holder(key),
                Flow::Going | Flow::Waiting if job.transfer.place != Place::Peer(id) => {
                    self.finish(key, Flow::Stopped(format!("{} is no longer connected.", peer.name)));
                }
                Flow::Going | Flow::Waiting => drop(self.halt(key, Flow::Waiting)),
                Flow::Paused | Flow::Queued => {}
                Flow::Offered if job.transfer.mine && self.saved.knows(id) => {
                    if let Some(job) = self.jobs.get_mut(&key) {
                        job.transfer.flow = Flow::Queued;
                        let transfer = job.transfer.clone();
                        self.tell(Event::Transfer(transfer));
                    }
                }
                _ => self.finish(key, Flow::Stopped(format!("{} is no longer connected.", peer.name))),
            }
        }
        if !peer.quiet {
            self.tell(Event::Person { id, name: peer.name, standing: Standing::Away(why) });
        }
        for place in self.calls.keys().copied().collect::<Vec<_>>() {
            self.left_call(place, id);
        }
    }

    fn say(&self, id: EndpointId, message: Message) {
        if let Some(peer) = self.peers.get(&id) {
            peer.last.set(Instant::now());
            peer.out.send(message).ok();
        }
    }

    fn present(&self, place: Place) -> Vec<EndpointId> {
        let there = |id: &EndpointId| self.peers.get(id).is_some_and(|peer| peer.open);
        match place {
            Place::Peer(id) => Some(id).filter(there).into_iter().collect(),
            Place::Group(id) => {
                self.saved.group(id).iter().flat_map(|group| &group.members).map(Friend::id).filter(there).collect()
            }
        }
    }

    fn to_group(&self, id: u64, message: &Message) {
        for person in self.present(Place::Group(id)) {
            self.say(person, message.clone());
        }
    }

    fn learn(&mut self, news: News) {
        match news {
            News::Failed(id, loud, why) => {
                self.calling.remove(&id);
                if loud && !self.peers.contains_key(&id) {
                    self.part(id);
                    let name = self.whereabouts(id).map(|(name, _)| name).unwrap_or_default();
                    self.tell(Event::Person { id, name, standing: Standing::Away(Some(why)) });
                }
            }
            News::Message(id, conn, message) => {
                if self.peers.get(&id).is_some_and(|peer| peer.conn.stable_id() == conn) {
                    self.read(id, message);
                }
            }
            News::Stream(id, FILES, transfer, stream) => {
                self.start_receiving(TransferKey { peer: id, id: transfer }, stream)
            }
            News::Stream(id, SCREEN, _, stream) => self.watch(id, stream),
            News::Stream(..) => {}
            News::Closed { id, conn, why, on_purpose } => {
                if self.peers.get(&id).is_some_and(|peer| peer.conn.stable_id() == conn) {
                    log::info!("{id} left: {why}");
                    if on_purpose {
                        self.part(id);
                    } else {
                        self.hold_call(id);
                    }
                    self.lose(id, None);
                    let unfinished = |(key, job): (&TransferKey, &Job)| {
                        key.peer == id && matches!(job.transfer.flow, Flow::Queued | Flow::Waiting)
                    };
                    if !on_purpose && self.jobs.iter().any(unfinished) {
                        self.owed.insert(id);
                    }
                }
            }
            News::Gathered(place, items) => match items {
                Ok((items, digest)) => self.offer(place, items, digest),
                Err(error) => self.problem(format!("Nothing was sent. {error:#}")),
            },
            News::Sent(key, run, _) | News::Taken(key, run, _) if !self.is_run(key, run) => {}
            News::Sent(key, _, Err(error)) => {
                self.say(key.peer, Message::Stop { id: key.id });
                self.finish(key, Flow::Stopped(format!("{error:#}")));
            }
            News::Sent(key, _, Ok(End::Cut)) => {
                self.halt(key, Flow::Waiting);
            }
            News::Taken(key, _, End::Cut) => {
                if let Some(job) = self.jobs.get_mut(&key) {
                    job.task = None;
                    job.cut = Some(Instant::now());
                }
            }
            News::Sent(_, _, Ok(End::Whole)) => {}
            News::Taken(key, _, End::Whole) => {
                if let Some(job) = self.jobs.get_mut(&key) {
                    job.intake = None;
                }
            }
            News::Answering(id, Some(Meeting { home, public }), settles) => {
                let home = Some(home).filter(|home| self.saved.ours.contains(home));
                self.ask(Ask::Answer { to: id, relay: public, home, settles });
            }
            News::Answering(_, None, _) => log::warn!("no meeting point is reached"),
            News::Proven(Ok(ask)) if self.reach == Reach::Online => self.ask(ask),
            News::Proven(Ok(ask)) => self.entering = Some(ask),
            News::Proven(Err(error)) => self.refuse(format!("Your password could not be used: {error:#}")),
            News::Trouble(text) => self.problem(text),
            News::ShareEnded(ended) => {
                if let Err(error) = ended {
                    self.problem(format!("Your screen is not shared. {error:#}"));
                    self.share(None);
                }
            }
            News::Received(key, taking, _) if self.jobs.get(&key).is_none_or(|job| job.taking != taking) => {}
            News::Received(key, _, Ok(taken)) => {
                self.say(key.peer, Message::Kept { id: key.id });
                if self.jobs[&key].is_fetched() {
                    self.keep_bundle(key, taken);
                } else {
                    self.finish(key, Flow::Kept(taken.tops));
                }
            }
            News::Received(key, _, Err(error)) => {
                self.say(key.peer, Message::Stop { id: key.id });
                if self.jobs[&key].is_fetched() {
                    self.problem(format!("The files did not arrive. {error:#}"));
                    self.next_holder(key);
                } else {
                    self.finish(key, Flow::Stopped(format!("{error:#}")));
                }
            }
        }
    }

    fn read(&mut self, id: EndpointId, message: Message) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        peer.last.set(Instant::now());
        if !peer.open {
            match message {
                Message::Accept if peer.mine => self.open(id),
                Message::Decline if peer.mine => {
                    self.part(id);
                    self.lose(id, Some("They declined.".into()));
                }
                _ => {}
            }
            return;
        }
        match message {
            Message::Befriend => {
                peer.wants_friend = true;
                if self.saved.friend(id).is_none() && !self.settle_friend(id) {
                    self.tell(Event::WantsFriend(id));
                }
            }
            Message::Stay if peer.quiet => {
                peer.quiet = false;
                self.settled_in(id);
            }
            Message::Letter { room, letter, late } => self.read_letter(id, room, letter, late),
            Message::Arrived { mark } => self.arrived(id, mark),
            Message::Have { group, since, marks } => self.bring_up_to_date(id, group, since, marks),
            Message::Want { group, mark } => self.hand_out(id, group, mark),
            Message::Profile(profile) if profile.is_sound() => {
                if self.faces.get(&id) != Some(&profile) {
                    self.show_face(id, profile);
                }
            }
            Message::Muted(muted) => {
                if self.calls.values().any(|people| people.contains(&id)) {
                    self.tell(Event::Muted(id, muted));
                }
            }
            Message::Offer { id: transfer, names, files, bytes } => {
                let key = TransferKey { peer: id, id: transfer };
                let waiting = self.jobs.keys().filter(|key| key.peer == id).count();
                if self.jobs.contains_key(&key) {
                    return;
                }
                if waiting >= MOST_OFFERS {
                    return self.say(id, Message::Answer { id: transfer, yes: false });
                }
                let names = names.iter().take(MOST_NAMES).map(|name| wire::plain(name, LONGEST_FILE_NAME)).collect();
                let place = Place::Peer(id);
                let transfer =
                    Transfer { key, place, mine: false, names, files, bytes, at: now(), flow: Flow::Offered };
                let wanted = self.saved.takes(id) || self.saved.knows(id) && transfer.is_small_talk();
                self.begin(transfer, Arc::default());
                if wanted {
                    self.take(key, true);
                }
            }
            Message::Answer { id: transfer, yes } => {
                let key = TransferKey { peer: id, id: transfer };
                match self.jobs.get(&key) {
                    Some(job) if !job.transfer.mine || job.transfer.flow != Flow::Offered => {}
                    _ if yes => self.start_sending(key, 0),
                    _ => self.finish(key, Flow::Declined),
                }
            }
            Message::Stop { id: transfer } => {
                let key = TransferKey { peer: id, id: transfer };
                if self.jobs.get(&key).is_some_and(Job::is_fetched) {
                    self.next_holder(key);
                } else {
                    self.finish(key, Flow::Stopped("The other side stopped it.".into()));
                }
            }
            Message::Pause { id: transfer } => {
                let key = TransferKey { peer: id, id: transfer };
                self.halt(key, Flow::Paused);
            }
            Message::Resume { id: transfer, from } => {
                let key = TransferKey { peer: id, id: transfer };
                let Some(job) = self.jobs.get(&key) else {
                    let kept = |transfer: &Transfer| !transfer.mine && matches!(transfer.flow, Flow::Kept(_));
                    let kept = self.talks.file(key).is_some_and(kept);
                    let id = transfer;
                    return self.say(key.peer, if kept { Message::Kept { id } } else { Message::Stop { id } });
                };
                let halted = !job.transfer.flow.is_over() && (job.transfer.mine || job.intake.is_some());
                match from {
                    Some(from) if job.transfer.mine && halted => {
                        self.start_sending(key, from);
                    }
                    None if !job.transfer.mine && halted => self.resume(key),
                    _ => {}
                }
            }
            Message::Kept { id: transfer } => {
                let key = TransferKey { peer: id, id: transfer };
                if self.jobs.get(&key).is_some_and(|job| job.transfer.mine) {
                    let tops = self.jobs[&key].items.first().map(Item::top);
                    self.finish(key, Flow::Kept(tops.into_iter().collect()));
                }
            }
            Message::Invite { group } => self.invited(id, group),
            Message::Call { room, on } => {
                let Some(place) = self.place(id, room) else { return };
                if on && self.hung.take_if(|(hung, _)| *hung == id).is_some_and(|(_, at)| at.elapsed() < GIVES_UP) {
                    return self.say(id, Message::Call { room, on: false });
                }
                if on {
                    self.joined_call(place, id);
                } else {
                    self.dropped.remove(&id);
                    self.left_call(place, id);
                }
            }
            Message::Seen => {
                if let Some(share) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
                    share.0.seen_by(id);
                }
            }
            Message::Watch { picture, sound } => {
                if let Some(peer) = self.peers.get(&id) {
                    peer.road.looks.store(picture, Ordering::Relaxed);
                    peer.road.hears.store(sound, Ordering::Relaxed);
                }
            }
            Message::Left { group } => self.left(id, group),
            Message::Named { group, name, at } => self.named(id, group, &name, at),
            Message::Mood(mood) if self.saved.knows(id) => self.tell(Event::Mood(id, mood)),
            Message::Typing { room } => {
                if let Some(place) = self.place(id, room) {
                    self.tell(Event::Typing(place, id));
                }
            }
            _ => {}
        }
    }

    fn place(&self, from: EndpointId, room: Room) -> Option<Place> {
        match room {
            Room::Direct => Some(Place::Peer(from)),
            Room::Group(id) => self.saved.group(id).filter(|group| group.has(from)).map(|_| Place::Group(id)),
        }
    }

    fn befriend(&mut self, id: EndpointId) {
        if let Some(peer) = self.peers.get_mut(&id).filter(|peer| peer.open) {
            peer.asked_friend = true;
            peer.out.send(Message::Befriend).ok();
            self.settle_friend(id);
        } else {
            self.fond.insert(id);
        }
    }

    fn settle_friend(&mut self, id: EndpointId) -> bool {
        let Some(peer) = self.peers.get(&id).filter(|peer| peer.wants_friend && peer.asked_friend) else {
            return false;
        };
        let friend = Friend { name: peer.name.clone(), addr: peer.addr.clone() };
        if self.saved.friend(id).is_none() {
            self.saved.friends.push(friend);
            if let Some(username) = self.usernames.get(&id) {
                self.saved.usernames.insert(id, username.clone());
            }
            self.saved.names.remove(&id);
            self.keep_and_tell();
        }
        true
    }

    fn friend_or_peer(&self, id: EndpointId) -> Option<Friend> {
        let peer = self.peers.get(&id).filter(|peer| peer.open);
        let met = peer.map(|peer| Friend { name: peer.name.clone(), addr: peer.addr.clone() });
        met.or_else(|| self.saved.known().find(|person| person.id() == id).cloned())
    }

    fn join_call(&mut self, place: Place) {
        if self.call.as_ref().is_some_and(|call| call.place == place) {
            return;
        }
        match place {
            Place::Peer(id) if !self.is_here(id) => {
                return self.problem(format!("{} is not here right now.", self.name(id)));
            }
            Place::Peer(id) if self.peers.get(&id).is_none_or(|peer| !peer.open || peer.quiet) => {
                self.ringing = Some(id);
                if !self.connect(id) {
                    self.ringing = None;
                }
                return;
            }
            Place::Group(group) => self.visit_group(group),
            Place::Peer(_) => {}
        }
        self.ringing = None;
        if let Some(place) = self.call.as_ref().map(|call| call.place) {
            self.end_call(place);
        }
        self.test = None;
        self.hush();
        self.record(false);
        for (id, volume) in &self.saved.volumes {
            self.mixer.set_volume(*id, Kind::Voice, *volume);
        }
        match Sound::start(self.mixer.clone(), self.saved.choice.clone(), self.listeners.clone(), self.trouble()) {
            Ok(sound) => {
                let held = self.saved.play.push;
                sound.mute(held);
                self.mixer.deafen(false);
                self.call = Some(Call { place, sound, muted: false, deaf: false, held, share: None, overheard: None });
            }
            Err(error) => return self.problem(format!("The call did not start: {error:#}")),
        }
        self.tell_call(place, true);
        self.call_changed(place);
    }

    fn trouble(&self) -> impl Fn(String) + Send + use<> {
        let news = self.news.clone();
        move |text| drop(news.blocking_send(News::Trouble(text)))
    }

    fn quieten(&mut self, change: impl FnOnce(&mut Call)) {
        let Some(call) = &mut self.call else { return };
        let was_quiet = call.is_quiet();
        change(call);
        call.sound.mute(call.is_quiet() || call.held);
        self.mixer.deafen(call.deaf);
        let (place, quiet) = (call.place, call.is_quiet());
        if quiet != was_quiet {
            for id in self.calls.get(&place).into_iter().flatten() {
                self.say(*id, Message::Muted(quiet));
            }
        }
    }

    fn test_mic(&mut self, on: bool) {
        self.test = None;
        if !on || self.call.is_some() {
            return;
        }
        match Sound::echo(self.me(), self.saved.choice.clone(), self.trouble()) {
            Ok(sound) => self.test = Some(sound),
            Err(error) => self.problem(format!("Your microphone cannot be tested: {error:#}")),
        }
    }

    fn record(&mut self, on: bool) {
        if self.recorder.take().is_some() {
            self.tell(Event::Recording(None));
        }
        if !on {
            return;
        }
        if self.call.is_some() {
            return self.problem("Your microphone is in the call. Hang up to record a voice message.");
        }
        self.hush();
        match Recorder::start(self.saved.choice.clone(), self.trouble()) {
            Ok(recorder) => self.recorder = Some(recorder),
            Err(error) => self.problem(format!("Your voice cannot be recorded: {error:#}")),
        }
    }

    fn voice_path(&self, key: TransferKey) -> Option<PathBuf> {
        if let Some(job) = self.jobs.get(&key).filter(|job| job.transfer.mine) {
            return job.items.first().map(|item| item.path.clone());
        }
        if let Some(group) = self.bundle(key) {
            return self.talks.get(Place::Group(group), key.id)?.items.as_ref()?.first().map(|item| item.path.clone());
        }
        match &self.talks.file(key)?.flow {
            Flow::Kept(paths) => paths.first().cloned(),
            _ => None,
        }
    }

    fn listen(&mut self, key: Option<TransferKey>) {
        self.hush();
        let Some(key) = key else { return };
        let Some(path) = self.voice_path(key) else {
            return self.problem("This voice message is not here yet.");
        };
        let started = tape::open(&path).and_then(|packets| self.mixer.play(packets)).and_then(|()| {
            let alone = self.call.is_none();
            let speaker =
                alone.then(|| Sound::open(Some(self.mixer.clone()), None, self.saved.choice.clone(), self.trouble()));
            speaker.transpose()
        });
        match started {
            Ok(speaker) => self.listening = Some((key, speaker)),
            Err(error) => self.problem(format!("{error:#}")),
        }
    }

    fn chime(&mut self, cue: Cue) {
        let unheard = self.saved.hushed || self.saved.unheard.contains(&cue.switch());
        if unheard || self.recorder.is_some() || self.test.is_some() {
            return;
        }
        self.mixer.ring(cue);
        if self.call.is_some() || self.listening.is_some() {
            return;
        }
        if let Some((_, last)) = &mut self.ringer {
            *last = Instant::now();
            return;
        }
        let silent = |trouble: String| log::info!("no sound for a message: {trouble}");
        match Sound::open(Some(self.mixer.clone()), None, self.saved.choice.clone(), silent) {
            Ok(sound) => self.ringer = Some((sound, Instant::now())),
            Err(error) => log::info!("no sound for a message: {error:#}"),
        }
    }

    fn hush(&mut self) {
        self.ringer = None;
        self.mixer.silence();
        if self.listening.take().is_some() {
            self.tell(Event::Listening(None));
        }
    }

    fn is_loud(&self) -> bool {
        self.call.is_some()
            || self.test.is_some()
            || self.recorder.is_some()
            || self.listening.is_some()
            || self.ringer.is_some()
    }

    fn tell_tapes(&mut self) {
        self.ringer.take_if(|(_, last)| last.elapsed() > LINGERS);
        if let Some(recorder) = &self.recorder {
            self.tell(Event::Recording(Some((recorder.level(), recorder.length()))));
        }
        if let Some((key, _)) = &self.listening {
            match self.mixer.played() {
                Some(part) => self.tell(Event::Listening(Some((*key, part)))),
                None => self.hush(),
            }
        }
    }

    fn end_call(&mut self, place: Place) {
        if self.call.take_if(|call| call.place == place).is_some() {
            self.hush();
        } else if !self.calls.contains_key(&place) {
            return;
        }
        if let Place::Peer(id) = place
            && self.dropped.contains_key(&id)
        {
            self.hung = Some((id, Instant::now()));
        }
        self.dropped.clear();
        self.tell_call(place, false);
        if matches!(place, Place::Peer(_)) {
            self.calls.remove(&place);
        }
        self.call_changed(place);
    }

    fn hold_call(&mut self, id: EndpointId) {
        let with = self.call.as_ref().and_then(|call| self.calls.get(&call.place));
        if with.is_some_and(|with| with.contains(&id)) {
            self.dropped.insert(id, Instant::now());
        }
    }

    fn redial(&mut self) {
        for (id, since) in self.dropped.clone() {
            if since.elapsed() < GIVES_UP {
                self.visit(id);
            } else {
                self.dropped.remove(&id);
                self.left_call(Place::Peer(id), id);
            }
        }
    }

    fn joined_call(&mut self, place: Place, id: EndpointId) {
        self.dropped.remove(&id);
        if self.calls.entry(place).or_default().insert(id) {
            self.call_changed(place);
            if self.call.as_ref().is_some_and(|call| call.place == place && call.is_quiet()) {
                self.say(id, Message::Muted(true));
            }
        }
    }

    fn left_call(&mut self, place: Place, id: EndpointId) {
        let was_there = self.calls.get_mut(&place).is_some_and(|people| people.remove(&id));
        let ours = self.call.as_ref().is_some_and(|call| call.place == place);
        if place == Place::Peer(id) && ours && !self.dropped.contains_key(&id) {
            self.call = None;
        } else if !was_there {
            return;
        }
        self.calls.retain(|_, people| !people.is_empty());
        self.call_changed(place);
    }

    fn tell_call(&self, place: Place, on: bool) {
        for id in self.present(place) {
            self.say(id, Message::Call { room: room(place), on });
        }
    }

    fn call_changed(&self, place: Place) {
        let people: Vec<_> = self.calls.get(&place).into_iter().flatten().copied().collect();
        let ours = self.call.as_ref().map(|call| call.place);
        let with = ours.and_then(|place| self.calls.get(&place)).into_iter().flatten();
        let with: Vec<_> = with.copied().collect();
        if let Err(error) = self.mixer.listen_to(&with) {
            self.problem(format!("The call has no sound: {error:#}"));
        }
        let with = with.iter().filter_map(|id| Some((*id, self.peers.get(id)?)));
        let with = with.map(|(id, peer)| (id, peer.conn.clone(), peer.road.clone()));
        let with: Vec<_> = with.collect();
        if let Some(share) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
            share.0.show_to(&with);
        }
        self.listeners.set(with.into_iter().map(|(_, conn, road)| (conn, road)).collect());
        let lost = matches!(place, Place::Peer(id) if self.dropped.contains_key(&id));
        self.tell(Event::Call { place, people, mine: ours == Some(place), lost });
    }

    fn style(&self, what: What) -> Style {
        Style::new(self.saved.smooth || matches!(what, What::Game(_)), self.saved.pace)
    }

    fn restyle(&mut self) {
        self.keep_and_tell();
        if let Some((share, what)) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
            share.change(*what, self.style(*what));
        }
    }

    fn share(&mut self, what: Option<What>) {
        let what = what.map(|what| (what, self.style(what)));
        let (me, mut own) = (self.me(), None);
        let Some(call) = &mut self.call else { return };
        let place = call.place;
        match (what, &mut call.share) {
            (None, None) => return,
            (None, share) => *share = None,
            (Some((what, style)), Some((share, now))) => {
                share.change(what, style);
                *now = what;
            }
            (Some((what, style)), share) => {
                let (view, news, events) = (View::default(), self.news.clone(), self.events.clone());
                let drew = move || drop(events.unbounded_send(Event::Drawn(me)));
                let ended = move |ended| drop(news.blocking_send(News::ShareEnded(ended)));
                match Share::start(what, style, view.clone(), drew, ended) {
                    Ok(started) => (*share, own) = (Some((started, what)), Some(view)),
                    Err(error) => return self.problem(format!("Your screen is not shared. {error:#}")),
                }
            }
        }
        self.overhear();
        self.tell(Event::Sharing(what.map(|(what, _)| what)));
        if let Some(view) = own {
            self.tell(Event::Screen(me, Some(view)));
        }
        self.call_changed(place);
    }

    fn overhear(&mut self) {
        let (send, trouble) = (self.listeners.clone(), self.trouble());
        let Some(call) = &mut self.call else { return };
        call.overheard = None;
        let Some((_, what)) = call.share.as_ref().filter(|_| CAN_OVERHEAR && !self.saved.silent) else { return };
        let ended = move |ended: Result<()>| {
            if let Err(error) = ended {
                trouble(format!("The sound of your screen is not shared. {error:#}"));
            }
        };
        match Overheard::start(*what, send, ended) {
            Ok(overheard) => call.overheard = Some(overheard),
            Err(error) => self.problem(format!("The sound of your screen is not shared. {error:#}")),
        }
    }

    fn watch(&self, id: EndpointId, mut stream: RecvStream) {
        let with = self.call.as_ref().and_then(|call| self.calls.get(&call.place));
        let Some(peer) = self.peers.get(&id).filter(|_| with.is_some_and(|with| with.contains(&id))) else {
            stream.stop(VarInt::from_u32(0)).ok();
            return;
        };
        let (view, out, events) = (View::default(), peer.out.clone(), self.events.clone());
        let (drawn, mixer) = (events.clone(), self.mixer.clone());
        let (shown, answers) = (view.clone(), peer.road.newer.then(|| peer.out.clone()));
        self.tell(Event::Screen(id, Some(view.clone())));
        let telling = async move {
            let mut told = None;
            loop {
                let wanted @ (picture, sound) = (shown.wants_picture(), !shown.is_closed());
                if told.replace(wanted) != Some(wanted) {
                    mixer.leave_out(id, !sound);
                    if let Some(out) = &answers {
                        out.send(Message::Watch { picture, sound }).ok();
                    }
                }
                sleep(WATCHING).await;
            }
        };
        let mixer = self.mixer.clone();
        tokio::spawn(async move {
            let drew = move |fresh| {
                out.send(Message::Seen).ok();
                if fresh {
                    drawn.unbounded_send(Event::Drawn(id)).ok();
                }
            };
            tokio::select! {
                watched = screen::watch(stream, view, drew) => if let Err(error) = watched {
                    log::info!("a screen went away: {error:#}");
                },
                () = telling => {}
            }
            mixer.leave_out(id, false);
            events.unbounded_send(Event::Screen(id, None)).ok();
        });
    }

    fn tell_levels(&self) {
        let Some(sound) = self.call.as_ref().map(|call| &call.sound).or(self.test.as_ref()) else { return };
        let mut levels = self.mixer.levels();
        levels.push((self.me(), sound.level()));
        self.tell(Event::Levels(levels));
    }

    fn gather_for(&self, place: Place, find: impl FnOnce() -> Result<Vec<PathBuf>> + Send + 'static) {
        let news = self.news.clone();
        tokio::task::spawn_blocking(move || {
            let gathered = find().and_then(|paths| files::gather(&paths)).and_then(|items| {
                let digest = if matches!(place, Place::Group(_)) { files::digest(&items)? } else { [0; 32] };
                Ok((items, digest))
            });
            news.blocking_send(News::Gathered(place, gathered)).ok();
        });
    }

    fn offer(&mut self, place: Place, items: Vec<Item>, digest: [u8; 32]) {
        if items.is_empty() {
            return self.problem("There are no files in there.");
        }
        match place {
            Place::Group(_) => {
                let (files, bytes) = (items.len() as u64, items.iter().map(|item| item.size).sum());
                self.post_files(place, Bundle { names: moves::names(&items), files, bytes, digest }, items);
            }
            Place::Peer(peer) => self.send_to(peer, items),
        }
    }

    fn begin(&mut self, transfer: Transfer, items: Arc<Vec<Item>>) {
        self.keep_transfer(&transfer);
        self.tell(Event::Transfer(transfer.clone()));
        self.jobs.insert(transfer.key, Job::new(transfer, items));
    }

    fn receive(&self, key: TransferKey, job: &mut Job, mark: Mark, digest: Option<[u8; 32]>) {
        let note = digest.is_none().then(|| self.note(key));
        let into = match &job.transfer {
            transfer if transfer.voice().is_some() => self.folder.join("voices"),
            transfer if transfer.is_sticker() => self.folder.join("stuck"),
            _ => self.saved.downloads.clone(),
        };
        let (intake, writing) = files::intake(into, mark, digest, note);
        job.intake = Some(intake);
        job.transfer.flow = Flow::Going;
        let (taking, news) = (job.taking, self.news.clone());
        job.keeping = Some(tokio::spawn(async move {
            let kept = writing.await.unwrap_or_else(|error| Err(error.into()));
            news.send(News::Received(key, taking, kept)).await.ok();
        }));
    }

    fn take(&mut self, key: TransferKey, yes: bool) {
        let offered = |job: &Job| !job.transfer.mine && job.transfer.flow == Flow::Offered;
        if !self.jobs.get(&key).is_some_and(offered) {
            return;
        }
        if !yes {
            self.finish(key, Flow::Declined);
        } else if let Some(mut job) = self.jobs.remove(&key) {
            let mark = Mark::new(job.transfer.files, job.transfer.bytes);
            self.receive(key, &mut job, mark, None);
            self.tell(Event::Transfer(job.transfer.clone()));
            self.jobs.insert(key, job);
            self.keep_move(key);
        }
        self.say(key.peer, Message::Answer { id: key.id, yes });
    }

    fn start_sending(&mut self, key: TransferKey, from: u64) {
        let conn = self.peers.get(&key.peer).map(|peer| peer.conn.clone());
        let job = self.jobs.get_mut(&key).filter(|job| job.transfer.mine);
        let (Some(conn), Some(job)) = (conn, job) else { return };
        job.halt(Flow::Going);
        job.done.store(from, Ordering::Relaxed);
        let (items, done, news, run) = (job.items.clone(), job.done.clone(), self.news.clone(), job.run);
        let listeners = self.listeners.clone();
        let task = tokio::spawn(async move {
            let sent = files::send(conn, key.id, items, from, done, || listeners.struggle()).await;
            news.send(News::Sent(key, run, sent)).await.ok();
        });
        job.task = Some(task.abort_handle());
        let transfer = job.transfer.clone();
        self.tell(Event::Transfer(transfer));
        self.keep_move(key);
    }

    fn start_receiving(&mut self, key: TransferKey, mut stream: RecvStream) {
        let job = self.jobs.get_mut(&key).filter(|job| job.transfer.flow == Flow::Going && job.task.is_none());
        let Some((job, intake)) = job.and_then(|job| job.intake.clone().map(|intake| (job, intake))) else {
            stream.stop(VarInt::from_u32(0)).ok();
            return;
        };
        let (done, news, run) = (job.done.clone(), self.news.clone(), job.run);
        let task = tokio::spawn(async move {
            let end = files::receive(stream, intake, done).await;
            news.send(News::Taken(key, run, end)).await.ok();
        });
        job.task = Some(task.abort_handle());
        job.cut = None;
    }

    fn is_run(&self, key: TransferKey, run: u32) -> bool {
        self.jobs.get(&key).is_some_and(|job| job.run == run)
    }

    fn halt(&mut self, key: TransferKey, flow: Flow) -> bool {
        let moving = |job: &&mut Job| {
            let begun = matches!(job.transfer.flow, Flow::Going | Flow::Waiting | Flow::Paused);
            begun && job.transfer.flow != flow && (job.transfer.mine || job.intake.is_some())
        };
        let Some(job) = self.jobs.get_mut(&key).filter(moving) else { return false };
        job.halt(flow.clone());
        let transfer = job.transfer.clone();
        self.tell(Event::Transfer(transfer));
        self.keep_move(key);
        true
    }

    fn mend(&mut self) {
        let is_cut = |job: &Job| job.cut.is_some_and(|since| since.elapsed() > MENDS_AFTER);
        for key in self.jobs.iter().filter(|(_, job)| is_cut(job)).map(|(key, _)| *key).collect::<Vec<_>>() {
            self.halt(key, Flow::Waiting);
            self.resume(key);
        }
    }

    fn resume(&mut self, key: TransferKey) {
        let halted = |job: &&mut Job| matches!(job.transfer.flow, Flow::Paused | Flow::Waiting);
        let Some(job) = self.jobs.get_mut(&key).filter(halted) else { return };
        let Some(intake) = &job.intake else { return self.say(key.peer, Message::Resume { id: key.id, from: None }) };
        let from = intake.taken.load(Ordering::Relaxed);
        job.done.store(from, Ordering::Relaxed);
        job.halt(Flow::Going);
        let transfer = job.transfer.clone();
        self.say(key.peer, Message::Resume { id: key.id, from: Some(from) });
        self.tell(Event::Transfer(transfer));
    }

    fn finish(&mut self, key: TransferKey, flow: Flow) {
        let Some(mut job) = self.jobs.remove(&key) else { return };
        if let Some(task) = job.task {
            task.abort();
        }
        job.transfer.flow = flow;
        self.keep_transfer(&job.transfer);
        self.forget_move(key);
        self.tell(Event::Transfer(job.transfer));
    }

    fn report(&mut self) {
        for job in self.jobs.values_mut() {
            let done = job.done.load(Ordering::Relaxed).min(job.transfer.bytes);
            if done != job.told {
                job.told = done;
                self.events.unbounded_send(Event::Progress(job.transfer.key, done)).ok();
            }
        }
    }
}

fn room(place: Place) -> Room {
    match place {
        Place::Peer(_) => Room::Direct,
        Place::Group(id) => Room::Group(id),
    }
}

fn random() -> u64 {
    getrandom::u64().expect("the system has random numbers")
}

async fn write_all(mut send: SendStream, mut outgoing: mpsc::UnboundedReceiver<Message>) {
    while let Some(message) = outgoing.recv().await {
        if let Err(error) = wire::write(&mut send, &message).await {
            return log::info!("a message was not sent: {error:#}");
        }
    }
}

async fn read_all(conn: Connection, mut recv: RecvStream, news: mpsc::Sender<News>) {
    let (id, stable) = (conn.remote_id(), conn.stable_id());
    let why = loop {
        match wire::read(&mut recv).await {
            Ok(message) => drop(news.send(News::Message(id, stable, message)).await),
            Err(error) => break format!("{error:#}"),
        }
    };
    let on_purpose = matches!(
        conn.close_reason(),
        Some(ConnectionError::ApplicationClosed(end)) if end.reason == GOODBYE
    );
    conn.close(VarInt::from_u32(0), GOODBYE);
    news.send(News::Closed { id, conn: stable, why, on_purpose }).await.ok();
}

async fn take_voice(conn: Connection, mixer: Arc<Mixer>) {
    while let Ok(packet) = conn.read_datagram().await {
        mixer.hear(conn.remote_id(), &packet);
    }
}

async fn take_streams(conn: Connection, news: mpsc::Sender<News>) {
    let id = conn.remote_id();
    while let Ok(mut stream) = conn.accept_uni().await {
        let news = news.clone();
        tokio::spawn(async move {
            let head: Result<_> = async {
                let mut head = [0; 9];
                stream.read_exact(&mut head).await?;
                let (kind, about) = head.split_at(1);
                ensure!([FILES, SCREEN].contains(&kind[0]), "an unknown kind of stream");
                Ok((kind[0], u64::from_be_bytes(about.try_into()?)))
            }
            .await;
            match head {
                Ok((kind, about)) => drop(news.send(News::Stream(id, kind, about, stream)).await),
                Err(error) => log::info!("a stream was not understood: {error:#}"),
            }
        });
    }
}
