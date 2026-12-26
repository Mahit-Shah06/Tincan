use super::{Event, Flow, Hub, Job, MOST_ASKING, MOST_OFFERS, Place, Transfer, TransferKey, random, room};
use crate::{
    files::{Item, Mark, Taken},
    saved::{Friend, Group, MOST_MEMBERS},
    talks::{Body, Bundle, Kept, Letter, Said, Shown, now},
    wire::{self, LONGEST_TEXT, Message, Room},
};
use iroh::EndpointId;
use std::{
    collections::{HashSet, hash_map::Entry},
    sync::Arc,
};

impl Hub {
    pub(super) fn tell_past(&mut self) {
        for (id, profile) in &self.faces {
            self.tell(Event::Profile(*id, profile.clone()));
        }
        for place in self.talks.places().collect::<Vec<_>>() {
            self.tell_page(place, None);
        }
    }

    pub(super) fn refresh(&self, shown: &mut [Shown]) {
        for shown in shown {
            if let Shown::Files(transfer) = shown
                && let Some(job) = self.jobs.values().find(|job| job.transfer.key == transfer.key)
            {
                transfer.flow = job.transfer.flow.clone();
            }
        }
    }

    pub(super) fn tell_page(&mut self, place: Place, to: Option<u64>) {
        let before = match self.told.get(&place) {
            Some(None) => return,
            told => told.copied().flatten(),
        };
        let (mut shown, before) = self.talks.page(place, self.me(), before, to);
        self.refresh(&mut shown);
        self.told.insert(place, before);
        self.tell(Event::Older { place, shown, more: before.is_some() });
    }

    pub(super) fn name(&self, id: EndpointId) -> String {
        let met = self.peers.get(&id).map(|peer| &peer.name);
        let known = || self.saved.known().find(|person| person.id() == id).map(|person| &person.name);
        let near = || self.nearby.get(&id).map(|(name, _)| name);
        let called = || self.usernames.get(&id);
        met.or_else(known)
            .or_else(|| self.saved.names.get(&id))
            .or_else(near)
            .or_else(called)
            .cloned()
            .unwrap_or_else(|| "Someone".into())
    }

    fn remember(&mut self, place: Place) {
        let Place::Peer(id) = place else { return };
        let name = self.name(id);
        if !self.saved.knows(id) && self.saved.names.get(&id) != Some(&name) {
            self.saved.names.insert(id, name);
            self.keep_and_tell();
        }
    }

    pub(super) fn keep_transfer(&mut self, transfer: &Transfer) {
        if matches!(transfer.place, Place::Peer(_)) {
            self.remember(transfer.place);
            self.talks.keep_file(transfer);
        }
    }

    fn keep_letter(&mut self, place: Place, kept: Kept) {
        self.remember(place);
        let mark = kept.letter.mark(room(place));
        let (from, body) = (kept.letter.from, kept.letter.body.clone());
        let transfer = kept.transfer(place, mark, self.me());
        self.talks.keep(place, kept);
        match body {
            Body::Text(_) | Body::Reply { .. } => self.tell_said(place, mark, Event::Said),
            Body::Files(_) => transfer.into_iter().for_each(|transfer| self.tell(Event::Transfer(transfer))),
            Body::Edit { of, .. } | Body::React { of, .. } => self.tell_said(place, of, Event::Changed),
            Body::Erase { of } => {
                if self.talks.get(place, of).is_some_and(|kept| kept.letter.from == from) {
                    self.drop_bundle(place, of);
                    self.talks.erase(place, of);
                    self.tell(Event::Erased(place, of));
                }
            }
        }
    }

    fn tell_said(&self, place: Place, mark: u64, event: fn(Said) -> Event) {
        if let Some(said) = self.talks.said(place, self.me(), mark) {
            self.tell(event(said));
        }
    }

    pub(super) fn wrote(&self, place: Place, mark: u64) -> bool {
        self.talks.get(place, mark).is_some_and(|kept| kept.letter.from == self.me())
    }

    pub(super) fn clear(&mut self, place: Place) {
        match place {
            Place::Peer(id) => drop(self.saved.names.remove(&id)),
            Place::Group(id) => {
                self.saved.cleared.insert(id, now());
                self.drop_fetches(id);
            }
        }
        let ours = ["voices", "pasted", "stuck"].map(|name| self.folder.join(name));
        self.talks
            .paths(place)
            .into_iter()
            .filter(|path| ours.iter().any(|folder| path.starts_with(folder)))
            .for_each(|path| self.disk.remove(path));
        self.talks.clear(place);
        self.told.remove(&place);
        self.tell(Event::Cleared(place));
        self.keep_and_tell();
    }

