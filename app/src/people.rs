use crate::cord::{Bead, Line, Reach};
use gpui::{ListAlignment, ListState, px};
use std::{
    collections::{HashMap, HashSet},
    time::Instant,
};
use tincan_core::{
    EndpointId, Event, Flow, Group, Link, Nearby, Place, Reach as Online, Saved, Standing, Transfer, TransferKey,
};

pub enum Entry {
    Text { from: EndpointId, text: String },
    File(TransferKey),
    Note(String),
}

pub struct Talk {
    pub entries: Vec<Entry>,
    pub unread: usize,
    pub list: ListState,
}

impl Talk {
    fn new() -> Self {
        Self { entries: Vec::new(), unread: 0, list: ListState::new(0, ListAlignment::Bottom, px(400.)) }
    }

    fn add(&mut self, entry: Entry) {
        let end = self.entries.len();
        self.entries.push(entry);
        self.list.splice(end..end, 1);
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
    pub friend: bool,
    pub username: Option<String>,
    pub changed: bool,
}

impl Face {
    pub fn is_here(&self) -> bool {
        self.near || !matches!(self.standing, Standing::Away(_))
    }

    pub fn is_open(&self) -> bool {
        self.standing == Standing::Open
    }

    pub fn handle(&self) -> Option<String> {
        self.username.as_ref().map(|username| format!("@{username}"))
    }

    pub fn status(&self) -> &'static str {
        match self.standing {
            Standing::Open => "Connected",
            Standing::Calling => "Calling",
            Standing::Waiting => "Waiting for an answer",
            Standing::Asking => "Wants to connect",
            Standing::Away(_) if self.near => "On this network",
            Standing::Away(_) => "Away",
        }
    }
}

#[derive(Default)]
pub struct People {
    pub me: Option<EndpointId>,
    pub saved: Saved,
    pub link: Option<Link>,
    pub nearby: Vec<Nearby>,
    pub met: HashMap<EndpointId, (String, Standing)>,
    pub talks: HashMap<Place, Talk>,
    pub moving: HashMap<TransferKey, Moving>,
    pub wants: Vec<EndpointId>,
    pub invites: Vec<(Group, EndpointId)>,
    pub calls: HashMap<Place, Vec<EndpointId>>,
    pub on_call: Option<Place>,
    pub hushed: HashSet<Place>,
    pub online: Online,
    pub usernames: HashMap<EndpointId, (String, bool)>,
}

impl People {
    pub fn face(&self, id: EndpointId) -> Face {
        let near = self.nearby.iter().find(|person| person.id == id);
        let known = self.saved.known().find(|person| person.id() == id);
        let met = self.met.get(&id);
        let mine = (self.me == Some(id)).then_some(&self.saved.name);
        let names =
            [mine, met.map(|(name, _)| name), known.map(|person| &person.name), near.map(|person| &person.name)];
        let heard = self.usernames.get(&id);
        let own = if self.me == Some(id) { self.saved.username.as_ref() } else { self.saved.usernames.get(&id) };
        let username = heard.map(|(username, _)| username).or(own);
        Face {
            id,
            name: names.into_iter().flatten().find(|name| !name.is_empty()).cloned().unwrap_or("Someone".into()),
            standing: met.map_or(Standing::Away(None), |(_, standing)| standing.clone()),
            near: near.is_some(),
            friend: self.saved.friend(id).is_some(),
            username: username.cloned(),
            changed: heard.is_some_and(|(_, changed)| *changed),
        }
    }

    pub fn faces(&self) -> Vec<Face> {
        let friends = self.saved.friends.iter().map(|friend| friend.id());
        let met = self.met.iter().filter(|(_, (_, standing))| !matches!(standing, Standing::Away(_)));
        let talked = self.talks.keys().filter(|place| self.has_talked(**place)).filter_map(|place| match place {
            Place::Peer(id) => Some(*id),
            Place::Group(_) => None,
        });
        let near = self.nearby.iter().map(|near| near.id);
        let mut ids: Vec<_> = friends.chain(near).chain(met.map(|(id, _)| *id)).chain(talked).collect();
        ids.sort();
        ids.dedup();
        let mut faces: Vec<_> = ids.into_iter().map(|id| self.face(id)).collect();
        faces.sort_by_cached_key(|face| (!face.friend, face.name.to_lowercase(), face.id));
        faces
    }

    pub fn is_new(&self, id: EndpointId) -> bool {
        !self.saved.knows(id) && self.talks.get(&Place::Peer(id)).is_none_or(|talk| talk.entries.is_empty())
    }

    pub fn is_open(&self, id: EndpointId) -> bool {
        self.met.get(&id).is_some_and(|(_, standing)| *standing == Standing::Open)
    }

    pub fn others(&self, place: Place, me: EndpointId) -> Vec<Face> {
        match place {
            Place::Peer(id) => vec![self.face(id)],
            Place::Group(id) => {
                let members = self.saved.group(id).into_iter().flat_map(|group| &group.members);
                members.map(|member| member.id()).filter(|id| *id != me).map(|id| self.face(id)).collect()
            }
        }
    }

    pub fn title(&self, place: Place) -> String {
        match place {
            Place::Peer(id) => self.face(id).name,
            Place::Group(id) => self.saved.group(id).map_or("A group you left".into(), |group| group.name.clone()),
        }
    }

