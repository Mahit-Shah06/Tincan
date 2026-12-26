use crate::node::Heard;
use anyhow::{Context, Result, anyhow, bail, ensure};
use argon2::{Algorithm, Argon2, Params, Version};
use data_encoding::HEXLOWER;
use futures::{SinkExt, StreamExt};
use http::{HeaderValue, Uri, header::AUTHORIZATION};
use iroh::{EndpointId, RelayUrl, SecretKey};
use serde::{Deserialize, Serialize};
use std::{
    fmt,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::{
    sync::mpsc,
    time::{MissedTickBehavior, interval, sleep, timeout},
};
use tokio_websockets::{ClientBuilder, Limits, Message};

const HOME: &str = "https://tincan.spreadsheets600.workers.dev";
const PATIENCE: Duration = Duration::from_secs(20);
const PING: Duration = Duration::from_secs(25);
const SILENCE: Duration = Duration::from_secs(60);
const SOON: Duration = Duration::from_secs(2);
const LATE: Duration = Duration::from_secs(120);

#[derive(Serialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Ask {
    Join { name: String, proof: String },
    Enter { name: String, proof: String },
    Renew { proof: String },
    Leave,
    Who { name: String },
    Profile { title: String, line: String, photo: String },
    Knock { to: Whom, look: bool },
    Answer { to: EndpointId, relay: RelayUrl, home: Option<RelayUrl>, settles: bool },
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Whom {
    Key(EndpointId),
    Name(String),
}

impl fmt::Display for Whom {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Key(key) => write!(f, "{}", key.fmt_short()),
            Self::Name(name) => write!(f, "@{name}"),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(tag = "t", rename_all = "lowercase")]
pub enum Note {
    In {
        name: Option<String>,
        relays: Option<Vec<String>>,
    },
    Welcome {
        name: String,
    },
    Taken {
        name: String,
    },
    Wrong,
    Locked,
    Renewed,
    Published,
    Who {
        name: String,
        title: Option<String>,
        line: String,
        photo: String,
    },
    Knocked {
        to: Whom,
    },
    Nobody {
        to: Whom,
    },
    Knock {
        key: EndpointId,
        name: Option<String>,
        #[serde(default)]
        look: bool,
    },
    Answered {
        key: EndpointId,
        name: Option<String>,
        relay: RelayUrl,
        home: Option<RelayUrl>,
    },
    Gone {
        key: EndpointId,
    },
    Settled {
        key: EndpointId,
    },
    Slower,
    Now {
        at: u64,
    },
    #[serde(skip)]
    Shut,
}

pub fn is_username(name: &str) -> bool {
    (3..=20).contains(&name.len())
        && name.starts_with(|c: char| c.is_ascii_lowercase())
        && name.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

pub fn is_password(password: &str) -> bool {
    (10..=200).contains(&password.chars().count())
}

pub fn proof(name: &str, password: &str) -> Result<String> {
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|error| anyhow!("{error}"))?;
    let mut proof = [0; 32];
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), format!("tincan-account/1 {name}").as_bytes(), &mut proof)
        .map_err(|error| anyhow!("{error}"))?;
    Ok(HEXLOWER.encode(&proof))
}

pub async fn stay(key: SecretKey, mut asks: mpsc::UnboundedReceiver<Ask>, heard: mpsc::Sender<Heard>) {
    let mut skew = 0;
    let mut wait = SOON;
    loop {
        let began = Instant::now();
        if let Err(error) = visit(&key, &mut skew, &mut asks, &heard).await {
            log::info!("the server is not reached: {error:#}");
        }
        if heard.send(Heard::Desk(Note::Shut)).await.is_err() || asks.is_closed() {
            return;
        }
        if began.elapsed() > SILENCE {
            wait = SOON;
        }
        sleep(wait).await;
        wait = (wait * 2).min(LATE);
    }
}

