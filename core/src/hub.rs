use crate::{
    files::{self, Item},
    link::Link,
    node::{self, Heard, Net, Opened},
    saved::{self, Friend, Group, MOST_MEMBERS, Saved},
    screen::{self, SCREEN, Share, View},
    voice::{Mixer, Sound},
    wire::{self, FILES, LONGEST_TEXT, Message, Room},
};
use anyhow::{Context, Result, ensure};
use bytes::Bytes;
use futures::channel::mpsc as outward;
use iroh::{
    EndpointAddr, EndpointId, SecretKey,
    endpoint::{Connection, RecvStream, SendStream, VarInt},
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{
    sync::{mpsc, oneshot},
    task::AbortHandle,
    time::{MissedTickBehavior, interval},
};

const MOST_NAMES: usize = 100;
const MOST_OFFERS: usize = 32;
const MOST_ASKING: usize = 8;
const AGAIN: Duration = Duration::from_secs(20);
const TICK: Duration = Duration::from_millis(100);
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

#[derive(Debug)]
pub enum Command {
    Rename(String),
    Introductions(bool),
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
    Gather(String, Vec<EndpointId>),
    Add(u64, EndpointId),
    Join(u64, bool),
    Leave(u64),
    Call(Place),
    EndCall(Place),
    Mute(bool),
    Share(bool),
    Quit(oneshot::Sender<()>),
}

#[derive(Clone, Debug)]
pub enum Event {
    Ready(EndpointId, Saved),
    Saved(Saved),
    Link(Link),
    Nearby(Vec<Nearby>),
    Person { id: EndpointId, name: String, standing: Standing },
    WantsFriend(EndpointId),
    Said { place: Place, from: EndpointId, text: String },
    Transfer(Transfer),
    Progress(TransferKey, u64),
    Invited { group: Group, by: EndpointId },
    Call { place: Place, people: Vec<EndpointId>, mine: bool },
    Levels(Vec<(EndpointId, f32)>),
    Sharing(bool),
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
    task: Option<AbortHandle>,
}

struct Call {
    place: Place,
    sound: Sound,
    share: Option<Share>,
}

enum News {
    Failed(EndpointId, bool, String),
    Message(EndpointId, usize, Message),
    Stream(EndpointId, u8, u64, RecvStream),
    Closed(EndpointId, usize, String),
    Gathered(Place, Result<Vec<Item>>),
    Sent(TransferKey, Result<()>),
    Received(TransferKey, Result<Vec<PathBuf>>),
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
    calling: HashSet<EndpointId>,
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
    let net = Net::open(key.clone(), &saved, heard.clone()).await?;
    let mut hub = Hub {
        folder,
        key,
        saved,
        net,
        events,
        heard,
        news,
        peers: HashMap::new(),
        calling: HashSet::new(),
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
        self.net = Net::open(self.key.clone(), &self.saved, self.heard.clone()).await?;
        self.keep_port();
        self.keep_and_tell();
        self.call_known();
        Ok(())
    }

    async fn obey(&mut self, command: Command) -> Result<()> {
        match command {
            Command::Rename(name) => {
                self.saved.name = wire::tidy(&name);
                return self.reopen().await;
            }
            Command::Introductions(on) => {
                self.saved.introductions = on;
                return self.reopen().await;
            }
            Command::Downloads(folder) => {
                self.saved.downloads = folder;
                self.keep_and_tell();
            }
            Command::Follow(link) if link.addr.id == self.me() => self.problem("This is your own link."),
            Command::Follow(link) => {
                self.refused.remove(&link.addr.id);
                self.call(link.addr, link.name, true);
            }
            Command::Meet(id) => {
                self.refused.remove(&id);
                match self.whereabouts(id) {
                    Some((name, addr)) => self.call(addr, name, true),
                    None => self.problem("They are not here any more."),
                }
            }
            Command::Admit(id, true) => self.admit(id),
            Command::Admit(id, false) => {
                self.refused.insert(id);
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
            Command::Share(on) => self.share(on),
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
        if !self.calling.insert(id) {
            return;
        }
        let calling = node::call(self.net.endpoint.clone(), addr, self.saved.name.clone());
        let (heard, news) = (self.heard.clone(), self.news.clone());
        tokio::spawn(async move {
            match calling.await {
                Ok(opened) => drop(heard.send(Heard::Opened(Box::new(opened))).await),
                Err(error) => drop(news.send(News::Failed(id, loud, format!("{error:#}"))).await),
            }
        });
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
        let called = self.calling.contains(&id);
        if mine {
            self.calling.remove(&id);
        }
        let asking = self.peers.values().filter(|peer| !peer.open && !peer.mine).count();
        let met = self.peers.get(&id).is_some_and(|old| old.mine || old.open);
        let expected = self.saved.knows(id) || called || met;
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
        self.tell(Event::Person { id, name, standing: Standing::Open });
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
            self.finish(key, Flow::Stopped(format!("{} is no longer connected.", peer.name)));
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
            News::Sent(key, Err(error)) => self.finish(key, Flow::Stopped(format!("{error:#}"))),
            News::Sent(_, Ok(())) => {}
            News::Trouble(text) => self.problem(text),
            News::ShareEnded(ended) => {
                if let Err(error) = ended {
                    self.problem(format!("Your screen is not shared. {error:#}"));
                    self.share(false);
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
                let names = names.iter().take(MOST_NAMES).map(|name| name.chars().take(200).collect()).collect();
                self.begin(
                    Transfer { key, place, mine: false, names, files, bytes, flow: Flow::Offered },
                    Arc::default(),
                );
            }
            Message::Answer { id: transfer, yes } => {
                let key = TransferKey { peer: id, id: transfer };
                if yes { self.start_sending(key) } else { self.finish(key, Flow::Declined) }
            }
            Message::Stop { id: transfer } => {
                self.finish(TransferKey { peer: id, id: transfer }, Flow::Stopped("The other side stopped it.".into()));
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
                    share.seen_by(id);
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
            share.show_to(&with);
        }
        *self.listeners.lock().unwrap() = with.into_iter().map(|(_, conn)| conn).collect();
        self.tell(Event::Call { place, people, mine: ours == Some(place) });
    }

    fn share(&mut self, on: bool) {
        let Some(call) = &mut self.call else { return };
        if on == call.share.is_some() {
            return;
        }
        let place = call.place;
        if on {
            let news = self.news.clone();
            match Share::start(move |ended| drop(news.blocking_send(News::ShareEnded(ended)))) {
                Ok(share) => call.share = Some(share),
                Err(error) => return self.problem(format!("Your screen is not shared. {error:#}")),
            }
        } else {
            call.share = None;
        }
        self.tell(Event::Sharing(on));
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
        self.jobs.insert(transfer.key, Job { transfer, done: Arc::default(), told: 0, items, task: None });
    }

    fn take(&mut self, key: TransferKey, yes: bool) {
        let Some(job) = self.jobs.get_mut(&key).filter(|job| !job.transfer.mine && job.transfer.flow == Flow::Offered)
        else {
            return;
        };
        if yes {
            job.transfer.flow = Flow::Going;
            let transfer = job.transfer.clone();
            self.tell(Event::Transfer(transfer));
        } else {
            self.finish(key, Flow::Declined);
        }
        self.say(key.peer, Message::Answer { id: key.id, yes });
    }

    fn start_sending(&mut self, key: TransferKey) {
        let conn = self.peers.get(&key.peer).map(|peer| peer.conn.clone());
        let job = self.jobs.get_mut(&key).filter(|job| job.transfer.mine && job.transfer.flow == Flow::Offered);
        let (Some(conn), Some(job)) = (conn, job) else { return };
        let (items, done, news) = (job.items.clone(), job.done.clone(), self.news.clone());
        let task = tokio::spawn(async move {
            let sent = async { files::send(conn.open_uni().await?, key.id, items, done).await };
            news.send(News::Sent(key, sent.await)).await.ok();
        });
        job.task = Some(task.abort_handle());
        job.transfer.flow = Flow::Going;
        let transfer = job.transfer.clone();
        self.tell(Event::Transfer(transfer));
    }

    fn start_receiving(&mut self, key: TransferKey, mut stream: RecvStream) {
        let job = self
            .jobs
            .get_mut(&key)
            .filter(|job| !job.transfer.mine && job.transfer.flow == Flow::Going && job.task.is_none());
        let Some(job) = job else {
            stream.stop(VarInt::from_u32(0)).ok();
            return;
        };
        let receiving = files::receive(stream, self.saved.downloads.clone(), job.transfer.bytes, job.done.clone());
        let news = self.news.clone();
        let task = tokio::spawn(async move {
            news.send(News::Received(key, receiving.await)).await.ok();
        });
        job.task = Some(task.abort_handle());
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
