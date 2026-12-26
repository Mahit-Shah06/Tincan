use crate::cord::{Bead, Line, Reach};
use gpui::{ListAlignment, ListState, SharedString, px};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tincan_core::{
    EndpointId, Event, Flow, Group, Link, Mood, Nearby, Place, Profile, Reach as Online, Said, Saved, Shown, Signal,
    Standing, Transfer, TransferKey, Way,
};

const MOMENT: u64 = 3000;
pub const TYPES_FOR: Duration = Duration::from_secs(5);

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_millis() as u64)
}

pub enum What {
    Text(Said, SharedString),
    File(TransferKey),
    Note(String),
}

impl What {
    pub fn mark(&self) -> Option<u64> {
        match self {
            What::Text(said, _) => Some(said.mark),
            What::File(key) => Some(key.id),
            What::Note(_) => None,
        }
    }
}

pub struct Entry {
    pub at: u64,
    pub what: What,
}

pub struct Talk {
    pub entries: Vec<Entry>,
    pub unread: usize,
    pub list: ListState,
    pub more: bool,
}

impl Talk {
    fn new() -> Self {
        let list = ListState::new(0, ListAlignment::Bottom, px(400.));
        Self { entries: Vec::new(), unread: 0, list, more: false }
    }

    fn add(&mut self, at: u64, what: What) {
        let ix = self.entries.iter().rposition(|entry| entry.at <= at).map_or(0, |before| before + 1);
        self.entries.insert(ix, Entry { at, what });
        self.list.splice(ix..ix, 1);
        self.list.remeasure_items(ix.saturating_sub(1)..(ix + 2).min(self.entries.len()));
    }

    pub fn find(&self, mark: u64) -> Option<usize> {
        self.entries.iter().rposition(|entry| matches!(&entry.what, What::Text(said, _) if said.mark == mark))
    }

    pub fn place_of(&self, mark: u64) -> Option<usize> {
        self.entries.iter().rposition(|entry| entry.what.mark() == Some(mark))
    }

    pub fn said(&self, mark: u64) -> Option<(&Said, &SharedString)> {
        match &self.entries[self.find(mark)?].what {
            What::Text(said, text) => Some((said, text)),
            _ => None,
        }
    }
}

pub struct Moving {
    pub transfer: Transfer,
    pub done: u64,
    pub speed: f64,
    measured: (Instant, u64),
}

impl Moving {
    pub fn part(&self) -> f32 {
        match self.transfer.bytes {
            0 => 1.,
            bytes => (self.done as f64 / bytes as f64).min(1.) as f32,
        }
    }

    pub fn is_begun(&self) -> bool {
        matches!(self.transfer.flow, Flow::Going | Flow::Paused | Flow::Waiting)
    }

    fn advance(&mut self, done: u64) {
        let (since, before) = self.measured;
        let passed = since.elapsed().as_secs_f64();
        if passed > 0.3 {
            let now = done.saturating_sub(before) as f64 / passed;
            self.speed = if self.speed == 0. { now } else { self.speed * 0.7 + now * 0.3 };
            self.measured = (Instant::now(), done);
        }
        self.done = done;
    }
}

pub struct Face {
    pub id: EndpointId,
    pub name: String,
    pub standing: Standing,
    pub near: bool,
    pub online: bool,
    pub friend: bool,
    pub own: bool,
    pub phone: bool,
    pub username: Option<String>,
    pub changed: bool,
    pub mood: Mood,
    pub signal: Option<Signal>,
}

impl Face {
    pub fn is_here(&self) -> bool {
        self.near || self.online || !matches!(self.standing, Standing::Away(_))
    }

    pub fn is_open(&self) -> bool {
        self.standing == Standing::Open
    }

    pub fn is_reaching(&self) -> bool {
        matches!(self.standing, Standing::Calling | Standing::Waiting)
    }

    pub fn handle(&self) -> Option<String> {
        self.username.as_ref().map(|username| format!("@{username}"))
    }

    pub fn is_called(&self, sought: &str) -> bool {
        let is_sought = |name: &str| name.to_lowercase().contains(sought);
        is_sought(&self.name) || self.username.as_deref().is_some_and(is_sought)
    }