async fn visit(
    key: &SecretKey,
    skew: &mut i64,
    asks: &mut mpsc::UnboundedReceiver<Ask>,
    heard: &mpsc::Sender<Heard>,
) -> Result<()> {
    let home = std::env::var("TINCAN_SERVER").unwrap_or(HOME.into());
    let uri: Uri = format!("{}/desk", home.replacen("http", "ws", 1)).parse()?;
    let host = uri.authority().context("the server has no address")?.as_str();
    let now = SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis() as i64;
    let me = key.public();
    let at = now + *skew;
    let signature = key.sign(format!("tincan-desk/1 {host} {me} {at}").as_bytes());
    let mut proof = HeaderValue::from_str(&format!("Tincan {me} {at} {}", HEXLOWER.encode(&signature.to_bytes())))?;
    proof.set_sensitive(true);
    let door = ClientBuilder::from_uri(uri)
        .limits(Limits::default().max_payload_len(Some(64 * 1024)))
        .add_header(AUTHORIZATION, proof)?;
    let (mut socket, _) = timeout(PATIENCE, door.connect()).await.context("no answer")??;

    let mut ping = interval(PING);
    ping.set_missed_tick_behavior(MissedTickBehavior::Delay);
    let mut last = Instant::now();
    loop {
        tokio::select! {
            ask = asks.recv() => {
                let Some(ask) = ask else { return Ok(socket.close().await?) };
                socket.send(Message::text(serde_json::to_string(&ask)?)).await?;
            }
            _ = ping.tick() => {
                ensure!(last.elapsed() < SILENCE, "it went silent");
                socket.send(Message::text("ping")).await?;
            }
            message = socket.next() => {
                let message = message.context("it closed the connection")??;
                last = Instant::now();
                let Some(text) = message.as_text().filter(|text| *text != "pong") else { continue };
                match serde_json::from_str(text)? {
                    Note::Now { at } => {
                        *skew = at as i64 - now;
                        bail!("this clock is off");
                    }
                    note => heard.send(Heard::Desk(note)).await.ok().context("nobody listens")?,
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notes_are_read_and_asks_are_written() {
        let key = SecretKey::from_bytes(&[7; 32]).public();
        let note = serde_json::from_str(&format!(r#"{{"t":"knock","key":"{key}","name":null,"look":true}}"#)).unwrap();
        assert!(matches!(note, Note::Knock { key: from, name: None, look: true } if from == key));
        let note = serde_json::from_str(r#"{"t":"nobody","to":"asha"}"#).unwrap();
        assert!(matches!(note, Note::Nobody { to: Whom::Name(name) } if name == "asha"));
        let note = serde_json::from_str(r#"{"t":"in","name":null}"#).unwrap();
        assert!(matches!(note, Note::In { name: None, relays: None }));
        let note = serde_json::from_str(r#"{"t":"in","name":"asha","relays":["https://one.example"]}"#).unwrap();
        assert!(matches!(note, Note::In { relays: Some(relays), .. } if relays == ["https://one.example"]));
        let note = format!(r#"{{"t":"answered","key":"{key}","name":null,"relay":"https://one.example"}}"#);
        assert!(matches!(serde_json::from_str(&note).unwrap(), Note::Answered { home: None, .. }));
        let ask = Ask::Knock { to: Whom::Key(key), look: false };
        assert_eq!(serde_json::to_string(&ask).unwrap(), format!(r#"{{"t":"knock","to":"{key}","look":false}}"#));
        assert_eq!(serde_json::to_string(&Ask::Leave).unwrap(), r#"{"t":"leave"}"#);
        assert!(matches!(serde_json::from_str(r#"{"t":"wrong","name":"asha"}"#).unwrap(), Note::Wrong));
        assert!(is_username("asha_7") && !is_username("Asha") && !is_username("7asha") && !is_username("as"));
    }

    #[test]
    fn a_proof_depends_on_the_name_and_the_password() {
        let first = proof("asha", "biscuits in a tin").unwrap();
        assert_eq!(first.len(), 64);
        assert_eq!(first, proof("asha", "biscuits in a tin").unwrap());
        assert_ne!(first, proof("ben", "biscuits in a tin").unwrap());
        assert_ne!(first, proof("asha", "biscuits in a box").unwrap());
        assert!(is_password("0123456789") && !is_password("012345678"));
    }
}
