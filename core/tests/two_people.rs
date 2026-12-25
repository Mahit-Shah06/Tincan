use futures::{StreamExt, channel::mpsc::UnboundedReceiver};
use std::{
    fs,
    path::Path,
    time::{Duration, Instant},
};
use tempfile::TempDir;
use tincan_core::{
    Account, Command, EndpointId, Event, Flow, Handle, Link, Mood, Place, Profile, Reaction, Said, Saved, Shown,
    Standing, TransferKey,
};

struct Person {
    home: TempDir,
    handle: Handle,
    events: UnboundedReceiver<Event>,
    id: EndpointId,
    link: Link,
    past: Vec<Shown>,
}

impl Person {
    async fn new(name: &str) -> Self {
        Self::back(tempfile::tempdir().unwrap(), name).await
    }

    async fn back(home: TempDir, name: &str) -> Self {
        let saved = Saved { name: name.into(), downloads: home.path().join("downloads"), ..Saved::default() };
        let (handle, mut events) = Handle::start(home.path().join("data"), saved).unwrap();
        let id = wait(&mut events, |event| match event {
            Event::Ready(id, _) => Some(id),
            _ => None,
        })
        .await;
        let mut past = Vec::new();
        let link = wait(&mut events, |event| match event {
            Event::Older { shown, .. } => {
                past.extend(shown);
                None
            }
            Event::Link(link) if !link.addr.is_empty() => Some(link),
            _ => None,
        })
        .await;
        Self { home, handle, events, id, link, past }
    }