    pub fn is_relayed(&self) -> Option<bool> {
        self.signal.map(|signal| matches!(signal.way, Way::Ours | Way::Relay(_)))
    }

    pub fn route(&self) -> Option<String> {
        let signal = self.signal?;
        let way = match signal.way {
            Way::Near => "Straight to them on this network".into(),
            Way::Direct => "Straight to them over the internet".into(),
            Way::Ours => "Through Tincan's own relay".into(),
            Way::Relay(Some(region)) => format!("Through a public relay in {region}"),
            Way::Relay(None) => "Through a relay of your own or theirs".into(),
        };
        let delay = match signal.delay {
            0 => "under 10 ms".into(),
            delay => format!("{delay} ms"),
        };
        Some(format!("{way}. {}, {delay}", signal_name(signal.strength)))
    }

    pub fn status(&self) -> &'static str {
        match self.signal.map(|signal| signal.way).filter(|_| self.is_open()) {
            Some(Way::Ours | Way::Relay(_)) => "Through a relay",
            Some(Way::Near) if self.mood == Mood::Ready => "Connected on this network",
            Some(Way::Direct) if self.mood == Mood::Ready => "Connected directly",
            _ => self.presence(),
        }
    }

    pub fn presence(&self) -> &'static str {
        match self.standing {
            Standing::Open if self.mood == Mood::Busy => "Connected, busy",
            Standing::Open if self.mood == Mood::Away => "Connected, away",
            Standing::Open => "Connected",
            Standing::Calling => "Connecting",
            Standing::Waiting => "Waiting for an answer",
            Standing::Asking => "Wants to connect",
            Standing::Away(_) if self.is_here() && self.mood == Mood::Busy => "Busy",
            Standing::Away(_) if self.is_here() && self.mood == Mood::Away => "Away",
            Standing::Away(_) if self.online => "Online",
            Standing::Away(_) if self.near => "On this network",
            Standing::Away(_) => "Offline",
        }
    }
}

fn signal_name(strength: u8) -> &'static str {
    match strength {
        4.. => "Strong signal",
        3 => "Good signal",
        2 => "Fair signal",
        _ => "Weak signal",
    }
}

#[derive(Default)]
pub struct People {
    pub me: Option<EndpointId>,
    pub saved: Saved,
    pub link: Option<Link>,
    pub nearby: Vec<Nearby>,
    pub present: HashSet<EndpointId>,
    pub met: HashMap<EndpointId, (String, Standing)>,
    pub profiles: HashMap<EndpointId, Profile>,
    pub talks: HashMap<Place, Talk>,
    pub moving: HashMap<TransferKey, Moving>,
    pub wants: Vec<EndpointId>,
    pub invites: Vec<(Group, EndpointId)>,
    pub calls: HashMap<Place, Vec<EndpointId>>,
    pub on_call: Option<Place>,
    pub answered: Option<Instant>,
    pub lost: bool,
    pub hushed: HashSet<Place>,
    pub muted: HashSet<EndpointId>,
    pub speaking: HashSet<EndpointId>,
    pub films: HashMap<EndpointId, f32>,
    pub online: Online,
    pub usernames: HashMap<EndpointId, (String, bool)>,
    pub typing: HashMap<(Place, EndpointId), Instant>,
    pub moods: HashMap<EndpointId, Mood>,
    pub signals: HashMap<EndpointId, Signal>,
}

