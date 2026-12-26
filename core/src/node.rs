use crate::{
    desk::Note,
    saved::Saved,
    wire::{self, ALPN, BEFORE, Message, OLDEST},
};
use anyhow::{Context, Result, anyhow, bail, ensure};
use futures::{StreamExt, future::join_all};
use iroh::{
    Endpoint, EndpointAddr, EndpointId, RelayMode, RelayUrl, SecretKey, TransportAddr, Watcher,
    address_lookup::{AddressLookup, EndpointData, EndpointInfo, Error as LookupError, Item as Found},
    endpoint::{
        BindOpts, Builder, ConnectOptions, Connection, Incoming, IncomingAddr, QuicTransportConfig, RecvStream,
        SendStream, presets,
    },
};
use iroh_mdns_address_lookup::{DiscoveryEvent, MdnsAddressLookup};
use n0_future::boxed::BoxStream;
use noq_proto::congestion::Bbr3Config;
use std::{
    collections::HashSet,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    time::{Duration, Instant},
};
use tokio::{
    net::TcpStream,
    sync::mpsc,
    task::JoinSet,
    time::{sleep, timeout},
};

const NOTHING_IN_COMMON: &str = "error 120";
const PHONE: bool = cfg!(target_os = "android");
const PATIENCE: Duration = Duration::from_secs(20);
const PUNCH: Duration = Duration::from_secs(5);
const RELAY_WITHIN: Duration = Duration::from_secs(8);
const RELAY_ANSWERS: Duration = Duration::from_secs(3);
const RELAY_TRIES: usize = 3;
const RELAY_GONE: Duration = Duration::from_secs(30);
const RELAY_SOON: Duration = Duration::from_secs(10);
const HERE: &[u8] = b"tincan/here";
const SILENCE: Duration = Duration::from_secs(15);
const WINDOW: u32 = 16 * 1024 * 1024;
const LOOKS: Duration = Duration::from_secs(2);
const ENOUGH: u64 = 50;
const LOSING: u64 = 5;
const LATE: u32 = 150;
const STAYS_WEAK: u32 = 5;
const VOICE_WAITING: usize = 16 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Way {
    Near,
    Direct,
    Relay(Option<&'static str>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Signal {
    pub way: Way,
    pub delay: u32,
    pub strength: u8,
}

#[derive(Debug)]
pub struct Road {
    pub newer: bool,
    pub renames: bool,
    pub relayed: AtomicBool,
    pub weak: AtomicBool,
    pub crowded: AtomicBool,
    pub looks: AtomicBool,
    pub hears: AtomicBool,
    pub delay: AtomicU32,
}

fn alpns() -> Vec<Vec<u8>> {
    [ALPN].into_iter().chain(BEFORE).map(<[u8]>::to_vec).collect()
}

impl Road {
    pub fn new(newer: bool) -> Self {
        Self {
            newer,
            renames: newer,
            relayed: AtomicBool::default(),
            weak: AtomicBool::default(),
            crowded: AtomicBool::default(),
            looks: AtomicBool::new(true),
            hears: AtomicBool::new(true),
            delay: AtomicU32::default(),
        }
    }

    pub fn to(conn: &Connection) -> Self {
        Self { renames: conn.alpn() == ALPN, ..Self::new(conn.alpn() != OLDEST) }
    }

    pub fn struggles(&self) -> bool {
        self.weak.load(Relaxed) || self.crowded.load(Relaxed)
    }
}

#[derive(Default)]
struct Tally {
    addr: Option<TransportAddr>,
    sent: u64,
    lost: u64,
    loss: u64,
    quickest: Option<u32>,
    weak_for: u32,
}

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
        let relays = match (&saved.relay, saved.online) {
            (_, false) => RelayMode::Disabled,
            (None, true) => RelayMode::Default,
            (Some(own), true) => {
                let relays = RelayMode::Default.relay_map();
                relays.insert(own.clone(), Arc::new(own.clone().into()));
                RelayMode::Custom(relays)
            }
        };
        let builder = || {
            let builder = Endpoint::builder(presets::Minimal).relay_mode(relays.clone());
            builder.secret_key(key.clone()).alpns(alpns()).transport_config(transport())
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
        if saved.online {
            tasks.spawn(stay_near(endpoint.clone()));
        }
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
        .datagram_send_buffer_size(VOICE_WAITING)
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
    find_direct(&conn).await;
    let (mut send, mut recv) = conn.accept_bi().await?;
    let (name, addr, quiet, phone) = greeting(&conn, &mut recv).await?;
    wire::write(&mut send, &hello).await?;
    Ok(Opened { conn, send, recv, name, addr, mine: false, quiet, phone })
}

pub async fn call(endpoint: Endpoint, addr: EndpointAddr, name: String, quiet: bool) -> Result<Opened> {
    let calling = async {
        let older = ConnectOptions::new().with_additional_alpns(alpns().split_off(1));
        let conn = endpoint.connect_with_opts(addr, ALPN, older).await?.await;
        let conn = conn.map_err(|error| match format!("{error:#}") {
            why if why.contains(NOTHING_IN_COMMON) => {
                anyhow!("One of the two Tincans is too old for the other. Install the newest version on both.")
            }
            _ => error.into(),
        })?;
        find_direct(&conn).await;
        let (mut send, mut recv) = conn.open_bi().await?;
        wire::write(&mut send, &Message::Hello { name, addr: endpoint.addr(), quiet, phone: PHONE }).await?;
        let (name, addr, _, phone) = greeting(&conn, &mut recv).await?;
        Ok(Opened { conn, send, recv, name, addr, mine: true, quiet, phone })
    };
    timeout(PATIENCE, calling).await.map_err(|_| anyhow!("There was no answer."))?
}

pub fn is_public(relay: &RelayUrl) -> bool {
    RelayMode::Default.relay_map().contains(relay)
}

pub fn is_fit(relay: &RelayUrl) -> bool {
    let domain = relay.domain().map(|domain| domain.trim_end_matches('.').to_lowercase());
    let inside = [".local", ".localhost", ".internal", ".lan", ".home.arpa"];
    relay.scheme() == "https"
        && relay.username().is_empty()
        && domain.is_some_and(|domain| domain.contains('.') && !inside.iter().any(|end| domain.ends_with(end)))
}

pub fn relay(text: &str) -> Result<RelayUrl> {
    let text = text.trim().trim_end_matches('/');
    let whole = if text.contains("://") { text.to_owned() } else { format!("https://{text}") };
    let relay = whole.parse().ok().filter(is_fit);
    relay.context("This is not the address of a relay. It looks like https://relay.example.org.")
}

async fn stay_near(endpoint: Endpoint) {
    let public = RelayMode::Default.relay_map();
    loop {
        let seen = join_all(public.urls::<Vec<_>>().into_iter().map(distance)).await;
        let Some((nearest, _)) = seen.into_iter().flatten().min_by_key(|(_, took)| *took) else {
            sleep(RELAY_SOON).await;
            continue;
        };
        let relays = public.relays::<Vec<_>>().into_iter();
        let (near, far): (Vec<_>, Vec<_>) = relays.partition(|relay| relay.url == nearest);
        for relay in near {
            endpoint.insert_relay(relay.url.clone(), relay).await;
        }
        for relay in far {
            endpoint.remove_relay(&relay.url).await;
        }
        while timeout(RELAY_GONE, endpoint.online()).await.is_ok() {
            sleep(RELAY_GONE).await;
        }
    }
}

async fn distance(relay: RelayUrl) -> Option<(RelayUrl, Duration)> {
    let host = relay.host_str()?.trim_end_matches('.').to_owned();
    let mut quickest: Option<Duration> = None;
    for _ in 0..RELAY_TRIES {
        let start = Instant::now();
        if let Ok(Ok(_)) = timeout(RELAY_ANSWERS, TcpStream::connect((host.as_str(), 443))).await {
            let took = start.elapsed();
            quickest = Some(quickest.map_or(took, |quickest| quickest.min(took)));
        }
    }
    Some((relay, quickest?))
}

pub async fn meeting_point(endpoint: &Endpoint, with: EndpointId) -> Option<RelayUrl> {
    timeout(RELAY_WITHIN, endpoint.online()).await.ok();
    let home = endpoint.addr().relay_urls().next().cloned()?;
    if is_public(&home) {
        return Some(home);
    }
    let report = endpoint.net_report().get();
    let seen = report.iter().flat_map(|report| report.relay_latency.iter());
    let nearest = seen.filter(|(_, relay, _)| is_public(relay)).min_by_key(|(_, _, delay)| *delay);
    let relay = nearest.map(|(_, relay, _)| relay.clone());
    let relay = relay.or_else(|| RelayMode::Default.relay_map().urls::<Vec<_>>().into_iter().next())?;
    let (endpoint, addr) = (endpoint.clone(), EndpointAddr::new(with).with_relay_url(relay.clone()));
    tokio::spawn(async move { timeout(PATIENCE, endpoint.connect(addr, HERE)).await.is_ok() });
    Some(relay)
}

async fn greeting(conn: &Connection, recv: &mut RecvStream) -> Result<(String, EndpointAddr, bool, bool)> {
    let Message::Hello { name, addr, quiet, phone } = wire::read(recv).await? else {
        bail!("The other side did not say hello.")
    };
    ensure!(addr.id == conn.remote_id(), "The other side is not who it says it is.");
    Ok((wire::tidy(&name), addr, quiet, phone))
}

async fn find_direct(conn: &Connection) {
    let mut paths = conn.paths_stream();
    let direct = async {
        while let Some(paths) = paths.next().await {
            if paths.iter().any(|path| path.is_selected() && path.is_ip()) {
                return;
            }
        }
    };
    timeout(PUNCH, direct).await.ok();
}

pub async fn follow_path(conn: Connection, road: Arc<Road>, changed: impl Fn(Signal)) {
    let mut paths = conn.paths_stream();
    let (mut before, mut tally) = (None, Tally::default());
    while !matches!(timeout(LOOKS, paths.next()).await, Ok(None)) {
        let now = signal(&conn, &road, &mut tally);
        if let Some(signal) = now.filter(|_| now != before) {
            before = now;
            changed(signal);
        }
    }
}

fn signal(conn: &Connection, road: &Road, tally: &mut Tally) -> Option<Signal> {
    let paths = conn.paths();
    let path = paths.iter().find(|path| path.is_selected())?;
    let (addr, stats) = (path.remote_addr(), path.stats());
    if tally.addr.as_ref() != Some(addr) {
        *tally =
            Tally { addr: Some(addr.clone()), sent: stats.sent_packets, lost: stats.lost_packets, ..Tally::default() };
    }
    let sent = stats.sent_packets.saturating_sub(tally.sent);
    if sent >= ENOUGH {
        tally.loss = stats.lost_packets.saturating_sub(tally.lost) * 100 / sent;
        (tally.sent, tally.lost) = (stats.sent_packets, stats.lost_packets);
    }
    let delay = stats.rtt.as_millis() as u32;
    road.relayed.store(matches!(addr, TransportAddr::Relay(url) if is_public(url)), Relaxed);
    road.weak.store(tally.is_weak(delay), Relaxed);
    road.delay.store(tally.quickest.unwrap_or(delay), Relaxed);
    Some(Signal { way: way(addr), delay: delay / 10 * 10, strength: strength(delay, tally.loss) })
}

impl Tally {
    fn is_weak(&mut self, delay: u32) -> bool {
        let quickest = self.quickest.map_or(delay, |quickest| delay.min(quickest + 5));
        self.quickest = Some(quickest);
        self.weak_for = match self.loss >= LOSING || delay > quickest + LATE {
            true => STAYS_WEAK,
            false => self.weak_for.saturating_sub(1),
        };
        self.weak_for > 0
    }
}

fn way(addr: &TransportAddr) -> Way {
    match addr {
        TransportAddr::Ip(addr) if is_near(addr.ip()) => Way::Near,
        TransportAddr::Ip(_) => Way::Direct,
        TransportAddr::Relay(url) => Way::Relay(url.host_str().and_then(region)),
        _ => Way::Relay(None),
    }
}

fn is_near(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_private() || ip.is_link_local() || ip.is_loopback(),
        IpAddr::V6(ip) => ip.is_unique_local() || ip.is_unicast_link_local() || ip.is_loopback(),
    }
}

