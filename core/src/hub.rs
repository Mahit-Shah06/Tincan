use crate::{
    desk::{self, Ask, Note, Whom, is_password, is_username},
    files::{self, End, Intake, Item},
    link::Link,
    node::{self, Heard, Net, Opened, Welcome},
    saved::{self, Friend, Group, MOST_MEMBERS, Saved},
    screen::{self, SCREEN, Share, Source, View, What},
    voice::{Mixer, Sound},
    wire::{self, FILES, LONGEST_TEXT, Message, Room},
};
use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use futures::channel::mpsc as outward;
use iroh::{
    EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, VarInt},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::{
    sync::{mpsc, oneshot},
    task::AbortHandle,
    time::{MissedTickBehavior, interval, timeout},
};

const MOST_NAMES: usize = 100;
const MOST_OFFERS: usize = 32;
const MOST_ASKING: usize = 8;
const AGAIN: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_millis(100);
const RINGS_FOR: Duration = Duration::from_secs(120);
const RELAY_WITHIN: Duration = Duration::from_secs(8);
const BEAT: Duration = Duration::from_millis(40);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct TransferKey {
    pub peer: EndpointId,
    pub id: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Flow {
    Offered,
    Going,
    Paused,
    Waiting,
    Kept(Vec<PathBuf>),
    Declined,
    Stopped(String),
}

#[derive(Clone, Debug)]
pub struct Transfer {
    pub key: TransferKey,
    pub place: Place,
    pub mine: bool,
    pub names: Vec<String>,
    pub files: u64,
    pub bytes: u64,
    pub flow: Flow,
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
    Hide(bool),
    Enter { account: Account, name: String, password: String },
    Password(String),
    LogOut,
    Find(String),
    Downloads(PathBuf),
    Follow(Link),
    Meet(EndpointId),
    Admit(EndpointId, bool),
    Befriend(EndpointId),
    Unfriend(EndpointId),
    HangUp(EndpointId),
    Say(Place, String),
    Send(Place, Vec<PathBuf>),
    Take(TransferKey, bool),
    Stop(TransferKey),
    Pause(TransferKey),
    Resume(TransferKey),
    Gather(String, Vec<EndpointId>),
    Add(u64, EndpointId),
    Join(u64, bool),
    Leave(u64),
    Call(Place),
    EndCall(Place),
    Mute(bool),
    Sources,
    Share(Option<What>),
    Quit(oneshot::Sender<()>),
}

#[derive(Clone, Debug)]
pub enum Event {
    Ready(EndpointId, Saved),
    Saved(Saved),
    Link(Link),
    Reach(Reach),
    Refused(String),
    Renewed,
    Sought { name: String, exists: bool },
    Known { id: EndpointId, username: String, changed: bool },
    Nearby(Vec<Nearby>),
    Person { id: EndpointId, name: String, standing: Standing },
    WantsFriend(EndpointId),
    Said { place: Place, from: EndpointId, text: String },
    Transfer(Transfer),
    Progress(TransferKey, u64),
    Invited { group: Group, by: EndpointId },
    Call { place: Place, people: Vec<EndpointId>, mine: bool },
    Levels(Vec<(EndpointId, f32)>),
    Sources(Vec<Source>),
    Sharing(Option<What>),
    Screen(EndpointId, Option<View>),
    Drawn(EndpointId),
    Problem(String),
}

pub struct Handle(mpsc::UnboundedSender<Command>);

impl Handle {
    pub fn start(folder: PathBuf, first: Saved) -> Result<(Self, outward::UnboundedReceiver<Event>)> {
        std::fs::create_dir_all(&folder).with_context(|| format!("{} could not be made", folder.display()))?;
        let mut saved = Saved::read(&folder)?;
        if saved.name.is_empty() {
            saved = first;
        }
        let key = saved::secret(&folder)?;
        let (commands, received) = mpsc::unbounded_channel();
        let (events, shown) = outward::unbounded();
        let runtime = tokio::runtime::Builder::new_multi_thread().enable_all().thread_name("tincan").build()?;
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
    wants_friend: bool,
    asked_friend: bool,
}

struct Job {
    transfer: Transfer,
    done: Arc<AtomicU64>,
    told: u64,
    items: Arc<Vec<Item>>,
    intake: Option<Intake>,
    task: Option<AbortHandle>,
    run: u32,
}

impl Job {
    fn halt(&mut self, flow: Flow) {
        if let Some(task) = self.task.take() {
            task.abort();
        }
        self.run += 1;
        self.transfer.flow = flow;
    }
}

struct Call {
    place: Place,
    sound: Sound,
    share: Option<(Share, What)>,
}

struct Desk {
    asks: mpsc::UnboundedSender<Ask>,
    task: AbortHandle,
}

enum News {
    Failed(EndpointId, bool, String),
    Message(EndpointId, usize, Message),
    Stream(EndpointId, u8, u64, RecvStream),
    Closed(EndpointId, usize, String),
    Gathered(Place, Result<Vec<Item>>),
    Sent(TransferKey, u32, Result<End>),
    Taken(TransferKey, u32, End),
    Received(TransferKey, Result<Vec<PathBuf>>),
    Answering(EndpointId, Option<RelayUrl>),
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
    sought: HashMap<Whom, (Instant, bool)>,
    entering: Option<Ask>,
    usernames: HashMap<EndpointId, String>,
    refused: HashSet<EndpointId>,
    nearby: HashMap<EndpointId, (String, EndpointAddr)>,
    invites: HashMap<u64, Group>,
    jobs: HashMap<TransferKey, Job>,
    calls: HashMap<Place, HashSet<EndpointId>>,
    call: Option<Call>,
    mixer: Arc<Mixer>,
    listeners: Arc<Mutex<Vec<Connection>>>,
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
        mixer: Arc::default(),
        listeners: Arc::default(),
    };
    hub.keep_port();
    hub.keep();
    hub.tell(Event::Ready(hub.me(), hub.saved.clone()));
    hub.visit_desk();
    let mut tick = interval(TICK);
    let mut again = interval(AGAIN);
    tick.set_missed_tick_behavior(MissedTickBehavior::Skip);
    let mut beat = interval(BEAT);
    beat.set_missed_tick_behavior(MissedTickBehavior::Skip);
    again.set_missed_tick_behavior(MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Quit(done)) => {
                    hub.net.close().await;
                    done.send(()).ok();
                    return Ok(());
                }
                Some(command) => hub.obey(command).await?,
                None => {
                    hub.net.close().await;
                    return Ok(());
                }
            },
            Some(heard) = hears.recv() => hub.hear(heard),
            Some(news) = arrives.recv() => hub.learn(news),
            _ = tick.tick() => hub.report(),
            _ = beat.tick(), if hub.call.is_some() => hub.tell_levels(),
            _ = again.tick() => hub.call_known(),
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

    fn problem(&self, text: impl Into<String>) {
        self.tell(Event::Problem(text.into()));
    }

    fn keep(&self) {
        let known = self.saved.known().map(Friend::id).chain(self.let_in.iter().copied());
        *self.welcome.lock().unwrap() = known.collect();
        if let Err(error) = self.saved.write(&self.folder) {
            self.problem(format!("Your friends and settings could not be saved: {error:#}"));
        }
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
        self.call_known();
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
        self.tell(Event::Reach(reach));
    }

    fn ask(&self, ask: Ask) {
        if let Some(desk) = self.desk.as_ref().filter(|_| self.reach == Reach::Online) {
            desk.asks.send(ask).ok();
        }
    }

    fn knock(&mut self, to: Whom, loud: bool) {
        self.sought.retain(|_, (since, _)| since.elapsed() < RINGS_FOR);
        if self.reach == Reach::Online {
            self.sought.insert(to.clone(), (Instant::now(), loud));
            self.ask(Ask::Knock { to });
        }
    }

    fn knock_on_friends(&mut self) {
        let me = self.me();
        let away = |id: &EndpointId| *id != me && !self.peers.contains_key(id);
        let away: HashSet<_> = self.saved.known().map(Friend::id).filter(away).collect();
        away.into_iter().for_each(|id| self.knock(Whom::Key(id), false));
    }

    fn noted(&mut self, note: Note) {
        match note {
            Note::In { name } => {
                self.reached(Reach::Online);
                if name != self.saved.username {
                    self.saved.username = name;
                    self.keep_and_tell();
                }
                if let Some(ask) = self.entering.take() {
                    self.ask(ask);
                }
                self.knock_on_friends();
            }
            Note::Welcome { name } => {
                self.saved.username = Some(name);
                self.saved.greeted = true;
                self.keep_and_tell();
            }
            Note::Taken { name } => {
                self.refuse(format!("@{name} is taken. Try another one, or log in if it is yours."))
            }
            Note::Wrong => self.refuse("That username and password do not go together."),
            Note::Locked => self.refuse("That was tried too often. Wait an hour and try again."),
            Note::Renewed => self.tell(Event::Renewed),
            Note::Knocked { to: Whom::Name(name) } => self.tell(Event::Sought { name, exists: true }),
            Note::Nobody { to } => {
                self.sought.remove(&to);
                if let Whom::Name(name) = to {
                    self.tell(Event::Sought { name, exists: false });
                }
            }
            Note::Knock { key, name } => self.knocked(key, name),
            Note::Answered { key, name, relay } => self.answered(key, name, relay),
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

    fn knocked(&mut self, id: EndpointId, username: Option<String>) {
        if id == self.me() || self.refused.contains(&id) {
            return;
        }
        let username = username.filter(|name| is_username(name));
        if self.saved.knows(id) {
            self.learn_username(id, username);
            return self.let_in(id);
        }
        if self.let_in.contains(&id) {
            return self.let_in(id);
        }
        let Some(username) = username else { return };
        if self.peers.contains_key(&id) || self.knocks.contains_key(&id) || self.knocks.len() >= MOST_ASKING {
            return;
        }
        self.knocks.insert(id, username.clone());
        self.learn_username(id, Some(username.clone()));
        self.tell(Event::Person { id, name: username, standing: Standing::Asking });
    }

    fn let_in(&mut self, id: EndpointId) {
        self.let_in.insert(id);
        self.keep();
        let (endpoint, news) = (self.net.endpoint.clone(), self.news.clone());
        tokio::spawn(async move {
            timeout(RELAY_WITHIN, endpoint.online()).await.ok();
            let relay = endpoint.addr().relay_urls().next().cloned();
            news.send(News::Answering(id, relay)).await.ok();
        });
    }

    fn answered(&mut self, id: EndpointId, username: Option<String>, relay: RelayUrl) {
        let username = username.filter(|name| is_username(name));
        let by_name = username.clone().and_then(|name| self.sought.remove(&Whom::Name(name)));
        let by_key = self.sought.remove(&Whom::Key(id));
        let asked = by_name.or(by_key).filter(|(since, _)| since.elapsed() < RINGS_FOR);
        let Some((_, loud)) = asked else { return };
        if id == self.me() || !RelayMode::Default.relay_map().contains(&relay) {
            return;
        }
        self.learn_username(id, username.clone());
        self.refused.remove(&id);
        if let Some(earlier) = self.calling.remove(&id) {
            earlier.abort();
        }
        let known = self.whereabouts(id);
        let name = known.as_ref().map(|(name, _)| name.clone()).or(username).unwrap_or_default();
        let addr = known.map_or(EndpointAddr::new(id), |(_, addr)| addr);
        self.call(addr.with_relay_url(relay), name, loud);
    }

    fn learn_username(&mut self, id: EndpointId, username: Option<String>) {
        let Some(username) = username else { return };
        self.usernames.insert(id, username.clone());
        let noted = self.saved.usernames.get(&id) == Some(&username);
        let mut others = self.saved.usernames.iter().filter(|(other, name)| **other != id && **name == username);
        let changed = !noted && others.any(|(other, _)| self.saved.knows(*other));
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
            Command::Hide(hidden) => {
                self.saved.hidden = hidden;
                return self.reopen().await;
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
            Command::Find(name) if self.reach != Reach::Online || !is_username(&name) => {
                self.problem(match self.reach {
                    Reach::Off => "Finding a username needs the internet. Switch it on in the settings.",
                    Reach::Trying => "Tincan is still trying to get online. Try again in a moment.",
                    Reach::Online => "Usernames have 3 to 20 small letters, digits or _.",
                });
            }
            Command::Find(name) => self.knock(Whom::Name(name), true),
            Command::Downloads(folder) => {
                self.saved.downloads = folder;
                self.keep_and_tell();
            }
            Command::Follow(link) if link.addr.id == self.me() => self.problem("This is your own link."),
            Command::Follow(link) => {
                self.refused.remove(&link.addr.id);
                self.knock(Whom::Key(link.addr.id), true);
                self.call(link.addr, link.name, true);
            }
            Command::Meet(id) => {
                self.refused.remove(&id);
                self.knock(Whom::Key(id), true);
                match self.whereabouts(id) {
                    Some((name, addr)) => self.call(addr, name, true),
                    None => self.problem("They are not here any more."),
                }
            }
            Command::Admit(id, true) => {
                if let Some(name) = self.knocks.remove(&id) {
                    self.tell(Event::Person { id, name, standing: Standing::Calling });
                    self.let_in(id);
                }
                self.admit(id);
            }
            Command::Admit(id, false) => {
                self.refused.insert(id);
                self.let_in.remove(&id);
                if let Some(name) = self.knocks.remove(&id) {
                    self.tell(Event::Person { id, name, standing: Standing::Away(None) });
                }
                self.say(id, Message::Decline);
                self.lose(id, None);
            }
            Command::Befriend(id) => {
                if let Some(peer) = self.peers.get_mut(&id).filter(|peer| peer.open) {
                    peer.asked_friend = true;
                    peer.out.send(Message::Befriend).ok();
                    self.settle_friend(id);
                }
            }
            Command::Unfriend(id) => {
                self.saved.friends.retain(|friend| friend.id() != id);
                self.refused.insert(id);
                self.let_in.remove(&id);
                if !self.saved.knows(id) {
                    self.saved.usernames.remove(&id);
                }
                self.lose(id, None);
                self.keep_and_tell();
            }
            Command::HangUp(id) => self.lose(id, None),
            Command::Say(place, text) => self.speak(place, text),
            Command::Send(place, paths) => {
                let news = self.news.clone();
                tokio::task::spawn_blocking(move || {
                    news.blocking_send(News::Gathered(place, files::gather(&paths))).ok();
                });
            }
            Command::Take(key, yes) => self.take(key, yes),
            Command::Stop(key) => {
                self.say(key.peer, Message::Stop { id: key.id });
                self.finish(key, Flow::Stopped("You stopped it.".into()));
            }
            Command::Pause(key) => {
                if self.halt(key, Flow::Paused) {
                    self.say(key.peer, Message::Pause { id: key.id });
                }
            }
            Command::Resume(key) if self.present(Place::Peer(key.peer)).is_empty() => {
                self.problem("They are not connected. It goes on by itself when they are back.");
            }
            Command::Resume(key) => self.resume(key),
            Command::Gather(name, ids) => self.gather(name, ids),
            Command::Add(id, person) => self.add(id, person),
            Command::Join(id, yes) => {
                if let Some(group) = self.invites.remove(&id).filter(|_| yes) {
                    self.saved.groups.push(group);
                    self.keep_and_tell();
                    self.call_known();
                }
            }
            Command::Leave(id) => {
                self.end_call(Place::Group(id));
                self.calls.remove(&Place::Group(id));
                self.to_group(id, &Message::Left { group: id });
                self.saved.groups.retain(|group| group.id != id);
                self.keep_and_tell();
            }
            Command::Call(place) => self.join_call(place),
            Command::EndCall(place) => self.end_call(place),
            Command::Mute(muted) => {
                if let Some(call) = &self.call {
                    call.sound.mute(muted);
                }
            }
            Command::Sources => {
                let events = self.events.clone();
                tokio::task::spawn_blocking(move || events.unbounded_send(Event::Sources(screen::sources())).ok());
            }
            Command::Share(what) => self.share(what),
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

    fn call_known(&mut self) {
        let me = self.me();
        let known: HashSet<_> = self.saved.known().map(Friend::id).filter(|id| *id != me).collect();
        for id in known {
            if let Some((name, addr)) = self.whereabouts(id) {
                self.call(addr, name, false);
            }
        }
    }

    fn call(&mut self, addr: EndpointAddr, name: String, loud: bool) {
        let id = addr.id;
        if self.peers.contains_key(&id) {
            return;
        }
        if loud {
            self.tell(Event::Person { id, name, standing: Standing::Calling });
        }
        if self.calling.contains_key(&id) {
            return;
        }
        let calling = node::call(self.net.endpoint.clone(), addr, self.saved.name.clone());
        let (heard, news) = (self.heard.clone(), self.news.clone());
        let calling = tokio::spawn(async move {
            match calling.await {
                Ok(opened) => drop(heard.send(Heard::Opened(Box::new(opened))).await),
                Err(error) => drop(news.send(News::Failed(id, loud, format!("{error:#}"))).await),
            }
        });
        self.calling.insert(id, calling.abort_handle());
    }

    fn hear(&mut self, heard: Heard) {
        match heard {
            Heard::Addr(addr) => self.tell(Event::Link(Link { name: self.saved.name.clone(), addr })),
            Heard::Near(id, name, addr) if id != self.me() => {
                let known = self.saved.knows(id);
                self.nearby.insert(id, (name, addr));
                self.tell_nearby();
                if known && let Some((name, addr)) = self.whereabouts(id) {
                    self.call(addr, name, false);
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
        let Opened { conn, send, recv, name, addr, mine } = opened;
        let id = conn.remote_id();
        let called = self.calling.contains_key(&id);
        if mine {
            self.calling.remove(&id);
        }
        let asking = self.peers.values().filter(|peer| !peer.open && !peer.mine).count();
        let met = self.peers.get(&id).is_some_and(|old| old.mine || old.open);
        let expected = self.saved.knows(id) || self.let_in.contains(&id) || called || met;
        let invited = self.invites.values().any(|group| group.has(id)) && !self.peers.contains_key(&id);
        if !mine && !expected && (self.refused.contains(&id) || asking >= MOST_ASKING || invited) {
            return conn.close(VarInt::from_u32(2), b"not now");
        }
        if let Some(old) = self.peers.get(&id) {
            let caller = |mine| if mine { self.me() } else { id };
            if old.mine != mine && old.conn.close_reason().is_none() && caller(old.mine) < caller(mine) {
                return conn.close(VarInt::from_u32(3), b"already connected");
            }
            self.lose(id, None);
        }

        let (out, outgoing) = mpsc::unbounded_channel();
        tokio::spawn(write_all(send, outgoing));
        tokio::spawn(read_all(conn.clone(), recv, self.news.clone()));
        tokio::spawn(node::stay_direct(conn.clone()));
        let peer =
            Peer { conn, name: name.clone(), addr, out, mine, open: false, wants_friend: false, asked_friend: false };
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
        let (name, addr) = (peer.name.clone(), peer.addr.clone());
        tokio::spawn(take_streams(peer.conn.clone(), self.news.clone()));
        tokio::spawn(take_voice(peer.conn.clone(), self.mixer.clone()));
        if self.saved.knows(id) {
            self.saved.refresh(&name, &addr);
            self.keep_and_tell();
        }
        self.knocks.remove(&id);
        self.tell(Event::Person { id, name, standing: Standing::Open });
        let waiting = self.jobs.iter().filter(|(key, job)| key.peer == id && job.transfer.flow == Flow::Waiting);
        for key in waiting.map(|(key, _)| *key).collect::<Vec<_>>() {
            self.resume(key);
        }
        if let Some(place) =
            self.call.as_ref().map(|call| call.place).filter(|place| self.present(*place).contains(&id))
        {
            self.say(id, Message::Call { room: room(place), on: true });
        }
    }

    fn lose(&mut self, id: EndpointId, why: Option<String>) {
        let Some(peer) = self.peers.remove(&id) else { return };
        let conn = peer.conn;
        tokio::spawn(async move {
            tokio::time::sleep(TICK).await;
            conn.close(VarInt::from_u32(0), b"bye");
        });
        let keys: Vec<_> = self.jobs.keys().filter(|key| key.peer == id).copied().collect();
        for key in keys {
            match self.jobs[&key].transfer.flow {
                Flow::Going | Flow::Waiting => drop(self.halt(key, Flow::Waiting)),
                Flow::Paused => {}
                _ => self.finish(key, Flow::Stopped(format!("{} is no longer connected.", peer.name))),
            }
        }
        self.tell(Event::Person { id, name: peer.name, standing: Standing::Away(why) });
        for place in self.calls.keys().copied().collect::<Vec<_>>() {
            self.left_call(place, id);
        }
    }

    fn say(&self, id: EndpointId, message: Message) {
        if let Some(peer) = self.peers.get(&id) {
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

    fn speak(&self, place: Place, text: String) {
        let there = self.present(place);
        if there.is_empty() {
            return self.problem("Nobody is there to read this. Connect first.");
        }
        if text.len() > LONGEST_TEXT {
            return self.problem("This message is too long. Send it as a file.");
        }
        for id in there {
            self.say(id, Message::Text { room: room(place), text: text.clone() });
        }
        self.tell(Event::Said { place, from: self.me(), text });
    }

    fn learn(&mut self, news: News) {
        match news {
            News::Failed(id, loud, why) => {
                self.calling.remove(&id);
                if loud && !self.peers.contains_key(&id) {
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
            News::Closed(id, conn, why) => {
                if self.peers.get(&id).is_some_and(|peer| peer.conn.stable_id() == conn) {
                    log::info!("{id} left: {why}");
                    self.lose(id, None);
                }
            }
            News::Gathered(place, items) => match items {
                Ok(items) => self.offer(place, items),
                Err(error) => self.problem(format!("Nothing was sent. {error:#}")),
            },
            News::Sent(key, run, _) | News::Taken(key, run, _) if !self.is_run(key, run) => {}
            News::Sent(key, _, Err(error)) => {
                self.say(key.peer, Message::Stop { id: key.id });
                self.finish(key, Flow::Stopped(format!("{error:#}")));
            }
            News::Sent(key, _, Ok(End::Cut)) | News::Taken(key, _, End::Cut) => {
                self.halt(key, Flow::Waiting);
            }
            News::Sent(_, _, Ok(End::Whole)) => {}
            News::Taken(key, _, End::Whole) => {
                if let Some(job) = self.jobs.get_mut(&key) {
                    job.intake = None;
                }
            }
            News::Answering(id, Some(relay)) => self.ask(Ask::Answer { to: id, relay }),
            News::Answering(_, None) => log::warn!("no meeting point is reached"),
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
            News::Received(key, Ok(paths)) => {
                self.say(key.peer, Message::Kept { id: key.id });
                self.finish(key, Flow::Kept(paths));
            }
            News::Received(key, Err(error)) => {
                self.say(key.peer, Message::Stop { id: key.id });
                self.finish(key, Flow::Stopped(format!("{error:#}")));
            }
        }
    }

    fn read(&mut self, id: EndpointId, message: Message) {
        let Some(peer) = self.peers.get_mut(&id) else { return };
        if !peer.open {
            match message {
                Message::Accept if peer.mine => self.open(id),
                Message::Decline if peer.mine => self.lose(id, Some("They declined.".into())),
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
            Message::Text { room, text } if text.len() <= LONGEST_TEXT => {
                if let Some(place) = self.place(id, room) {
                    self.tell(Event::Said { place, from: id, text });
                }
            }
            Message::Offer { id: transfer, room, names, files, bytes } => {
                let key = TransferKey { peer: id, id: transfer };
                let waiting = self.jobs.keys().filter(|key| key.peer == id).count();
                let place = self.place(id, room).filter(|_| waiting < MOST_OFFERS && !self.jobs.contains_key(&key));
                let Some(place) = place else {
                    return self.say(id, Message::Answer { id: transfer, yes: false });
                };
                let names = names.iter().take(MOST_NAMES).map(|name| wire::plain(name, 200)).collect();
                self.begin(
                    Transfer { key, place, mine: false, names, files, bytes, flow: Flow::Offered },
                    Arc::default(),
                );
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
                self.finish(TransferKey { peer: id, id: transfer }, Flow::Stopped("The other side stopped it.".into()));
            }
            Message::Pause { id: transfer } => {
                let key = TransferKey { peer: id, id: transfer };
                self.halt(key, Flow::Paused);
            }
            Message::Resume { id: transfer, from } => {
                let key = TransferKey { peer: id, id: transfer };
                let Some(job) = self.jobs.get(&key) else { return self.say(id, Message::Stop { id: transfer }) };
                let halted = matches!(job.transfer.flow, Flow::Paused | Flow::Waiting);
                match from {
                    Some(from) if job.transfer.mine && (halted || job.transfer.flow == Flow::Going) => {
                        self.start_sending(key, from);
                    }
                    None if !job.transfer.mine && halted => self.resume(key),
                    _ => {}
                }
            }
            Message::Kept { id: transfer } => {
                let key = TransferKey { peer: id, id: transfer };
                if self.jobs.get(&key).is_some_and(|job| job.transfer.mine) {
                    self.finish(key, Flow::Kept(Vec::new()));
                }
            }
            Message::Invite { group } => self.invited(id, group),
            Message::Call { room, on } => {
                let Some(place) = self.place(id, room) else { return };
                if on { self.joined_call(place, id) } else { self.left_call(place, id) }
            }
            Message::Seen => {
                if let Some(share) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
                    share.0.seen_by(id);
                }
            }
            Message::Left { group } => {
                self.left_call(Place::Group(group), id);
                let mut groups = self.saved.groups.iter_mut();
                if let Some(group) = groups.find(|mine| mine.id == group && mine.has(id)) {
                    group.members.retain(|member| member.id() != id);
                    self.keep_and_tell();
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
            self.keep_and_tell();
        }
        true
    }

    fn friend_or_peer(&self, id: EndpointId) -> Option<Friend> {
        let peer = self.peers.get(&id).filter(|peer| peer.open);
        let met = peer.map(|peer| Friend { name: peer.name.clone(), addr: peer.addr.clone() });
        met.or_else(|| self.saved.known().find(|person| person.id() == id).cloned())
    }

    fn gather(&mut self, name: String, ids: Vec<EndpointId>) {
        let mut members = vec![self.myself()];
        members.extend(ids.into_iter().filter_map(|id| self.friend_or_peer(id)));
        members.truncate(MOST_MEMBERS);
        let group = Group { id: random(), name: wire::tidy(&name), members };
        self.saved.groups.push(group.clone());
        self.keep_and_tell();
        self.to_group(group.id, &Message::Invite { group: group.clone() });
    }

    fn add(&mut self, id: u64, person: EndpointId) {
        let Some(person) = self.friend_or_peer(person) else { return };
        let Some(group) = self.saved.groups.iter_mut().find(|group| group.id == id && !group.has(person.id())) else {
            return;
        };
        if group.members.len() >= MOST_MEMBERS {
            return self.problem(format!("A group holds {MOST_MEMBERS} people at most."));
        }
        group.members.push(person);
        let group = group.clone();
        self.keep_and_tell();
        self.to_group(id, &Message::Invite { group });
    }

    fn invited(&mut self, by: EndpointId, mut group: Group) {
        group.name = wire::tidy(&group.name);
        group.members.iter_mut().for_each(|member| member.name = wire::tidy(&member.name));
        if group.members.len() > MOST_MEMBERS || !group.has(by) || !group.has(self.me()) {
            return;
        }
        if let Some(mine) = self.saved.groups.iter_mut().find(|mine| mine.id == group.id) {
            if !mine.has(by) {
                return;
            }
            for member in group.members {
                if !mine.has(member.id()) && mine.members.len() < MOST_MEMBERS {
                    mine.members.push(member);
                }
            }
            self.keep_and_tell();
            return self.call_known();
        }
        if self.invites.len() < MOST_ASKING && self.invites.insert(group.id, group.clone()).is_none() {
            self.tell(Event::Invited { group, by });
        }
    }

    fn join_call(&mut self, place: Place) {
        if self.call.as_ref().is_some_and(|call| call.place == place) {
            return;
        }
        if self.present(place).is_empty() {
            return self.problem("Nobody is there to talk to. Connect first.");
        }
        if let Some(place) = self.call.as_ref().map(|call| call.place) {
            self.end_call(place);
        }
        let (listeners, news) = (self.listeners.clone(), self.news.clone());
        let send = move |packet: Vec<u8>| {
            let packet = Bytes::from(packet);
            for conn in listeners.lock().unwrap().iter() {
                conn.send_datagram(packet.clone()).ok();
            }
        };
        let trouble = move |text| drop(news.blocking_send(News::Trouble(text)));
        match Sound::start(self.mixer.clone(), send, trouble) {
            Ok(sound) => self.call = Some(Call { place, sound, share: None }),
            Err(error) => return self.problem(format!("The call did not start: {error:#}")),
        }
        self.tell_call(place, true);
        self.call_changed(place);
    }

    fn end_call(&mut self, place: Place) {
        if self.call.take_if(|call| call.place == place).is_none() && !self.calls.contains_key(&place) {
            return;
        }
        self.tell_call(place, false);
        if matches!(place, Place::Peer(_)) {
            self.calls.remove(&place);
        }
        self.call_changed(place);
    }

    fn joined_call(&mut self, place: Place, id: EndpointId) {
        if self.calls.entry(place).or_default().insert(id) {
            self.call_changed(place);
        }
    }

    fn left_call(&mut self, place: Place, id: EndpointId) {
        let was_there = self.calls.get_mut(&place).is_some_and(|people| people.remove(&id));
        let ours = self.call.as_ref().is_some_and(|call| call.place == place);
        if place == Place::Peer(id) && ours {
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
        let with = with.iter().filter_map(|id| Some((*id, self.peers.get(id)?.conn.clone())));
        let with: Vec<_> = with.collect();
        if let Some(share) = self.call.as_ref().and_then(|call| call.share.as_ref()) {
            share.0.show_to(&with);
        }
        *self.listeners.lock().unwrap() = with.into_iter().map(|(_, conn)| conn).collect();
        self.tell(Event::Call { place, people, mine: ours == Some(place) });
    }

    fn share(&mut self, what: Option<What>) {
        let Some(call) = &mut self.call else { return };
        let place = call.place;
        match (what, &mut call.share) {
            (None, None) => return,
            (None, share) => *share = None,
            (Some(what), Some((share, now))) => {
                share.change(what);
                *now = what;
            }
            (Some(what), share) => {
                let news = self.news.clone();
                match Share::start(what, move |ended| drop(news.blocking_send(News::ShareEnded(ended)))) {
                    Ok(started) => *share = Some((started, what)),
                    Err(error) => return self.problem(format!("Your screen is not shared. {error:#}")),
                }
            }
        }
        self.tell(Event::Sharing(what));
        self.call_changed(place);
    }

    fn watch(&self, id: EndpointId, mut stream: RecvStream) {
        let with = self.call.as_ref().and_then(|call| self.calls.get(&call.place));
        let Some(peer) = self.peers.get(&id).filter(|_| with.is_some_and(|with| with.contains(&id))) else {
            stream.stop(VarInt::from_u32(0)).ok();
            return;
        };
        let (view, out, events) = (View::default(), peer.out.clone(), self.events.clone());
        self.tell(Event::Screen(id, Some(view.clone())));
        tokio::spawn(async move {
            let drew = |fresh| {
                out.send(Message::Seen).ok();
                if fresh {
                    events.unbounded_send(Event::Drawn(id)).ok();
                }
            };
            if let Err(error) = screen::watch(stream, view, drew).await {
                log::info!("a screen went away: {error:#}");
            }
            events.unbounded_send(Event::Screen(id, None)).ok();
        });
    }

    fn tell_levels(&self) {
        let Some(call) = &self.call else { return };
        let mut levels = self.mixer.levels();
        levels.push((self.me(), call.sound.level()));
        self.tell(Event::Levels(levels));
    }

    fn offer(&mut self, place: Place, items: Vec<Item>) {
        if items.is_empty() {
            return self.problem("There are no files in there.");
        }
        let there = self.present(place);
        if there.is_empty() {
            return self.problem("Nobody is there to take this. Connect first.");
        }
        let mut names: Vec<String> =
            items.iter().map(|item| item.name.split('/').next().unwrap_or_default().into()).collect();
        names.dedup();
        names.truncate(MOST_NAMES);
        let (id, files, bytes) = (random(), items.len() as u64, items.iter().map(|item| item.size).sum());
        let items = Arc::new(items);
        for peer in there {
            self.say(peer, Message::Offer { id, room: room(place), names: names.clone(), files, bytes });
            let key = TransferKey { peer, id };
            let transfer = Transfer { key, place, mine: true, names: names.clone(), files, bytes, flow: Flow::Offered };
            self.begin(transfer, items.clone());
        }
    }

    fn begin(&mut self, transfer: Transfer, items: Arc<Vec<Item>>) {
        self.tell(Event::Transfer(transfer.clone()));
        self.jobs.insert(
            transfer.key,
            Job { transfer, done: Arc::default(), told: 0, items, intake: None, task: None, run: 0 },
        );
    }

    fn take(&mut self, key: TransferKey, yes: bool) {
        let Some(job) = self.jobs.get_mut(&key).filter(|job| !job.transfer.mine && job.transfer.flow == Flow::Offered)
        else {
            return;
        };
        if yes {
            let (intake, writing) = files::intake(self.saved.downloads.clone(), job.transfer.files, job.transfer.bytes);
            job.intake = Some(intake);
            job.transfer.flow = Flow::Going;
            let (transfer, news) = (job.transfer.clone(), self.news.clone());
            tokio::spawn(async move {
                let kept = writing.await.unwrap_or_else(|error| Err(error.into()));
                news.send(News::Received(key, kept)).await.ok();
            });
            self.tell(Event::Transfer(transfer));
        } else {
            self.finish(key, Flow::Declined);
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
        let task = tokio::spawn(async move {
            let sent = files::send(conn, key.id, items, from, done).await;
            news.send(News::Sent(key, run, sent)).await.ok();
        });
        job.task = Some(task.abort_handle());
        let transfer = job.transfer.clone();
        self.tell(Event::Transfer(transfer));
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
        true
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
        self.tell(Event::Transfer(job.transfer));
    }

    fn report(&mut self) {
        for (key, job) in &mut self.jobs {
            let done = job.done.load(Ordering::Relaxed).min(job.transfer.bytes);
            if done != job.told {
                job.told = done;
                self.events.unbounded_send(Event::Progress(*key, done)).ok();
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
    conn.close(VarInt::from_u32(0), b"bye");
    news.send(News::Closed(id, stable, why)).await.ok();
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
