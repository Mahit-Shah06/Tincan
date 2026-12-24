use crate::{
    desk::Note,
    saved::Saved,
    wire::{self, ALPN, Message},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use futures::StreamExt;
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, SecretKey, TransportAddr, Watcher,
    address_lookup::{AddressLookup, EndpointData, EndpointInfo, Error as LookupError, Item as Found},
    endpoint::{
        BindOpts, Builder, Connection, Incoming, IncomingAddr, QuicTransportConfig, RecvStream, SendStream, VarInt,
        presets,
    },
};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::boxed::BoxStream;
use noq_proto::congestion::Bbr3Config;
use std::{
    collections::HashSet,
    net::{Ipv4Addr, Ipv6Addr},
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::{sync::mpsc, task::JoinSet, time::timeout};

const NOTHING_IN_COMMON: &str = "error 120";
const PHONE: bool = cfg!(target_os = "android");
const PATIENCE: Duration = Duration::from_secs(20);
const PUNCH: Duration = Duration::from_secs(15);
const SILENCE: Duration = Duration::from_secs(15);
const WINDOW: u32 = 16 * 1024 * 1024;

pub struct Opened {
    pub conn: Connection,
    pub send: SendStream,
    pub recv: RecvStream,
    pub name: String,
    pub addr: EndpointAddr,
    pub mine: bool,
    pub quiet: bool,
    pub phone: bool,
}

pub type Welcome = Arc<Mutex<HashSet<EndpointId>>>;

pub enum Heard {
    Desk(Note),
    Addr(EndpointAddr),
    Near(EndpointId, String, EndpointAddr),
    Far(EndpointId),
    Opened(Box<Opened>),
}

pub struct Net {
    pub endpoint: Endpoint,
    tasks: JoinSet<()>,
}

#[derive(Debug)]
struct Shout {
    mdns: MdnsAddressLookup,
    name: String,
    heard: mpsc::Sender<Heard>,
}

impl AddressLookup for Shout {
    fn publish(&self, data: &EndpointData) {
        let mut data = data.clone();
        data.set_user_data(self.name.parse().ok());
        self.mdns.publish(&data);
    }

    fn resolve(&self, id: EndpointId) -> Option<BoxStream<Result<Found, LookupError>>> {
        let heard = self.heard.clone();
        let tell = move |found: &Result<Found, LookupError>| {
            if let Ok(found) = found {
                heard.try_send(near(found.endpoint_info().clone())).ok();
            }
        };
        Some(self.mdns.resolve(id)?.inspect(tell).boxed())
    }
}

impl Net {
    pub async fn open(key: SecretKey, saved: &Saved, welcome: Welcome, heard: mpsc::Sender<Heard>) -> Result<Self> {
        let relays = if saved.online { RelayMode::Default } else { RelayMode::Disabled };
        let builder = || {
            let builder = Endpoint::builder(presets::Minimal).relay_mode(relays.clone());
            builder.secret_key(key.clone()).alpns(vec![ALPN.to_vec()]).transport_config(transport())
        };
        let same = |builder: Builder| -> Result<Builder> {
            let optional = BindOpts::default().set_is_required(false);
            let builder = builder.bind_addr((Ipv4Addr::UNSPECIFIED, saved.port))?;
            Ok(builder.bind_addr_with_opts((Ipv6Addr::UNSPECIFIED, saved.port), optional)?)
        };
        let again = if saved.port == 0 { None } else { same(builder())?.bind().await.ok() };
        let endpoint = match again {
            Some(endpoint) => endpoint,
            None => builder().bind().await?,
        };

        let mut tasks = JoinSet::new();
        tasks.spawn(watch(endpoint.clone(), heard.clone()));
        tasks.spawn(listen(endpoint.clone(), saved.name.clone(), welcome, heard.clone()));
        match MdnsAddressLookup::builder().advertise(!saved.hidden).service_name("tincan").build(endpoint.id()) {
            Ok(mdns) => {
                endpoint.address_lookup()?.add(Shout {
                    mdns: mdns.clone(),
                    name: saved.name.clone(),
                    heard: heard.clone(),
                });
                tasks.spawn(look_around(mdns, heard));
            }
            Err(error) => log::warn!("people nearby cannot be found: {error:#}"),
        }
        Ok(Self { endpoint, tasks })
    }

    pub fn port(&self) -> u16 {
        self.endpoint.bound_sockets().iter().find(|addr| addr.is_ipv4()).map_or(0, |addr| addr.port())
    }

    pub async fn close(mut self) {
        self.tasks.abort_all();
        self.endpoint.close().await;
    }
}

fn transport() -> QuicTransportConfig {
    QuicTransportConfig::builder()
        .congestion_controller_factory(Arc::new(Bbr3Config::default()))
        .stream_receive_window(WINDOW.into())
        .receive_window((WINDOW * 2).into())
        .send_window(u64::from(WINDOW))
        .max_idle_timeout(Some(SILENCE.try_into().expect("the silence is short")))
        .build()
}

async fn watch(endpoint: Endpoint, heard: mpsc::Sender<Heard>) {
    let mut addrs = endpoint.watch_addr().stream();
    while let Some(addr) = addrs.next().await {
        if heard.send(Heard::Addr(addr)).await.is_err() {
            return;
        }
    }
}

fn near(info: EndpointInfo) -> Heard {
    let name = info.user_data().map(|name| wire::tidy(name.as_ref())).unwrap_or_default();
    Heard::Near(info.endpoint_id, name, info.into_endpoint_addr())
}

async fn look_around(mdns: MdnsAddressLookup, heard: mpsc::Sender<Heard>) {
    let mut events = mdns.subscribe().await;
    while let Some(event) = events.next().await {
        let news = match event {
            DiscoveryEvent::Discovered { endpoint_info, .. } => near(endpoint_info),
            DiscoveryEvent::Expired { endpoint_id } => Heard::Far(endpoint_id),
            _ => continue,
        };
        if heard.send(news).await.is_err() {
            return;
        }
    }
}

async fn listen(endpoint: Endpoint, name: String, welcome: Welcome, heard: mpsc::Sender<Heard>) {
    let mut answering = JoinSet::new();
    while let Some(incoming) = endpoint.accept().await {
        while answering.try_join_next().is_some() {}
        if let IncomingAddr::Relay { endpoint_id, .. } = incoming.remote_addr()
            && !welcome.lock().unwrap().contains(&endpoint_id)
        {
            incoming.ignore();
            continue;
        }
        if answering.len() >= 32 {
            incoming.refuse();
            continue;
        }
        let hello = Message::Hello { name: name.clone(), addr: endpoint.addr(), quiet: false, phone: PHONE };
        let heard = heard.clone();
        answering.spawn(async move {
            match timeout(PATIENCE, answer(incoming, hello)).await {
                Ok(Ok(opened)) => drop(heard.send(Heard::Opened(Box::new(opened))).await),
                Ok(Err(error)) => log::info!("someone did not get through: {error:#}"),
                Err(_) => log::info!("someone did not get through in time"),
            }
        });
    }
}

async fn answer(incoming: Incoming, hello: Message) -> Result<Opened> {
    let conn = incoming.await?;
    direct(&conn).await?;
    let (mut send, mut recv) = conn.accept_bi().await?;
    let (name, addr, quiet, phone) = greeting(&conn, &mut recv).await?;
    wire::write(&mut send, &hello).await?;
    Ok(Opened { conn, send, recv, name, addr, mine: false, quiet, phone })
}

pub async fn call(endpoint: Endpoint, mut addr: EndpointAddr, name: String, quiet: bool) -> Result<Opened> {
    let relays = RelayMode::Default.relay_map();
    addr.addrs.retain(|addr| !matches!(addr, TransportAddr::Relay(url) if !relays.contains(url)));
    let calling = async {
        let conn = endpoint.connect(addr, ALPN).await.map_err(|error| match format!("{error:#}") {
            why if why.contains(NOTHING_IN_COMMON) => {
                anyhow!("Your versions of Tincan do not match. You both need the newest one.")
            }
            _ => error.into(),
        })?;
        direct(&conn).await?;
        let (mut send, mut recv) = conn.open_bi().await?;
        wire::write(&mut send, &Message::Hello { name, addr: endpoint.addr(), quiet, phone: PHONE }).await?;
        let (name, addr, _, phone) = greeting(&conn, &mut recv).await?;
        Ok(Opened { conn, send, recv, name, addr, mine: true, quiet, phone })
    };
    timeout(PATIENCE, calling).await.map_err(|_| anyhow!("There was no answer."))?
}

async fn greeting(conn: &Connection, recv: &mut RecvStream) -> Result<(String, EndpointAddr, bool, bool)> {
    let Message::Hello { name, addr, quiet, phone } = wire::read(recv).await? else {
        bail!("The other side did not say hello.")
    };
    ensure!(addr.id == conn.remote_id(), "The other side is not who it says it is.");
    Ok((wire::tidy(&name), addr, quiet, phone))
}

async fn direct(conn: &Connection) -> Result<()> {
    timeout(PUNCH, find_direct(conn)).await.context("The two networks do not allow a direct connection.")?
}

async fn find_direct(conn: &Connection) -> Result<()> {
    let mut paths = conn.paths_stream();
    while let Some(paths) = paths.next().await {
        if paths.iter().any(|path| path.is_selected() && path.is_ip()) {
            return Ok(());
        }
    }
    Err(conn.close_reason().context("The connection ended.")?.into())
}

pub async fn stay_direct(conn: Connection) {
    let mut paths = conn.paths_stream();
    while let Some(paths) = paths.next().await {
        if paths.iter().any(|path| path.is_selected() && !path.is_ip()) {
            conn.close(VarInt::from_u32(1), b"no longer direct");
            return;
        }
    }
}