    pub(super) fn speak(&mut self, place: Place, body: Body) {
        let can_wait = match place {
            Place::Peer(id) => self.saved.knows(id),
            Place::Group(id) => self.saved.group(id).is_some(),
        };
        if !can_wait && self.present(place).is_empty() {
            return self.problem("Nobody is there to read this. Connect first.");
        }
        if let Body::Text(text) | Body::Reply { text, .. } | Body::Edit { text, .. } = &body {
            if text.len() > LONGEST_TEXT {
                return self.problem("This message is too long. Send it as a file.");
            }
            if text.is_empty() {
                return;
            }
        }
        self.post(place, body, None);
    }

    pub(super) fn post_files(&mut self, place: Place, bundle: Bundle, items: Vec<Item>) {
        self.post(place, Body::Files(bundle), Some(items));
    }

    fn post(&mut self, place: Place, body: Body, items: Option<Vec<Item>>) {
        let letter = Letter::new(&self.key, room(place), random(), body);
        for id in self.present(place) {
            self.say(id, Message::Letter { room: room(place), letter: letter.clone(), late: false });
        }
        let away: Vec<_> = self.people(place).into_iter().filter(|id| !self.peers.contains_key(id)).collect();
        let arrived = matches!(place, Place::Group(_));
        self.keep_letter(place, Kept { at: letter.at, letter, arrived, items });
        self.owed.extend(&away);
        away.into_iter().filter(|id| self.is_here(*id)).collect::<Vec<_>>().into_iter().for_each(|id| self.visit(id));
    }

    fn people(&self, place: Place) -> Vec<EndpointId> {
        match place {
            Place::Peer(id) => vec![id],
            Place::Group(id) => {
                let members = self.saved.group(id).into_iter().flat_map(|group| &group.members).map(Friend::id);
                members.filter(|id| *id != self.me()).collect()
            }
        }
    }

    pub(super) fn visit_group(&mut self, group: u64) {
        let here: Vec<_> = self.people(Place::Group(group)).into_iter().filter(|id| self.is_here(*id)).collect();
        for id in here {
            self.owed.insert(id);
            self.visit(id);
        }
    }

    pub(super) fn read_letter(&mut self, by: EndpointId, room: Room, letter: Letter, late: bool) {
        let Some(place) = self.place(by, room).filter(|_| letter.is_sound(room, by)) else { return };
        let mark = letter.mark(room);
        if room == Room::Direct {
            self.say(by, Message::Arrived { mark });
        }
        if self.talks.get(place, mark).is_some() || !self.is_for_me(place, &letter, late) {
            return;
        }
        if self.talks.is_erased(place, mark, &letter) {
            return self.talks.erase(place, mark);
        }
        let at = if late { letter.at.min(now()) } else { now() };
        let kept = Kept { letter: letter.clone(), at, arrived: true, items: None };
        let files = kept.transfer(place, mark, self.me());
        self.keep_letter(place, kept);
        let Place::Group(group) = place else { return };
        let wanted = |files: Transfer| files.is_small_talk() || self.saved.takes(letter.from);
        if letter.from != self.me() && files.is_some_and(wanted) {
            self.due.insert((group, mark), HashSet::new());
            self.fetch(group, mark);
        }
        for id in self.present(place) {
            if id != by && id != letter.from {
                self.say(id, Message::Letter { room, letter: letter.clone(), late });
            }
        }
    }

    fn is_for_me(&self, place: Place, letter: &Letter, late: bool) -> bool {
        let Place::Group(id) = place else { return true };
        let Some(group) = self.saved.group(id) else { return false };
        let mut gone = self.saved.gone.iter().filter(|gone| gone.group == id && gone.id == letter.from);
        let belongs = group.has(letter.from) || gone.any(|gone| letter.at <= gone.at);
        belongs && (!late || letter.at >= self.since(group))
    }

    fn since(&self, group: &Group) -> u64 {
        group.joined(self.me()).max(self.saved.cleared.get(&group.id).copied().unwrap_or(0))
    }

    pub(super) fn arrived(&mut self, by: EndpointId, mark: u64) {
        let place = Place::Peer(by);
        let Some(kept) = self.talks.get(place, mark).filter(|kept| !kept.arrived && kept.letter.from != by) else {
            return;
        };
        let kept = Kept { arrived: true, ..kept.clone() };
        self.talks.keep(place, kept);
        self.tell(Event::Arrived { place, mark });
    }