impl People {
    pub fn face(&self, id: EndpointId) -> Face {
        let near = self.nearby.iter().find(|person| person.id == id);
        let known = self.saved.known().find(|person| person.id() == id);
        let met = self.met.get(&id);
        let me = self.me == Some(id);
        let mine = me.then_some(&self.saved.name);
        let nick = self.saved.nicks.get(&id);
        let names = [
            mine,
            nick,
            met.map(|(name, _)| name),
            known.map(|person| &person.name),
            self.saved.names.get(&id),
            near.map(|person| &person.name),
        ];
        let heard = self.usernames.get(&id);
        let kept = if me { self.saved.username.as_ref() } else { self.saved.usernames.get(&id) };
        let username = heard.map(|(username, _)| username).or(kept);
        let own = !me && username.is_some() && username == self.saved.username.as_ref();
        let phone = self.saved.phones.contains(&id);
        let named = names.into_iter().flatten().find(|name| !name.is_empty()).cloned().unwrap_or("Someone".into());
        let connected = met.is_some_and(|(_, standing)| *standing == Standing::Open)
            || self.calls.values().flatten().any(|other| *other == id);
        let met_before = known.is_some() || met.is_some_and(|(_, standing)| *standing == Standing::Open);
        Face {
            id,
            name: match (own, phone) {
                _ if nick.is_some() => named,
                (true, true) => "Your phone".into(),
                (true, false) if met_before => "Your computer".into(),
                (true, false) => "Your other device".into(),
                _ => named,
            },
            standing: met.map_or(Standing::Away(None), |(_, standing)| standing.clone()),
            near: near.is_some(),
            online: self.present.contains(&id),
            friend: self.saved.friend(id).is_some(),
            own,
            phone,
            username: username.cloned(),
            changed: heard.is_some_and(|(_, changed)| *changed),
            mood: self.moods.get(&id).copied().unwrap_or_default(),
            signal: self.signals.get(&id).copied().filter(|_| connected),
        }
    }

    pub fn faces(&self) -> Vec<Face> {
        let friends = self.saved.friends.iter().map(|friend| friend.id());
        let met = self.met.iter().filter(|(_, (_, standing))| !matches!(standing, Standing::Away(_)));
        let own = self.usernames.iter().filter(|(_, (name, _))| Some(name) == self.saved.username.as_ref());
        let near = self.nearby.iter().map(|near| near.id);
        let talked = self.saved.names.keys().copied();
        let mut ids: Vec<_> =
            friends.chain(near).chain(met.map(|(id, _)| *id)).chain(own.map(|(id, _)| *id)).chain(talked).collect();
        ids.sort();
        ids.dedup();
        ids.retain(|id| self.me != Some(*id));
        let mut faces: Vec<_> = ids.into_iter().map(|id| self.face(id)).collect();
        faces.sort_by_cached_key(|face| (!face.friend, face.name.to_lowercase(), face.id));
        faces
    }

    pub fn own_name(&self, id: EndpointId) -> String {
        let met = self.met.get(&id).map(|(name, _)| name);
        let known = self.saved.known().find(|person| person.id() == id).map(|person| &person.name);
        let names = [met, known, self.saved.names.get(&id)];
        names.into_iter().flatten().find(|name| !name.is_empty()).cloned().unwrap_or_else(|| self.face(id).name)
    }

    pub fn others(&self, place: Place) -> Vec<Face> {
        match place {
            Place::Peer(id) => vec![self.face(id)],
            Place::Group(id) => {
                let members = self.saved.group(id).into_iter().flat_map(|group| &group.members);
                let others = members.map(|member| member.id()).filter(|id| self.me != Some(*id));
                others.map(|id| self.face(id)).collect()
            }
        }
    }

    pub fn title(&self, place: Place) -> String {
        match place {
            Place::Peer(id) => self.face(id).name,
            Place::Group(id) => self.saved.group(id).map_or("A group you left".into(), |group| group.name.clone()),
        }
    }

    pub fn hint(&self, place: Place, can_write: bool) -> SharedString {
        let nobody = !self.others(place).iter().any(Face::is_here);
        match place {
            _ if !can_write => "Connect to write".into(),
            Place::Peer(_) if nobody => format!("{} reads this when you are both online", self.title(place)).into(),
            _ => "Write something".into(),
        }
    }

    pub fn line_of(&self, id: EndpointId) -> Option<&String> {
        self.profiles.get(&id).map(|profile| &profile.line).filter(|line| !line.is_empty())
    }

    pub fn seek(&self, sought: &str) -> Option<Place> {
        let person = self.faces().into_iter().find(|face| face.is_called(sought)).map(|face| Place::Peer(face.id));
        let group =
            || self.saved.groups.iter().find(|group| group.is_called(sought)).map(|group| Place::Group(group.id));
        person.or_else(group)
    }

    pub fn talk(&mut self, place: Place) -> &mut Talk {
        self.talks.entry(place).or_insert_with(Talk::new)
    }