fn region(host: &str) -> Option<&'static str> {
    match host.get(..3)? {
        "use" | "usw" => Some("North America"),
        "euc" => Some("Europe"),
        "aps" => Some("Asia"),
        _ => None,
    }
}

fn strength(delay: u32, loss: u64) -> u8 {
    let quick = match delay {
        ..100 => 4,
        100..200 => 3,
        200..400 => 2,
        _ => 1,
    };
    let whole = match loss {
        ..2 => 4,
        2..5 => 3,
        5..10 => 2,
        _ => 1,
    };
    quick.min(whole)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_signal_is_as_strong_as_its_weakest_side() {
        assert_eq!(
            [(20, 0), (150, 0), (20, 7), (900, 0), (20, 40)].map(|(ms, loss)| strength(ms, loss)),
            [4, 3, 2, 1, 1]
        );
    }

    #[test]
    fn a_line_is_weak_until_it_has_been_good_for_a_while() {
        let mut tally = Tally::default();
        assert!(!tally.is_weak(300));
        assert!(!tally.is_weak(40));
        assert!(tally.is_weak(300));
        for _ in 1..STAYS_WEAK {
            assert!(tally.is_weak(40));
        }
        assert!(!tally.is_weak(40));
        tally.loss = LOSING;
        assert!(tally.is_weak(40));
    }

    #[tokio::test]
    async fn an_older_tincan_is_still_reached() {
        let open = |alpns: Vec<Vec<u8>>| async {
            let builder = Endpoint::builder(presets::Minimal).relay_mode(RelayMode::Disabled).alpns(alpns);
            builder.bind_addr((Ipv4Addr::LOCALHOST, 0)).unwrap().bind().await.unwrap()
        };
        let caller = open(alpns()).await;
        for (skipped, newer, renames) in [(2, false, false), (1, true, false), (0, true, true)] {
            let called = open(alpns().split_off(skipped)).await;
            let to = called.bound_sockets().into_iter().map(TransportAddr::Ip);
            let to = EndpointAddr::from_parts(called.id(), to);
            let older = ConnectOptions::new().with_additional_alpns(alpns().split_off(1));
            let calling = async { caller.connect_with_opts(to, ALPN, older).await.unwrap().await.unwrap() };
            let answering = async { called.accept().await.unwrap().await.unwrap() };
            let (ours, theirs) = tokio::join!(calling, answering);
            for road in [Road::to(&ours), Road::to(&theirs)] {
                assert_eq!((road.newer, road.renames), (newer, renames));
            }
        }
    }

    #[test]
    fn a_way_says_where_it_goes() {
        let direct = |addr: &str| way(&TransportAddr::Ip(addr.parse().unwrap()));
        for near in ["192.168.1.4:7", "[::ffff:10.0.0.2]:7", "[fe80::1]:7", "[fd00::1]:7"] {
            assert_eq!(direct(near), Way::Near, "{near}");
        }
        assert_eq!(direct("8.8.8.8:7"), Way::Direct);
        assert_eq!(direct("[2001:4860::1]:7"), Way::Direct);
        let relay = |url: &str| way(&TransportAddr::Relay(url.parse().unwrap()));
        assert_eq!(relay("https://euc1-1.relay.n0.iroh.link."), Way::Relay(Some("Europe")));
        assert_eq!(relay("https://relay.example.org"), Way::Relay(None));
        for url in RelayMode::Default.relay_map().urls::<Vec<_>>() {
            assert!(matches!(way(&TransportAddr::Relay(url)), Way::Relay(Some(_))));
        }
    }
}