    pub(super) fn catch_up(&mut self, id: EndpointId) {
        self.owed.remove(&id);
        self.say(id, Message::Profile(self.faces.get(&self.me()).cloned().unwrap_or_default()));
        if self.saved.friend(id).is_some() {
            self.say(id, Message::Mood(self.saved.mood));
        }
        for letter in self.talks.waiting(id) {
            self.say(id, Message::Letter { room: Room::Direct, letter, late: true });
        }
        let shared = self.saved.groups.iter().filter(|group| group.has(id));
        shared.for_each(|group| self.compare(group, id));
        for (group, mark) in self.due.keys().copied().collect::<Vec<_>>() {
            if self.saved.group(group).is_some_and(|group| group.has(id)) {
                self.due.entry((group, mark)).or_default().remove(&id);
                self.fetch(group, mark);
            }
        }
    }

    fn compare(&self, group: &Group, id: EndpointId) {
        self.say(id, Message::Invite { group: group.clone() });
        let (since, marks) = self.talks.have(group.id, self.since(group));
        self.say(id, Message::Have { group: group.id, since, marks });
        self.tell_name(group, id);
    }

    fn tell_name(&self, group: &Group, id: EndpointId) {
        if let Some(at) = self.saved.named.get(&group.id)
            && self.peers.get(&id).is_some_and(|peer| peer.road.renames)
        {
            self.say(id, Message::Named { group: group.id, name: group.name.clone(), at: *at });
        }
    }

    pub(super) fn bring_up_to_date(&self, id: EndpointId, group: u64, since: u64, marks: Vec<u64>) {
        let Some(group) = self.saved.group(group).filter(|group| group.has(id)) else { return };
        let since = since.max(group.joined(id));
        for letter in self.talks.missing(group.id, since, &marks.into_iter().collect()) {
            self.say(id, Message::Letter { room: Room::Group(group.id), letter, late: true });
        }
    }

    pub(super) fn bundle(&self, key: TransferKey) -> Option<u64> {
        let mut letters = self.talks.all().filter(|(_, mark, kept)| *mark == key.id && kept.letter.from == key.peer);
        letters.find_map(|(place, _, kept)| match (place, &kept.letter.body) {
            (Place::Group(group), Body::Files(_)) => Some(group),
            _ => None,
        })
    }

    pub(super) fn on_the_way(&self, key: TransferKey) -> TransferKey {
        self.jobs.iter().find(|(_, job)| job.transfer.key == key).map_or(key, |(key, _)| *key)
    }

    fn show_bundle(&self, group: u64, mark: u64, flow: Flow) {
        let place = Place::Group(group);
        let transfer = self.talks.get(place, mark).and_then(|kept| kept.transfer(place, mark, self.me()));
        if let Some(transfer) = transfer {
            self.tell(Event::Transfer(Transfer { flow, ..transfer }));
        }
    }

    pub(super) fn take_bundle(&mut self, key: TransferKey, yes: bool) {
        let Some(group) = self.bundle(key).filter(|_| key.peer != self.me()) else { return };
        if !yes {
            self.due.remove(&(group, key.id));
            self.show_bundle(group, key.id, Flow::Declined);
        } else if let Entry::Vacant(due) = self.due.entry((group, key.id)) {
            due.insert(HashSet::new());
            self.fetch(group, key.id);
        }
    }

    pub(super) fn stop_bundle(&mut self, key: TransferKey) {
        let Some(group) = self.bundle(key) else { return };
        if self.due.remove(&(group, key.id)).is_some() {
            self.drop_job(self.on_the_way(key));
            self.show_bundle(group, key.id, Flow::Offered);
        }
    }

    fn drop_job(&mut self, key: TransferKey) {
        if let Some(mut job) = self.jobs.remove(&key) {
            job.halt(Flow::Offered);
            self.say(key.peer, Message::Stop { id: key.id });
        }
    }

    fn drop_bundle(&mut self, place: Place, mark: u64) {
        let Place::Group(group) = place else { return };
        self.due.remove(&(group, mark));
        let moves = self.jobs.iter().filter(|(key, job)| key.id == mark && job.transfer.place == place);
        let moves: Vec<_> = moves.map(|(key, _)| *key).collect();
        moves.into_iter().for_each(|key| self.drop_job(key));
    }

