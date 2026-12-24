use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tincan_core::{Command, EndpointId, Event, Flow, Handle, Link, Place, Saved, Standing, TransferKey};

struct Person {
    home: TempDir,
    handle: Handle,
    events: UnboundedReceiver<Event>,
    id: EndpointId,
    link: Link,
}

impl Person {
    async fn new(name: &str) -> Self {
        let home = tempfile::tempdir().unwrap();
        let saved = Saved { name: name.into(), downloads: home.path().join("downloads"), ..Saved::default() };
        let (handle, mut events) = Handle::start(home.path().join("data"), saved).unwrap();
        let id = wait(&mut events, |event| match event {
            Event::Ready(id, _) => Some(id),
            _ => None,
        })
        .await;
        let link = wait(&mut events, |event| match event {
            Event::Link(link) if !link.addr.is_empty() => Some(link),
            _ => None,
        })
        .await;
        Self { home, handle, events, id, link }
    }

    async fn standing(&mut self, wanted: Standing) {
        wait(&mut self.events, |event| match event {
            Event::Person { standing, .. } if standing == wanted => Some(()),
            _ => None,
        })
        .await;
    }

    async fn transfer(&mut self, wanted: impl Fn(&Flow) -> bool) -> (TransferKey, Flow) {
        wait(&mut self.events, |event| match event {
            Event::Transfer(transfer) if wanted(&transfer.flow) => Some((transfer.key, transfer.flow)),
            _ => None,
        })
        .await
    }

    async fn text(&mut self) -> (Place, EndpointId, String) {
        wait(&mut self.events, |event| match event {
            Event::Said { place, from, text } => Some((place, from, text)),
            _ => None,
        })
        .await
    }

    async fn call(&mut self, wanted: Place, with: &[EndpointId], ours: bool) {
        wait(&mut self.events, |event| match event {
            Event::Call { place, people, mine } if place == wanted && people == with && mine == ours => Some(()),
            _ => None,
        })
        .await;
    }

    fn downloads(&self) -> std::path::PathBuf {
        self.home.path().join("downloads")
    }
}

async fn wait<T>(events: &mut UnboundedReceiver<Event>, mut wanted: impl FnMut(Event) -> Option<T>) -> T {
    let found = async {
        loop {
            let event = events.next().await.expect("the hub is running");
            println!("{event:?}");
            if let Some(found) = wanted(event) {
                return found;
            }
        }
    };
    tokio::time::timeout(Duration::from_secs(30), found).await.expect("it happens in time")
}

async fn connect(caller: &mut Person, called: &mut Person) {
    let link = called.link.to_string().parse().unwrap();
    caller.handle.tell(Command::Follow(link));
    called.standing(Standing::Asking).await;
    called.handle.tell(Command::Admit(caller.id, true));
    called.standing(Standing::Open).await;
    caller.standing(Standing::Open).await;
}

