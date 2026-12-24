use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tincan_core::{Account, Command, EndpointId, Event, Flow, Handle, Link, Place, Saved, Standing, TransferKey};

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

#[tokio::test(flavor = "multi_thread")]
async fn a_paused_folder_goes_on_and_arrives_whole() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    let folder = ann.home.path().join("trip");
    let first = fill(&folder.join("a.bin"), 90_000_000);
    let second = fill(&folder.join("b.bin"), 150_000_000);
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![folder]));
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    let mirrored = TransferKey { peer: ben.id, id: key.id };
    ben.handle.tell(Command::Take(key, true));

    wait(&mut ben.events, |event| matches!(event, Event::Progress(_, done) if done > 0).then_some(())).await;
    ben.handle.tell(Command::Pause(key));
    ann.transfer(|flow| *flow == Flow::Paused).await;
    ben.transfer(|flow| *flow == Flow::Paused).await;
    ben.handle.tell(Command::Resume(key));
    ann.transfer(|flow| *flow == Flow::Going).await;
    ann.handle.tell(Command::Pause(mirrored));
    ben.transfer(|flow| *flow == Flow::Paused).await;
    ann.handle.tell(Command::Resume(mirrored));
    ben.transfer(|flow| *flow == Flow::Going).await;
    ben.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    ann.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    assert!(fs::read(ben.downloads().join("trip/a.bin")).unwrap() == first);
    assert!(fs::read(ben.downloads().join("trip/b.bin")).unwrap() == second);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_file_goes_on_when_the_connection_is_back() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    let file = ann.home.path().join("film.bin");
    let film = fill(&file, 200_000_000);
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![file]));
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    ben.handle.tell(Command::Take(key, true));
    wait(&mut ben.events, |event| matches!(event, Event::Progress(_, done) if done > 0).then_some(())).await;
    ben.handle.tell(Command::HangUp(ann.id));
    ben.transfer(|flow| *flow == Flow::Waiting).await;
    ann.standing(Standing::Away(None)).await;
    connect(&mut ann, &mut ben).await;
    ben.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    assert!(fs::read(ben.downloads().join("film.bin")).unwrap() == film);
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the server, see TINCAN_SERVER"]
async fn a_username_is_enough_to_connect() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    let unique =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000_000;
    let (hers, theirs) = (format!("test_ann{unique}"), format!("test_ben{unique}"));
    let named = |event| match event {
        Event::Saved(saved) => saved.username,
        _ => None,
    };
    let enter =
        |account, name: &str, password: &str| Command::Enter { account, name: name.into(), password: password.into() };
    let refused = |event| matches!(event, Event::Refused(_)).then_some(());
    ann.handle.tell(enter(Account::New, &hers, "biscuits in a tin"));
    assert_eq!(wait(&mut ann.events, named).await, hers);
    ben.handle.tell(enter(Account::New, &hers, "thread and needle"));
    wait(&mut ben.events, refused).await;
    ben.handle.tell(enter(Account::Mine, &hers, "thread and needle"));
    wait(&mut ben.events, refused).await;
    ben.handle.tell(enter(Account::Mine, &hers, "biscuits in a tin"));
    assert_eq!(wait(&mut ben.events, named).await, hers);
    ann.handle.tell(Command::Password("a much better one".into()));
    wait(&mut ann.events, |event| matches!(event, Event::Renewed).then_some(())).await;
    let left = |event| matches!(event, Event::Saved(saved) if saved.username.is_none()).then_some(());
    wait(&mut ben.events, left).await;
    ben.handle.tell(enter(Account::New, &theirs, "thread and needle"));
    assert_eq!(wait(&mut ben.events, named).await, theirs);

    ann.handle.tell(Command::Find("test_nobody_at_all".into()));
    wait(&mut ann.events, |event| matches!(event, Event::Sought { exists: false, .. }).then_some(())).await;
    ann.handle.tell(Command::Find(theirs.clone()));
    ben.standing(Standing::Asking).await;
    ben.handle.tell(Command::Admit(ann.id, true));
    ben.standing(Standing::Open).await;
    let known = |event| match event {
        Event::Known { id, username, changed } => Some((id, username, changed)),
        _ => None,
    };
    assert_eq!(wait(&mut ann.events, known).await, (ben.id, theirs, false));
    ann.standing(Standing::Open).await;
}