    fn drop_fetches(&mut self, group: u64) {
        self.due.retain(|(other, _), _| *other != group);
        let fetched = |job: &Job| job.is_fetched() && job.transfer.place == Place::Group(group);
        let fetched: Vec<_> = self.jobs.iter().filter(|(_, job)| fetched(job)).map(|(key, _)| *key).collect();
        fetched.into_iter().for_each(|key| self.drop_job(key));
    }

    fn fetch(&mut self, group: u64, mark: u64) {
        let place = Place::Group(group);
        let Some(tried) = self.due.get(&(group, mark)) else { return };
        let Some(kept) = self.talks.get(place, mark).filter(|kept| kept.items.is_none()) else { return };
        let (Body::Files(bundle), Some(transfer)) = (&kept.letter.body, kept.transfer(place, mark, self.me())) else {
            return;
        };
        if self.jobs.values().any(|job| job.transfer.key == transfer.key) {
            return;
        }
        let (author, digest, files, bytes) = (kept.letter.from, bundle.digest, bundle.files, bundle.bytes);
        let there = self.present(place);
        let holders = there.into_iter().filter(|id| !tried.contains(id));
        let Some(peer) = holders.min_by_key(|id| *id != author) else {
            self.visit_group(group);
            return self.show_bundle(group, mark, Flow::Waiting);
        };
        let key = TransferKey { peer, id: mark };
        let mut job = Job::new(transfer, Arc::default());
        self.receive(key, &mut job, Mark::new(files, bytes), Some(digest));
        self.say(peer, Message::Want { group, mark });
        self.tell(Event::Transfer(job.transfer.clone()));
        self.jobs.insert(key, job);
    }

    pub(super) fn next_holder(&mut self, key: TransferKey) {
        let Some(mut job) = self.jobs.remove(&key) else { return };
        let Place::Group(group) = job.transfer.place else { return };
        let paused = job.transfer.flow == Flow::Paused;
        job.halt(Flow::Waiting);
        if paused {
            self.due.remove(&(group, key.id));
            return self.show_bundle(group, key.id, Flow::Offered);
        }
        if let Some(tried) = self.due.get_mut(&(group, key.id)) {
            tried.insert(key.peer);
        }
        self.fetch(group, key.id);
    }

    pub(super) fn keep_bundle(&mut self, key: TransferKey, taken: Taken) {
        let Some(job) = self.jobs.remove(&key) else { return };
        let Place::Group(group) = job.transfer.place else { return };
        self.due.remove(&(group, key.id));
        if let Some(kept) = self.talks.get(job.transfer.place, key.id) {
            let kept = Kept { items: Some(taken.items), ..kept.clone() };
            self.keep_letter(job.transfer.place, kept);
        }
    }

    pub(super) fn hand_out(&mut self, to: EndpointId, group: u64, mark: u64) {
        let place = Place::Group(group);
        let key = TransferKey { peer: to, id: mark };
        let joined = self.saved.group(group).filter(|group| group.has(to)).map(|group| group.joined(to));
        let kept = self.talks.get(place, mark).filter(|kept| joined.is_some_and(|joined| kept.letter.at >= joined));
        let busy = self.jobs.keys().filter(|key| key.peer == to).count() >= MOST_OFFERS || self.jobs.contains_key(&key);
        let shown =
            kept.filter(|_| !busy).and_then(|kept| Some((kept.items.clone()?, kept.transfer(place, mark, to)?)));
        let Some((items, transfer)) = shown else {
            return self.say(to, Message::Stop { id: mark });
        };
        self.jobs.insert(key, Job::new(Transfer { key, mine: true, at: now(), ..transfer }, Arc::new(items)));
        self.start_sending(key, 0);
    }

    pub(super) fn gather(&mut self, name: String, ids: Vec<EndpointId>) {
        let mut members = vec![self.myself()];
        members.extend(ids.into_iter().filter_map(|id| self.friend_or_peer(id)));
        members.truncate(MOST_MEMBERS);
        let at = now();
        let joined = members.iter().map(|member| (member.id(), at)).collect();
        let group = Group { id: random(), name: wire::tidy(&name), members, joined };
        self.saved.groups.push(group.clone());
        self.keep_and_tell();
        self.to_group(group.id, &Message::Invite { group: group.clone() });
        self.visit_group(group.id);
    }

    pub(super) fn add(&mut self, id: u64, person: EndpointId) {
        let Some(person) = self.friend_or_peer(person) else { return };
        let Some(group) = self.saved.groups.iter_mut().find(|group| group.id == id && !group.has(person.id())) else {
            return;
        };
        if group.members.len() >= MOST_MEMBERS {
            return self.problem(format!("A group holds {MOST_MEMBERS} people at most."));
        }
        group.joined.insert(person.id(), now());
        group.members.push(person);
        let group = group.clone();
        self.keep_and_tell();
        self.to_group(id, &Message::Invite { group });
        self.visit_group(id);
    }