fn fill(path: &Path, length: usize) -> Vec<u8> {
    let bytes: Vec<u8> = (0..length).map(|n| (n * 31 + n / 251) as u8).collect();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, &bytes).unwrap();
    bytes
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_arrives_as_it_was() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;

    ann.handle.tell(Command::Say(Place::Peer(ben.id), "hello".into()));
    assert_eq!(ben.text().await, (Place::Peer(ann.id), ann.id, "hello".into()));

    let folder = ann.home.path().join("trip");
    let large = fill(&folder.join("a/large.bin"), 40_000_000);
    let small = fill(&folder.join("small.txt"), 5);
    fill(&folder.join("empty.txt"), 0);
    fill(&ben.downloads().join("trip/mine.txt"), 3);

    let began = Instant::now();
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![folder]));
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    ben.handle.tell(Command::Take(key, true));
    let (_, flow) = ben.transfer(|flow| !matches!(flow, Flow::Going)).await;
    println!("40 MB in {:?}", began.elapsed());
    let kept = ben.downloads().join("trip (1)");
    assert_eq!(flow, Flow::Kept(vec![kept.clone()]));
    assert_eq!(ann.transfer(|flow| matches!(flow, Flow::Kept(_))).await.0.id, key.id);
    assert!(fs::read(kept.join("a/large.bin")).unwrap() == large);
    assert_eq!(fs::read(kept.join("small.txt")).unwrap(), small);
    assert_eq!(fs::read(kept.join("empty.txt")).unwrap(), b"");
    assert_eq!(fs::read_dir(ben.downloads().join("trip")).unwrap().count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_left_of_a_stopped_transfer() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    let file = ann.home.path().join("large.bin");
    fs::File::create(&file).unwrap().set_len(20_000_000_000).unwrap();
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![file]));
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    ben.handle.tell(Command::Take(key, true));
    wait(&mut ben.events, |event| matches!(event, Event::Progress(_, done) if done > 0).then_some(())).await;
    ben.handle.tell(Command::Stop(key));
    ann.transfer(|flow| matches!(flow, Flow::Stopped(_))).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    assert_eq!(fs::read_dir(ben.downloads()).unwrap().count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn strangers_are_not_heard_until_let_in() {
    let (ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    let mut ann = ann;
    ann.handle.tell(Command::Follow(ben.link.clone()));
    ann.standing(Standing::Waiting).await;
    ben.standing(Standing::Asking).await;
    ann.handle.tell(Command::Say(Place::Peer(ben.id), "let me in".into()));
    wait(&mut ann.events, |event| matches!(event, Event::Problem(_)).then_some(())).await;
    ben.handle.tell(Command::Admit(ann.id, false));
    ann.standing(Standing::Away(Some("They declined.".into()))).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn friends_and_groups_find_each_other_again() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    ann.handle.tell(Command::Befriend(ben.id));
    wait(&mut ben.events, |event| matches!(event, Event::WantsFriend(_)).then_some(())).await;
    ben.handle.tell(Command::Befriend(ann.id));
    let friends = |event| match event {
        Event::Saved(saved) if !saved.friends.is_empty() => Some(saved),
        _ => None,
    };
    wait(&mut ann.events, friends).await;
    wait(&mut ben.events, friends).await;

    ann.handle.tell(Command::Gather("Trip".into(), vec![ben.id]));
    let group = wait(&mut ben.events, |event| match event {
        Event::Invited { group, .. } => Some(group),
        _ => None,
    })
    .await;
    ben.handle.tell(Command::Join(group.id, true));
    wait(&mut ben.events, |event| matches!(event, Event::Saved(saved) if !saved.groups.is_empty()).then_some(())).await;
    ann.handle.tell(Command::Say(Place::Group(group.id), "all of you".into()));
    assert_eq!(ben.text().await, (Place::Group(group.id), ann.id, "all of you".into()));

    ann.handle.tell(Command::HangUp(ben.id));
    ann.standing(Standing::Away(None)).await;
    ben.standing(Standing::Away(None)).await;
    ben.standing(Standing::Open).await;
    ann.standing(Standing::Open).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_call_begins_and_ends_for_both() {
    let (mut asha, mut ben) = (Person::new("Asha").await, Person::new("Ben").await);
    connect(&mut asha, &mut ben).await;
    let (to_ben, to_asha) = (Place::Peer(ben.id), Place::Peer(asha.id));

    asha.handle.tell(Command::Call(to_ben));
    asha.call(to_ben, &[], true).await;
    ben.call(to_asha, &[asha.id], false).await;
    ben.handle.tell(Command::Call(to_asha));
    ben.call(to_asha, &[asha.id], true).await;
    asha.call(to_ben, &[ben.id], true).await;
    asha.handle.tell(Command::EndCall(to_ben));
    asha.call(to_ben, &[], false).await;
    ben.call(to_asha, &[], false).await;

    ben.handle.tell(Command::Call(to_asha));
    asha.call(to_ben, &[ben.id], false).await;
    asha.handle.tell(Command::EndCall(to_ben));
    ben.call(to_asha, &[], true).await;
    ben.call(to_asha, &[], false).await;

    asha.handle.tell(Command::Call(to_ben));
    ben.call(to_asha, &[asha.id], false).await;
    asha.handle.tell(Command::HangUp(ben.id));
    ben.call(to_asha, &[], false).await;
}