    pub fn is_new(&self, id: EndpointId) -> bool {
        let quiet = self.talks.get(&Place::Peer(id)).is_none_or(|talk| talk.entries.is_empty());
        !self.saved.knows(id) && quiet
    }

    pub fn is_quiet(&self, place: Place) -> bool {
        self.saved.quiet.contains(&place)
    }

    pub fn unread(&self, place: Place) -> usize {
        self.talks.get(&place).map_or(0, |talk| talk.unread)
    }

    pub fn unread_elsewhere(&self, place: Place) -> usize {
        let elsewhere = |other: Place| other != place && !self.is_quiet(other);
        self.talks.iter().filter(|(other, _)| elsewhere(**other)).map(|(_, talk)| talk.unread).sum()
    }

    pub fn last_at(&self, place: Place) -> u64 {
        self.talks.get(&place).and_then(|talk| talk.entries.last()).map_or(0, |entry| entry.at)
    }

    #[cfg(windows)]
    pub fn latest(&self) -> Vec<Place> {
        let people = self.faces().into_iter().map(|face| Place::Peer(face.id));
        let groups = self.saved.groups.iter().map(|group| Place::Group(group.id));
        let mut places: Vec<_> = people.chain(groups).collect();
        places.sort_by_key(|place| std::cmp::Reverse((self.unread(*place) > 0, self.last_at(*place))));
        places
    }

    pub fn in_room(&self, place: Place) -> usize {
        self.calls.get(&place).map_or(0, Vec::len) + usize::from(self.on_call == Some(place))
    }

    pub fn going_on(&self, place: Place) -> Option<String> {
        if let (Place::Group(_), talking @ 1..) = (place, self.in_room(place)) {
            return Some(format!("{talking} talking"));
        }
        if let Some(moving) = self
            .moving
            .values()
            .find(|moving| moving.transfer.place == place && matches!(moving.transfer.flow, Flow::Going | Flow::Paused))
        {
            let verb = if moving.transfer.mine { "Sending" } else { "Getting" };
            return Some(format!("{verb} files, {:.0}%", moving.part() * 100.));
        }
        let talk = self.talks.get(&place).filter(|talk| talk.unread > 0)?;
        talk.entries.iter().rev().find_map(|entry| match &entry.what {
            What::Text(said, text) if self.me != Some(said.from) => Some(text.to_string()),
            What::File(key) => {
                let transfer = self.moving.get(key).map(|moving| &moving.transfer).filter(|transfer| !transfer.mine)?;
                let sent = match transfer.voice() {
                    Some(_) => "Sent you a voice message",
                    None if transfer.is_sticker() => "Sent you a sticker",
                    None => "Sent you files",
                };
                Some(sent.into())
            }
            _ => None,
        })
    }

    pub fn note(&mut self, place: Place, text: impl Into<String>) {
        self.talk(place).add(now(), What::Note(text.into()));
    }

    pub fn greet(&mut self, place: Place, text: String) {
        self.talk(place).add(now().saturating_sub(MOMENT), What::Note(text));
    }

    fn talks_in(&self, place: Place, id: EndpointId) -> bool {
        self.on_call == Some(place) && self.calls.get(&place).is_some_and(|people| people.contains(&id))
    }

    pub fn line(&self, place: Place, face: &Face) -> Option<Line> {
        let reach = match face.standing {
            _ if self.talks_in(place, face.id) => Reach::Whole,
            Standing::Open => Reach::Whole,
            Standing::Calling | Standing::Waiting => Reach::Thrown,
            Standing::Asking | Standing::Away(_) => return None,
        };
        let going = self.moving.values().filter(|moving| moving.transfer.key.peer == face.id && moving.is_begun());
        let mut beads: Vec<_> = going.map(|moving| Bead { at: moving.part(), mine: moving.transfer.mine }).collect();
        beads.sort_by(|a, b| a.mine.cmp(&b.mine).then(a.at.total_cmp(&b.at)));
        Some(Line { to: face.id, reach, beads })
    }

    pub fn taken_from_us(&self, mark: u64) -> impl Iterator<Item = &Moving> {
        self.moving.values().filter(move |moving| {
            let transfer = &moving.transfer;
            transfer.key.id == mark && self.hands_out(transfer)
        })
    }

