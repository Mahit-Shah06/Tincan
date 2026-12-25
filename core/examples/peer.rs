use futures::{StreamExt, executor::block_on_stream};
use std::{collections::HashMap, env, path::PathBuf, time::Instant};
use tincan_core::{Account, Command, Event, Flow, Handle, Place, Saved, Standing};

fn main() -> anyhow::Result<()> {
    let mut words = env::args().skip(1);
    let (Some(home), Some(name)) = (words.next(), words.next()) else {
        anyhow::bail!("peer <home> <name> [who to call] [what to say] [files to send]...");
    };
    let (call, say) = (words.next(), words.next());
    let files: Vec<PathBuf> = words.map(PathBuf::from).collect();
    let home = PathBuf::from(home);
    let first = Saved { name, downloads: home.join("downloads"), ..Saved::default() };
    let (handle, events) = Handle::start(home, first)?;
    let began = Instant::now();
    let mut views = HashMap::new();
    let shares = env::var_os("PEER_SHARES").is_some();
    let mut called = false;
    if let Ok(username) = env::var("PEER_USERNAME") {
        handle.tell(Command::Enter { account: Account::New, name: username, password: "biscuits in a tin".into() });
    }
    for event in block_on_stream(events.boxed()) {
        println!("{event:?}");
        match event {
            Event::Link(link) => println!("link {link}"),
            Event::Nearby(nearby) if !called => {
                if let Some(person) = nearby.iter().find(|person| call.as_ref() == Some(&person.name)) {
                    called = true;
                    handle.tell(Command::Meet(person.id));
                }
            }
            Event::Person { id, standing: Standing::Asking, .. } => handle.tell(Command::Admit(id, true)),
            Event::Person { id, standing: Standing::Open, .. } => {
                if let Some(text) = &say {
                    handle.tell(Command::Say(Place::Peer(id), text.clone()));
                }
                if !files.is_empty() {
                    handle.tell(Command::Send(Place::Peer(id), files.clone()));
                }
            }
            Event::Call { people, mine: true, .. } if shares && !people.is_empty() => handle.tell(Command::Sources),
            Event::Sources(sources) => handle.tell(Command::Share(sources.first().map(|source| source.what))),
            Event::WantsFriend(id) => handle.tell(Command::Befriend(id)),
            Event::Call { place, people, mine: false, .. } if !people.is_empty() => handle.tell(Command::Call(place)),
            Event::Invited { group, .. } => handle.tell(Command::Join(group.id, true)),
            Event::Transfer(transfer) if !transfer.mine && transfer.flow == Flow::Offered => {
                handle.tell(Command::Take(transfer.key, true));
            }
            Event::Screen(id, Some(view)) => drop(views.insert(id, view)),
            Event::Drawn(id) => {
                if let Some(picture) = views.get(&id).and_then(|view| view.take()) {
                    println!("seen {}x{} at {:?}", picture.width, picture.height, began.elapsed());
                }
            }
            _ => {}
        }
    }
    Ok(())
}