    pub(super) fn invited(&mut self, by: EndpointId, mut group: Group) {
        group.name = wire::tidy(&group.name);
        group.members.iter_mut().for_each(|member: &mut Friend| member.name = wire::tidy(&member.name));
        let members: HashSet<_> = group.members.iter().map(Friend::id).collect();
        group.joined.retain(|id, _| members.contains(id));
        let me = self.me();
        if group.members.len() > MOST_MEMBERS || !group.has(by) || !group.has(me) {
            return;
        }
        let Some(mine) = self.saved.group(group.id) else {
            if self.saved.has_gone(&group, me) {
                self.say(by, Message::Left { group: group.id });
            } else if self.invites.len() < MOST_ASKING && self.invites.insert(group.id, group.clone()).is_none() {
                self.tell(Event::Invited { group, by });
            }
            return;
        };
        if !mine.has(by) {
            return;
        }
        let mut merged = mine.clone();
        for member in &group.members {
            let id = member.id();
            if !merged.has(id) && merged.members.len() < MOST_MEMBERS && !self.saved.has_gone(&group, id) {
                merged.members.push(member.clone());
                merged.joined.insert(id, group.joined(id));
            }
        }
        if merged.members.len() > mine.members.len() {
            self.saved.groups.iter_mut().filter(|mine| mine.id == merged.id).for_each(|mine| *mine = merged.clone());
            self.keep_and_tell();
            self.visit_group(group.id);
        }
    }

    pub(super) fn join(&mut self, id: u64, yes: bool) {
        let Some(group) = self.invites.remove(&id) else { return };
        if !yes {
            self.saved.went(id, self.me(), now());
            self.keep();
            for member in group.members.iter().map(Friend::id).filter(|member| *member != self.me()) {
                self.say(member, Message::Left { group: id });
            }
            return;
        }
        self.saved.groups.push(group.clone());
        self.keep_and_tell();
        self.present(Place::Group(id)).into_iter().for_each(|member| self.compare(&group, member));
        self.visit_group(id);
    }

    pub(super) fn rename(&mut self, id: u64, name: &str) {
        let name = wire::tidy(name);
        if self.saved.group(id).is_some_and(|group| group.name != name) {
            let before = self.saved.named.get(&id).copied().unwrap_or(0);
            self.name_group(id, name, now().max(before + 1), None);
            self.visit_group(id);
        }
    }

    pub(super) fn named(&mut self, by: EndpointId, id: u64, name: &str, at: u64) {
        let (name, at) = (wire::tidy(name), at.min(now()));
        let known = self.saved.named.get(&id).copied().unwrap_or(0);
        let Some(group) = self.saved.group(id).filter(|group| group.has(by)) else { return };
        if (at, &name) > (known, &group.name) {
            self.name_group(id, name, at, Some(by));
        }
    }

    fn name_group(&mut self, id: u64, name: String, at: u64, by: Option<EndpointId>) {
        self.saved.named.insert(id, at);
        self.saved.groups.iter_mut().filter(|group| group.id == id).for_each(|group| group.name = name.clone());
        self.keep_and_tell();
        let Some(group) = self.saved.group(id) else { return };
        self.present(Place::Group(id))
            .into_iter()
            .filter(|to| Some(*to) != by)
            .for_each(|to| self.tell_name(group, to));
    }

    pub(super) fn leave(&mut self, id: u64) {
        let place = Place::Group(id);
        self.end_call(place);
        self.calls.remove(&place);
        self.to_group(id, &Message::Left { group: id });
        self.saved.groups.retain(|group| group.id != id);
        self.saved.gone.retain(|gone| gone.group != id);
        self.saved.went(id, self.me(), now());
        self.clear(place);
        self.saved.cleared.remove(&id);
        self.saved.named.remove(&id);
        self.keep_and_tell();
    }

    pub(super) fn left(&mut self, id: EndpointId, group: u64) {
        self.left_call(Place::Group(group), id);
        if self.place(id, Room::Group(group)).is_some() {
            self.saved.went(group, id, now());
            self.saved.groups.iter_mut().filter(|mine| mine.id == group).for_each(|mine| {
                mine.members.retain(|member| member.id() != id);
                mine.joined.remove(&id);
            });
            self.keep_and_tell();
        }
    }
}