    fn hands_out(&self, transfer: &Transfer) -> bool {
        matches!(transfer.place, Place::Group(_)) && transfer.mine && self.me != Some(transfer.key.peer)
    }

    pub fn hear(&mut self, event: &Event, looking_at: Option<Place>) {
        match event {
            Event::Ready(me, saved) => {
                self.me = Some(*me);
                self.saved = saved.clone();
            }
            Event::Saved(saved) => {
                self.wants.retain(|id| saved.friend(*id).is_none());
                self.saved = saved.clone();
            }
            Event::Older { place, shown, more } => {
                for shown in shown {
                    match shown {
                        Shown::Said(said) if self.talk(*place).find(said.mark).is_none() => self.said(said),
                        Shown::Files(transfer) if !self.moving.contains_key(&transfer.key) => {
                            self.transfer(transfer, Some(*place));
                        }
                        _ => {}
                    }
                }
                self.talk(*place).more = *more;
            }
            Event::Link(link) => self.link = Some(link.clone()),
            Event::Nearby(nearby) => self.nearby = nearby.clone(),
            Event::Online(present) => self.present = present.clone(),
            Event::Profile(id, profile) => drop(self.profiles.insert(*id, profile.clone())),
            Event::Person { id, name, standing } => {
                self.met.insert(*id, (name.clone(), standing.clone()));
                if matches!(standing, Standing::Away(_)) {
                    self.wants.retain(|wants| wants != id);
                }
            }
            Event::Mood(id, mood) => drop(self.moods.insert(*id, *mood)),
            Event::Signal(id, signal) => drop(self.signals.insert(*id, *signal)),
            Event::Reach(online) => self.online = *online,
            Event::Known { id, username, changed } => {
                self.usernames.insert(*id, (username.clone(), *changed));
            }
            Event::WantsFriend(id) if !self.wants.contains(id) => self.wants.push(*id),
            Event::Said(said) => {
                self.typing.remove(&(said.place, said.from));
                self.said(said);
                let unseen = looking_at != Some(said.place) && self.me != Some(said.from);
                self.talk(said.place).unread += usize::from(unseen);
            }
            Event::Changed(said) => self.change(said.place, said.mark, |old| *old = said.clone()),
            Event::Erased(place, mark) => {
                let talk = self.talk(*place);
                if let Some(ix) = talk.place_of(*mark) {
                    talk.entries.remove(ix);
                    talk.list.splice(ix..ix + 1, 0);
                }
                for entry in &mut talk.entries {
                    if let What::Text(said, _) = &mut entry.what
                        && said.answers == Some(*mark)
                    {
                        said.quoted = None;
                    }
                }
                talk.list.remeasure();
                self.moving.retain(|key, moving| key.id != *mark || moving.transfer.place != *place);
            }
            Event::Typing(place, id) => drop(self.typing.insert((*place, *id), Instant::now())),
            Event::Arrived { place, mark } => self.change(*place, *mark, |said| said.arrived = true),
            Event::Cleared(place) => {
                self.talks.remove(place);
                self.moving.retain(|_, moving| moving.transfer.place != *place || moving.is_begun());
            }
            Event::Transfer(transfer) => self.transfer(transfer, looking_at),
            Event::Progress(key, done) => {
                if let Some(moving) = self.moving.get_mut(key) {
                    moving.advance(*done);
                }
            }
            Event::Invited { group, by } => self.invites.push((group.clone(), *by)),
            Event::Call { place, people, mine, lost } => self.call(*place, people, *mine, *lost),
            Event::Muted(id, true) => drop(self.muted.insert(*id)),
            Event::Muted(id, false) => drop(self.muted.remove(id)),
            _ => {}
        }
    }

    pub fn speaks(&mut self, levels: &[(EndpointId, f32)]) -> bool {
        let before = self.speaking.clone();
        for (id, level) in levels {
            if *level > 0.14 {
                self.speaking.insert(*id);
            } else if *level < 0.05 {
                self.speaking.remove(id);
            }
        }
        before != self.speaking
    }