    pub fn talk(&mut self, place: Place) -> &mut Talk {
        self.talks.entry(place).or_insert_with(Talk::new)
    }

    pub fn has_talked(&self, place: Place) -> bool {
        let said = |talk: &Talk| talk.entries.iter().any(|entry| !matches!(entry, Entry::Note(_)));
        self.talks.get(&place).is_some_and(said)
    }

    pub fn unread(&self, place: Place) -> usize {
        self.talks.get(&place).map_or(0, |talk| talk.unread)
    }

    pub fn unread_elsewhere(&self, place: Place) -> usize {
        self.talks.iter().filter(|(other, _)| **other != place).map(|(_, talk)| talk.unread).sum()
    }

    pub fn note(&mut self, place: Place, text: impl Into<String>) {
        self.talk(place).add(Entry::Note(text.into()));
    }

    pub fn line(&self, face: &Face) -> Option<Line> {
        let reach = match face.standing {
            Standing::Open => Reach::Whole,
            Standing::Calling | Standing::Waiting => Reach::Thrown,
            Standing::Asking | Standing::Away(_) => return None,
        };
        let going = self.moving.values().filter(|moving| moving.transfer.key.peer == face.id && moving.is_begun());
        let mut beads: Vec<_> = going.map(|moving| Bead { at: moving.part(), mine: moving.transfer.mine }).collect();
        beads.sort_by(|a, b| a.mine.cmp(&b.mine).then(a.at.total_cmp(&b.at)));
        Some(Line { to: face.id, reach, beads })
    }

    pub fn hear(&mut self, event: &Event, looking_at: Option<Place>) {
        match event {
            Event::Ready(me, _) if self.me.is_none() => {
                self.me = Some(*me);
                self.hear(event, looking_at);
            }
            Event::Ready(_, saved) | Event::Saved(saved) => {
                self.wants.retain(|id| saved.friend(*id).is_none());
                self.saved = saved.clone();
            }
            Event::Link(link) => self.link = Some(link.clone()),
            Event::Nearby(nearby) => self.nearby = nearby.clone(),
            Event::Person { id, name, standing } => {
                let was_open = self.is_open(*id);
                self.met.insert(*id, (name.clone(), standing.clone()));
                if matches!(standing, Standing::Away(_)) {
                    self.wants.retain(|wants| wants != id);
                    if was_open {
                        self.note(Place::Peer(*id), format!("{name} left"));
                    }
                } else if *standing == Standing::Open && self.talks.contains_key(&Place::Peer(*id)) {
                    self.note(Place::Peer(*id), format!("{name} is back"));
                }
            }
            Event::Reach(online) => self.online = *online,
            Event::Known { id, username, changed } => {
                self.usernames.insert(*id, (username.clone(), *changed));
            }
            Event::WantsFriend(id) if !self.wants.contains(id) => self.wants.push(*id),
            Event::Said { place, from, text } => {
                let talk = self.talk(*place);
                talk.add(Entry::Text { from: *from, text: text.clone() });
                talk.unread += usize::from(looking_at != Some(*place));
            }
            Event::Transfer(transfer) => self.transfer(transfer, looking_at),
            Event::Progress(key, done) => {
                if let Some(moving) = self.moving.get_mut(key) {
                    moving.advance(*done);
                }
            }
            Event::Invited { group, by } => self.invites.push((group.clone(), *by)),
            Event::Call { place, people, mine } => self.call(*place, people, *mine),
            _ => {}
        }
    }

    pub fn ringing(&self) -> Option<(Place, EndpointId)> {
        let waiting = |place: &Place| self.on_call != Some(*place) && !self.hushed.contains(place);
        let mut ringing = self.calls.iter().filter(|(place, _)| waiting(place));
        ringing.find_map(|(place, people)| Some((*place, *people.first()?)))
    }

    fn call(&mut self, place: Place, people: &[EndpointId], mine: bool) {
        let was_mine = self.on_call == Some(place);
        let was_ringing = self.calls.contains_key(&place);
        if mine {
            self.on_call = Some(place);
        } else if was_mine {
            self.on_call = None;
            self.hushed.insert(place);
            self.note(place, "The call ended");
        }
        if !people.is_empty() {
            self.calls.insert(place, people.to_vec());
            return;
        }
        self.calls.remove(&place);
        self.hushed.remove(&place);
        if was_ringing && !mine && !was_mine {
            self.note(place, "You did not pick up");
        }
    }

    fn transfer(&mut self, transfer: &Transfer, looking_at: Option<Place>) {
        let (key, place) = (transfer.key, transfer.place);
        if let Some(moving) = self.moving.get_mut(&key) {
            moving.transfer = transfer.clone();
            match transfer.flow {
                Flow::Going => (moving.measured, moving.speed) = ((Instant::now(), moving.done), 0.),
                Flow::Kept(_) => moving.done = transfer.bytes,
                _ => {}
            }
        } else {
            let measured = (Instant::now(), 0);
            self.moving.insert(key, Moving { transfer: transfer.clone(), done: 0, speed: 0., measured });
            let talk = self.talk(place);
            talk.add(Entry::File(key));
            talk.unread += usize::from(looking_at != Some(place) && !transfer.mine);
        }
        let talk = self.talk(place);
        let at = talk.entries.iter().position(|entry| matches!(entry, Entry::File(file) if *file == key));
        if let Some(at) = at {
            talk.list.remeasure_items(at..at + 1);
        }
    }
}