    async fn leave(self) -> TempDir {
        self.handle.quit().await.unwrap();
        self.home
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
            Event::Said(said) => Some((said.place, said.from, said.text)),
            _ => None,
        })
        .await
    }

    async fn changed(&mut self) -> Said {
        wait(&mut self.events, |event| match event {
            Event::Changed(said) => Some(said),
            _ => None,
        })
        .await
    }

    async fn call(&mut self, wanted: Place, with: &[EndpointId], ours: bool) {
        wait(&mut self.events, |event| match event {
            Event::Call { place, people, mine, .. } if place == wanted && people == with && mine == ours => Some(()),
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

async fn befriend(one: &mut Person, other: &mut Person) {
    one.handle.tell(Command::Befriend(other.id));
    wait(&mut other.events, |event| matches!(event, Event::WantsFriend(_)).then_some(())).await;
    other.handle.tell(Command::Befriend(one.id));
    for person in [one, other] {
        wait(&mut person.events, |event| {
            matches!(event, Event::Saved(saved) if !saved.friends.is_empty()).then_some(())
        })
        .await;
    }
}

async fn join(person: &mut Person) -> u64 {
    let group = wait(&mut person.events, |event| match event {
        Event::Invited { group, .. } => Some(group.id),
        _ => None,
    })
    .await;
    person.handle.tell(Command::Join(group, true));
    let joined = |event| matches!(event, Event::Saved(saved) if !saved.groups.is_empty()).then_some(());
    wait(&mut person.events, joined).await;
    group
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
async fn friends_connect_when_they_want_and_messages_find_their_way() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    befriend(&mut ann, &mut ben).await;
    ann.handle.tell(Command::Gather("Trip".into(), vec![ben.id]));
    let group = Place::Group(join(&mut ben).await);
    ann.handle.tell(Command::Say(group, "all of you".into()));
    assert_eq!(ben.text().await, (group, ann.id, "all of you".into()));

    ann.handle.tell(Command::HangUp(ben.id));
    ann.standing(Standing::Away(None)).await;
    ben.standing(Standing::Away(None)).await;
    ann.handle.tell(Command::Say(Place::Peer(ben.id), "read this later".into()));
    let read = wait(&mut ben.events, |event| match event {
        Event::Person { standing: Standing::Open, .. } => panic!("they are connected again"),
        Event::Said(said) => Some(said.text),
        _ => None,
    })
    .await;
    assert_eq!(read, "read this later");
    wait(&mut ann.events, |event| matches!(event, Event::Arrived { .. }).then_some(())).await;

    let mood = |event| match event {
        Event::Mood(id, mood) => Some((id, mood)),
        _ => None,
    };
    ben.handle.tell(Command::Mood(Mood::Busy));
    let busy = |event| mood(event).filter(|(_, mood)| *mood == Mood::Busy);
    assert_eq!(wait(&mut ann.events, busy).await, (ben.id, Mood::Busy));

    ben.handle.tell(Command::Meet(ann.id));
    ben.standing(Standing::Open).await;
    ann.standing(Standing::Open).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_message_is_answered_changed_liked_and_taken_back() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    let (of_ann, of_ben) = (Place::Peer(ann.id), Place::Peer(ben.id));
    ann.handle.tell(Command::Typing(of_ben));
    wait(&mut ben.events, |event| matches!(event, Event::Typing(place, _) if place == of_ann).then_some(())).await;
    ann.handle.tell(Command::Say(of_ben, "at ate".into()));
    let said = |event| match event {
        Event::Said(said) => Some(said),
        _ => None,
    };
    let mark = wait(&mut ben.events, said).await.mark;
    ben.handle.tell(Command::Reply(of_ann, mark, "when?".into()));
    wait(&mut ben.events, said).await;
    ben.handle.tell(Command::React(of_ann, mark, Reaction::Heart, true));
    ben.handle.tell(Command::Edit(of_ann, mark, "not mine to change".into()));
    let answer = wait(&mut ann.events, |event| said(event).filter(|said| said.from == ben.id)).await;
    assert_eq!(answer.answers, Some(mark));
    assert_eq!(ann.changed().await.reactions, vec![(Reaction::Heart, vec![ben.id])]);
    ben.changed().await;
    ann.handle.tell(Command::Edit(of_ben, mark, "at eight".into()));
    let changed = ben.changed().await;
    assert_eq!((changed.text.as_str(), changed.edited, changed.reactions.len()), ("at eight", true, 1));
    ann.handle.tell(Command::Erase(of_ben, mark));
    let erased = |event| matches!(event, Event::Erased(place, gone) if place == of_ann && gone == mark).then_some(());
    wait(&mut ben.events, erased).await;

    let ben = Person::back(ben.leave().await, "Ben").await;
    assert!(matches!(ben.past.as_slice(), [Shown::Said(said)] if said.text == "when?"));
}

#[tokio::test(flavor = "multi_thread")]
async fn who_was_away_hears_from_who_was_there() {
    let (mut ann, mut ben, mut chidi) =
        (Person::new("Ann").await, Person::new("Ben").await, Person::new("Chidi").await);
    connect(&mut ann, &mut ben).await;
    connect(&mut ann, &mut chidi).await;
    ann.handle.tell(Command::Gather("Trip".into(), vec![ben.id, chidi.id]));
    let group = Place::Group(join(&mut ben).await);
    join(&mut chidi).await;
    let chidi = chidi.leave().await;

    let photo = fill(&ann.home.path().join("photos/lake.jpg"), 3_000_000);
    ann.handle.tell(Command::Say(group, "we are at the lake".into()));
    ann.handle.tell(Command::Send(group, vec![ann.home.path().join("photos")]));
    assert_eq!(ben.text().await.2, "we are at the lake");
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    assert_eq!(key.peer, ann.id);
    ben.handle.tell(Command::Take(key, true));
    ben.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    let ann_id = ann.id;
    ann.leave().await;

    let mut chidi = Person::back(chidi, "Chidi").await;
    assert_eq!(chidi.text().await, (group, ann_id, "we are at the lake".into()));
    let (key, _) = chidi.transfer(|flow| *flow == Flow::Offered).await;
    assert_eq!(key.peer, ann_id);
    chidi.handle.tell(Command::Take(key, true));
    chidi.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    assert!(fs::read(chidi.downloads().join("photos/lake.jpg")).unwrap() == photo);

    let mut chidi = Person::back(chidi.leave().await, "Chidi").await;
    let is_ben = |event| matches!(event, Event::Nearby(near) if near.iter().any(|near| near.id == ben.id));
    wait(&mut chidi.events, |event| is_ben(event).then_some(())).await;
    let past = chidi.past;
    assert!(matches!(&past[0], Shown::Said(said) if said.text == "we are at the lake"));
    assert!(matches!(&past[1], Shown::Files(transfer) if matches!(transfer.flow, Flow::Kept(_))));
}

#[tokio::test(flavor = "multi_thread")]
async fn files_from_a_friend_are_taken() {
    let (mut ann, mut ben) = (Person::new("Ann").await, Person::new("Ben").await);
    connect(&mut ann, &mut ben).await;
    befriend(&mut ann, &mut ben).await;
    ann.handle.tell(Command::HangUp(ben.id));
    ann.standing(Standing::Away(None)).await;
    ann.handle.tell(Command::Meet(ben.id));
    ann.standing(Standing::Open).await;
    let file = ann.home.path().join("letter.txt");
    let letter = fill(&file, 5000);
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![file.clone()]));
    ben.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    assert!(fs::read(ben.downloads().join("letter.txt")).unwrap() == letter);

    ben.handle.tell(Command::Takes(vec![ann.id], false));
    wait(&mut ben.events, |event| matches!(event, Event::Saved(saved) if !saved.takes(ann.id)).then_some(())).await;
    ann.handle.tell(Command::Send(Place::Peer(ben.id), vec![file]));
    let (key, _) = ben.transfer(|flow| *flow == Flow::Offered).await;
    ben.handle.tell(Command::Take(key, false));
    ann.transfer(|flow| *flow == Flow::Declined).await;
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
async fn a_second_call_ends_the_first() {
    let (mut asha, mut ben, mut chidi) =
        (Person::new("Asha").await, Person::new("Ben").await, Person::new("Chidi").await);
    connect(&mut asha, &mut ben).await;
    connect(&mut asha, &mut chidi).await;
    let (to_ben, to_chidi, to_asha) = (Place::Peer(ben.id), Place::Peer(chidi.id), Place::Peer(asha.id));

    asha.handle.tell(Command::Call(to_ben));
    ben.call(to_asha, &[asha.id], false).await;
    asha.handle.tell(Command::Call(to_chidi));
    asha.call(to_ben, &[], false).await;
    asha.call(to_chidi, &[], true).await;
    ben.call(to_asha, &[], false).await;
    chidi.call(to_asha, &[asha.id], false).await;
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
    for _ in 0..10 {
        ben.handle.tell(Command::Pause(key));
        ben.handle.tell(Command::Resume(key));
    }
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

    ann.handle.tell(Command::Profile(Profile { line: "By the lake".into(), photo: Vec::new() }));
    wait(&mut ann.events, |event| matches!(event, Event::Profile(..)).then_some(())).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    ben.handle.tell(Command::Look(hers.clone()));
    let found = wait(&mut ben.events, |event| match event {
        Event::Found { username, name, profile } => Some((username, name, profile.line)),
        _ => None,
    })
    .await;
    assert_eq!(found, (hers, Some("Ann".into()), "By the lake".into()));

    ann.handle.tell(Command::Find("test_nobody_at_all".into()));
    wait(&mut ann.events, |event| matches!(event, Event::Sought { exists: false, .. }).then_some(())).await;
    ann.handle.tell(Command::Find(theirs.clone()));
    ben.standing(Standing::Asking).await;
    ben.handle.tell(Command::Befriend(ann.id));
    ben.handle.tell(Command::Admit(ann.id, true));
    ben.standing(Standing::Open).await;
    let known = |event| match event {
        Event::Known { id, username, changed } => Some((id, username, changed)),
        _ => None,
    };
    assert_eq!(wait(&mut ann.events, known).await, (ben.id, theirs, false));
    ann.standing(Standing::Open).await;
    let friends = |event| matches!(event, Event::Saved(saved) if !saved.friends.is_empty()).then_some(());
    wait(&mut ann.events, friends).await;
    wait(&mut ben.events, friends).await;
}

#[tokio::test(flavor = "multi_thread")]
#[ignore = "needs the server, see TINCAN_SERVER"]
async fn a_phone_and_a_computer_share_a_username() {
    let (mut phone, mut computer) = (Person::new("Ann").await, Person::new("Ann's computer").await);
    let unique =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() % 1_000_000_000;
    let name = format!("test_two{unique}");
    let enter = |account| Command::Enter { account, name: name.clone(), password: "biscuits in a tin".into() };
    let named = |event| match event {
        Event::Saved(saved) => saved.username,
        _ => None,
    };
    phone.handle.tell(enter(Account::New));
    wait(&mut phone.events, named).await;
    tokio::time::sleep(Duration::from_secs(1)).await;
    computer.handle.tell(enter(Account::Mine));
    let (mut adopted, mut acquainted) = (false, false);
    wait(&mut computer.events, |event| {
        adopted |= matches!(&event, Event::Saved(saved) if saved.name == "Ann");
        acquainted |= matches!(&event, Event::Known { id, .. } if *id == phone.id);
        (adopted && acquainted).then_some(())
    })
    .await;
    let other = computer.id;
    let online = |event| matches!(event, Event::Online(there) if there.contains(&other)).then_some(());
    wait(&mut phone.events, online).await;
    phone.handle.tell(Command::Meet(computer.id));
    wait(&mut computer.events, |event| match event {
        Event::Person { standing: Standing::Asking, .. } => panic!("it asks about a device of its own"),
        Event::Person { standing: Standing::Open, .. } => Some(()),
        _ => None,
    })
    .await;
    phone.standing(Standing::Open).await;
    let friends = |event| matches!(event, Event::Saved(saved) if !saved.friends.is_empty()).then_some(());
    wait(&mut phone.events, friends).await;
    wait(&mut computer.events, friends).await;
    let file = phone.home.path().join("photo.jpg");
    let photo = fill(&file, 300_000);
    phone.handle.tell(Command::Send(Place::Peer(computer.id), vec![file]));
    computer.transfer(|flow| matches!(flow, Flow::Kept(_))).await;
    assert!(fs::read(computer.downloads().join("photo.jpg")).unwrap() == photo);

    phone.handle.tell(Command::Password("a much better one".into()));
    let alone = |event| matches!(event, Event::Saved(saved) if saved.friends.is_empty()).then_some(());
    wait(&mut phone.events, alone).await;
}