    fn said(&mut self, said: &Said) {
        self.talk(said.place).add(said.at, What::Text(said.clone(), said.text.clone().into()));
    }

    fn change(&mut self, place: Place, mark: u64, change: impl FnOnce(&mut Said)) {
        let talk = self.talk(place);
        let Some(ix) = talk.find(mark) else { return };
        if let What::Text(said, text) = &mut talk.entries[ix].what {
            change(said);
            *text = said.text.clone().into();
        }
        talk.list.remeasure_items(ix..ix + 1);
    }

    pub fn who_is_online(&self, place: Place) -> String {
        let faces = self.others(place);
        let there = faces.iter().filter(|face| face.is_here()).count() + 1;
        format!("{there} of {} online", faces.len() + 1)
    }

    pub fn typing(&self, place: Place) -> Option<String> {
        let is_now = |since: &Instant| since.elapsed() < TYPES_FOR;
        let typing = self.typing.iter().filter(|((at, _), since)| *at == place && is_now(since));
        let names: Vec<_> = typing.map(|((_, id), _)| self.face(*id).name).collect();
        match (place, names.as_slice()) {
            (_, []) => None,
            (Place::Peer(_), [one, ..]) => Some(format!("{one} is writing")),
            (_, [one]) => Some(format!("{one} is writing")),
            (_, several) => Some(format!("{} are writing", several.len())),
        }
    }

    pub fn ringing(&self) -> Option<(Place, EndpointId)> {
        let waiting = |place: &Place| {
            matches!(place, Place::Peer(_)) && self.on_call != Some(*place) && !self.hushed.contains(place)
        };
        let mut ringing = self.calls.iter().filter(|(place, _)| waiting(place));
        ringing.find_map(|(place, people)| Some((*place, *people.first()?)))
    }

    fn call(&mut self, place: Place, people: &[EndpointId], mine: bool, lost: bool) {
        let was_mine = self.on_call == Some(place);
        let was_ringing = self.calls.contains_key(&place);
        if mine {
            if !was_mine {
                self.answered = None;
            }
            self.on_call = Some(place);
            self.lost = lost;
            if !people.is_empty() {
                self.answered.get_or_insert_with(Instant::now);
            }
        } else if was_mine {
            self.on_call = None;
            self.lost = false;
            self.answered = None;
            self.speaking.clear();
            self.hushed.insert(place);
            if matches!(place, Place::Peer(_)) {
                self.note(place, "The call ended");
            }
        }
        if !people.is_empty() {
            self.calls.insert(place, people.to_vec());
            let still: HashSet<_> = self.calls.values().flatten().copied().collect();
            self.muted.retain(|id| still.contains(id));
            return;
        }
        self.calls.remove(&place);
        self.hushed.remove(&place);
        self.muted.clear();
        if was_ringing && !mine && !was_mine && matches!(place, Place::Peer(_)) {
            self.note(place, "You did not pick up");
        }
    }

    fn transfer(&mut self, transfer: &Transfer, looking_at: Option<Place>) {
        let (key, place) = (transfer.key, transfer.place);
        let hands_out = self.hands_out(transfer);
        if let Some(moving) = self.moving.get_mut(&key) {
            moving.transfer = transfer.clone();
            match transfer.flow {
                Flow::Going => (moving.measured, moving.speed) = ((Instant::now(), moving.done), 0.),
                Flow::Offered => moving.done = 0,
                Flow::Kept(_) => moving.done = transfer.bytes,
                _ => {}
            }
        } else {
            let measured = (Instant::now(), 0);
            self.moving.insert(key, Moving { transfer: transfer.clone(), done: 0, speed: 0., measured });
            if !hands_out {
                let talk = self.talk(place);
                talk.add(transfer.at, What::File(key));
                talk.unread += usize::from(looking_at != Some(place) && !transfer.mine);
            }
        }
        let talk = self.talk(place);
        let shows = |file: &TransferKey| *file == key || (hands_out && file.id == key.id);
        let at = talk.entries.iter().position(|entry| matches!(&entry.what, What::File(file) if shows(file)));
        if let Some(at) = at {
            talk.list.remeasure_items(at..at + 1);
        }
    }
}
