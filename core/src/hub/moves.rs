use super::{Flow, Hub, Job, MOST_OFFERS, Place, Transfer, TransferKey, random};
use crate::{
    files::{Item, Mark, Note},
    talks::{LONGEST_FILE_NAME, MOST_NAMES, now},
    wire::{self, Message},
};
use iroh::EndpointId;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, atomic::Ordering},
};

#[derive(Serialize, Deserialize)]
struct Move {
    transfer: Transfer,
    items: Arc<Vec<Item>>,
}

impl Flow {
    pub fn is_over(&self) -> bool {
        matches!(self, Self::Kept(_) | Self::Declined | Self::Stopped(_))
    }

    fn after_restart(&self, mine: bool) -> Option<Self> {
        match self {
            Self::Queued | Self::Offered if mine => Some(Self::Queued),
            Self::Going | Self::Waiting => Some(Self::Waiting),
            Self::Paused => Some(Self::Paused),
            _ => None,
        }
    }
}

pub(super) fn names(items: &[Item]) -> Vec<String> {
    let first = |item: &Item| wire::plain(item.name.split('/').next().unwrap_or_default(), LONGEST_FILE_NAME);
    let mut names: Vec<_> = items.iter().map(first).collect();
    names.dedup();
    names.truncate(MOST_NAMES);
    names
}

impl Hub {
    fn move_file(&self, key: TransferKey, end: &str) -> PathBuf {
        self.folder.join("moves").join(format!("{}-{}.{end}", key.peer, key.id))
    }

    pub(super) fn keep_move(&self, key: TransferKey) {
        let direct = |job: &&Job| matches!(job.transfer.place, Place::Peer(_));
        let Some(job) = self.jobs.get(&key).filter(direct) else { return };
        let kept = Move { transfer: job.transfer.clone(), items: job.items.clone() };
        let kept = serde_json::to_vec(&kept).expect("a transfer can be written down");
        self.disk.replace(self.move_file(key, "json"), kept);
    }

    pub(super) fn forget_move(&self, key: TransferKey) {
        self.disk.remove(self.move_file(key, "json"));
        self.disk.remove(self.move_file(key, "mark"));
    }

    pub(super) fn note(&self, key: TransferKey) -> Note {
        let (disk, path) = (self.disk.clone(), self.move_file(key, "mark"));
        Box::new(move |mark| {
            disk.replace(path.clone(), serde_json::to_vec(mark).expect("a place in a file can be written down"))
        })
    }

    pub(super) fn restore(&mut self) {
        for entry in fs::read_dir(self.folder.join("moves")).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|end| end == "json")
                && let Some(kept) = fs::read(&path).ok().and_then(|bytes| serde_json::from_slice(&bytes).ok())
                && self.restore_move(kept)
            {
                continue;
            }
            if !path.with_extension("json").exists() || path.extension().is_some_and(|end| end == "json") {
                self.disk.remove(path);
            }
        }
        let jobs = &self.jobs;
        self.talks.stop_all_but(|key| jobs.get(&key).map(|job| job.transfer.flow.clone()));
    }

    fn restore_move(&mut self, Move { mut transfer, items }: Move) -> bool {
        let key = transfer.key;
        let unfinished = self.talks.file(key).is_some_and(|transfer| !transfer.flow.is_over());
        let Some(flow) = transfer.flow.after_restart(transfer.mine).filter(|_| unfinished) else { return false };
        if transfer.mine {
            transfer.flow = flow;
            self.jobs.insert(key, Job::new(transfer, items));
        } else {
            let fresh = Mark::new(transfer.files, transfer.bytes);
            let mark = fs::read(self.move_file(key, "mark")).ok();
            let mark = mark.and_then(|bytes| serde_json::from_slice::<Mark>(&bytes).ok());
            let mark = mark.map_or(fresh.clone(), |mut mark| {
                if mark.is_there() {
                    return mark;
                }
                mark.throw_away();
                fresh
            });
            let mut job = Job::new(transfer, items);
            job.done.store(mark.passed, Ordering::Relaxed);
            self.receive(key, &mut job, mark, None);
            job.transfer.flow = flow;
            self.jobs.insert(key, job);
        }
        self.owed.insert(key.peer);
        true
    }

    pub(super) fn send_to(&mut self, peer: EndpointId, items: Vec<Item>) {
        if !self.is_here(peer) && !self.saved.knows(peer) {
            return self.problem(format!("{} is not here to take this.", self.name(peer)));
        }
        if self.jobs.keys().filter(|key| key.peer == peer).count() >= MOST_OFFERS {
            return self.problem(format!("{MOST_OFFERS} transfers are waiting already. Let some of them finish."));
        }
        let (files, bytes) = (items.len() as u64, items.iter().map(|item| item.size).sum());
        let (key, place, names) = (TransferKey { peer, id: random() }, Place::Peer(peer), names(&items));
        let transfer = Transfer { key, place, mine: true, names, files, bytes, at: now(), flow: Flow::Queued };
        self.begin(transfer, Arc::new(items));
        self.keep_move(key);
        if self.peers.get(&peer).is_some_and(|peer| peer.open) {
            self.offer_queued(peer);
        } else {
            self.owed.insert(peer);
        }
        if self.is_here(peer) && self.peers.get(&peer).is_none_or(|peer| !peer.open || peer.quiet) {
            self.connect(peer);
        }
    }

    pub(super) fn offer_queued(&mut self, peer: EndpointId) {
        let queued = self.jobs.iter().filter(|(key, job)| key.peer == peer && job.transfer.flow == Flow::Queued);
        for key in queued.map(|(key, _)| *key).collect::<Vec<_>>() {
            let Some(job) = self.jobs.get_mut(&key) else { continue };
            job.transfer.flow = Flow::Offered;
            let Transfer { names, files, bytes, .. } = job.transfer.clone();
            let transfer = job.transfer.clone();
            self.say(peer, Message::Offer { id: key.id, names, files, bytes });
            self.tell(super::Event::Transfer(transfer));
        }
    }

    pub(super) fn drop_queued(&mut self, peer: EndpointId) {
        if self.saved.knows(peer) {
            return;
        }
        let queued = self.jobs.iter().filter(|(key, job)| key.peer == peer && job.transfer.flow == Flow::Queued);
        for key in queued.map(|(key, _)| *key).collect::<Vec<_>>() {
            self.finish(key, Flow::Stopped(format!("{} could not be reached.", self.name(peer))));
        }
    }
}
