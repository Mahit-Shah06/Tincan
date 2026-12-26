use crate::{
    newer::{Answer, ask_over, header},
    wire::plain,
};
use anyhow::{Context, Result, bail, ensure};
use http::Uri;
use std::{
    collections::HashMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    time::Duration,
};
use tokio::{
    io::AsyncReadExt,
    net::{TcpStream, lookup_host},
    time::timeout,
};

const PATIENCE: Duration = Duration::from_secs(20);
const MOST_HOPS: usize = 5;
const LARGEST_PAGE: usize = 1024 * 1024;
const LARGEST_PICTURE: usize = 5 * 1024 * 1024;
const LONGEST_SITE: usize = 60;
const LONGEST_TITLE: usize = 200;
const LONGEST_ABOUT: usize = 300;
const FILMS: [&str; 5] = ["youtube.com", "www.youtube.com", "m.youtube.com", "music.youtube.com", "youtu.be"];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Look {
    Small,
    Large,
    Film,
}

#[derive(Clone, Debug)]
pub struct Peek {
    pub site: String,
    pub title: String,
    pub about: String,
    pub look: Look,
    pub picture: Option<Vec<u8>>,
}

pub async fn peek(link: &str) -> Result<Peek> {
    timeout(PATIENCE, look(link)).await.context("the website does not answer")?
}

async fn look(link: &str) -> Result<Peek> {
    let spot = Spot::read(link, None)?;
    if FILMS.contains(&spot.host.as_str())
        && let Ok(film) = film(&spot).await
    {
        return Ok(film);
    }
    let (spot, kind, body) = get(spot).await?;
    let host = spot.host.strip_prefix("www.").unwrap_or(&spot.host).to_owned();
    if kind.starts_with("image/") {
        let (title, about) = (String::new(), String::new());
        return Ok(Peek { site: host, title, about, look: Look::Large, picture: Some(body) });
    }
    let page = String::from_utf8_lossy(&body);
    let told = told(&page);
    let first = |names: &[&str]| names.iter().find_map(|name| told.get(*name)).map(String::as_str);
    let title = first(&["og:title", "twitter:title"]).or(told.get("title").map(String::as_str)).unwrap_or_default();
    let title = tidy(title, LONGEST_TITLE);
    ensure!(!title.is_empty(), "the page has no title");
    let look = match (first(&["og:type"]), first(&["twitter:card"])) {
        (Some(kind), _) if kind.starts_with("video") => Look::Film,
        (_, Some("summary_large_image" | "player")) => Look::Large,
        _ => Look::Small,
    };
    let picture = first(&["og:image:secure_url", "og:image", "og:image:url", "twitter:image", "twitter:image:src"]);
    Ok(Peek {
        site: tidy(first(&["og:site_name"]).unwrap_or(&host), LONGEST_SITE),
        title,
        about: tidy(
            first(&["og:description", "twitter:description", "description"]).unwrap_or_default(),
            LONGEST_ABOUT,
        ),
        look,
        picture: match picture {
            Some(picture) => fetch_picture(picture, &spot).await,
            None => None,
        },
    })
}

async fn film(spot: &Spot) -> Result<Peek> {
    let link = percent(&format!("https://{}/{}", spot.host, spot.path), |byte| byte.is_ascii_alphanumeric());
    let asks = Spot { host: "www.youtube.com".into(), path: format!("oembed?format=json&url={link}") };
    let (spot, _, body) = get(asks).await?;
    let film: serde_json::Value = serde_json::from_slice(&body)?;
    let part = |name: &str, most| tidy(film[name].as_str().unwrap_or_default(), most);
    let title = part("title", LONGEST_TITLE);
    ensure!(!title.is_empty(), "the film has no title");
    Ok(Peek {
        site: "YouTube".into(),
        title,
        about: part("author_name", LONGEST_ABOUT),
        look: Look::Film,
        picture: match film["thumbnail_url"].as_str() {
            Some(picture) => fetch_picture(picture, &spot).await,
            None => None,
        },
    })
}

async fn fetch_picture(link: &str, page: &Spot) -> Option<Vec<u8>> {
    let (_, kind, body) = get(Spot::read(link, Some(page)).ok()?).await.ok()?;
    kind.starts_with("image/").then_some(body)
}

struct Spot {
    host: String,
    path: String,
}

impl Spot {
    fn read(link: &str, page: Option<&Self>) -> Result<Self> {
        let link = percent(link.trim(), |byte| byte.is_ascii_graphic());
        let link = link.split('#').next().unwrap_or_default();
        let whole = match (link.split_once("://"), page) {
            (Some(("https" | "http", rest)), _) => format!("https://{rest}"),
            (None, Some(_)) if link.starts_with("//") => format!("https:{link}"),
            (None, Some(page)) if link.starts_with('/') => format!("https://{}{link}", page.host),
            (None, Some(page)) => {
                let path = page.path.split('?').next().unwrap_or_default();
                let folder = path.rsplit_once('/').map_or(String::new(), |(folder, _)| format!("{folder}/"));
                format!("https://{}/{folder}{link}", page.host)
            }
            _ => bail!("that is no link to a website"),
        };
        let uri: Uri = whole.parse()?;
        let host = uri.host().context("the link names no website")?.to_lowercase();
        ensure!(host.contains('.') && uri.port_u16().is_none_or(|port| port == 443), "that is no public website");
        let path = uri.path_and_query().map_or("", |path| path.as_str()).trim_start_matches('/').to_owned();
        Ok(Self { host, path })
    }

    async fn ask(&self) -> Result<Answer> {
        let places: Vec<_> =
            lookup_host((self.host.as_str(), 443)).await?.filter(|place| is_public(place.ip())).collect();
        ensure!(!places.is_empty(), "that is no public website");
        ask_over(TcpStream::connect(&places[..]).await?, "GET", &self.host, &self.path).await
    }
}

async fn get(mut spot: Spot) -> Result<(Spot, String, Vec<u8>)> {
    for _ in 0..MOST_HOPS {
        let answer = spot.ask().await?;
        if let Some(next) = header(&answer.head, "location") {
            spot = Spot::read(next, Some(&spot))?;
            continue;
        }
        ensure!(answer.is_good(), "the website does not have it");
        ensure!(header(&answer.head, "content-encoding").is_none_or(|how| how == "identity"), "it is packed");
        let kind = header(&answer.head, "content-type").unwrap_or_default().to_lowercase();
        let is_page = ["text/html", "application/xhtml+xml"].iter().any(|page| kind.starts_with(page));
        let most = match kind.as_str() {
            _ if is_page => LARGEST_PAGE,
            kind if kind.starts_with("application/json") => LARGEST_PAGE,
            kind if kind.starts_with("image/") => LARGEST_PICTURE,
            _ => bail!("it is neither a page nor a picture"),
        };
        let body = read(answer, most, is_page).await?;
        return Ok((spot, kind, body));
    }
    bail!("the website sends us around in circles")
}

async fn read(answer: Answer, most: usize, is_page: bool) -> Result<Vec<u8>> {
    let Answer { head, mut body, mut stream } = answer;
    let is_chunked = header(&head, "transfer-encoding").is_some_and(|how| how.eq_ignore_ascii_case("chunked"));
    let length = header(&head, "content-length").and_then(|length| length.parse::<usize>().ok());
    ensure!(is_page || length.is_none_or(|length| length <= most), "it is too large");
    let mut looked = 0;
    loop {
        let from = looked;
        looked = body.len().saturating_sub(b"</head".len());
        let is_all = match is_chunked {
            true => body.ends_with(b"0\r\n\r\n"),
            false => length.is_some_and(|length| body.len() >= length),
        };
        if is_all || (is_page && body[from..].windows(6).any(|end| end.eq_ignore_ascii_case(b"</head"))) {
            break;
        }
        if body.len() > most {
            ensure!(is_page, "it is too large");
            break;
        }
        if !matches!(stream.read_buf(&mut body).await, Ok(1..)) {
            break;
        }
    }
    Ok(if is_chunked { joined(&body) } else { body })
}

fn joined(mut chunks: &[u8]) -> Vec<u8> {
    let mut whole = Vec::with_capacity(chunks.len());
    while let Some(end) = chunks.windows(2).position(|end| end == b"\r\n") {
        let size = String::from_utf8_lossy(&chunks[..end]);
        let size = size.split(';').next().unwrap_or_default().trim();
        let Ok(size @ 1..) = usize::from_str_radix(size, 16) else { break };
        let rest = &chunks[end + 2..];
        whole.extend_from_slice(&rest[..size.min(rest.len())]);
        chunks = rest.get(size.saturating_add(2)..).unwrap_or_default();
    }
    whole
}

fn is_public(address: IpAddr) -> bool {
    match address {
        IpAddr::V4(address) => is_public_v4(address),
        IpAddr::V6(address) => match address.to_ipv4_mapped() {
            Some(address) => is_public_v4(address),
            None => is_public_v6(address),
        },
    }
}

fn is_public_v4(address: Ipv4Addr) -> bool {
    let is_kept_back = match address.octets() {
        [0 | 240.., ..] | [192, 0, 0, _] | [198, 18 | 19, ..] => true,
        [100, second, ..] => second & 0xC0 == 64,
        _ => false,
    };
    !(is_kept_back
        || address.is_private()
        || address.is_loopback()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_documentation())
}

fn is_public_v6(address: Ipv6Addr) -> bool {
    match address.segments() {
        [0x2001, 0 | 0xDB8, ..] | [0x2002, ..] => false,
        [first, ..] => first & 0xE000 == 0x2000,
    }
}

fn percent(text: &str, stays: impl Fn(u8) -> bool) -> String {
    let letter = |byte: u8| if stays(byte) { char::from(byte).to_string() } else { format!("%{byte:02X}") };
    text.bytes().map(letter).collect()
}

fn tidy(text: &str, most: usize) -> String {
    plain(&text.split_whitespace().collect::<Vec<_>>().join(" "), most)
}

fn told(page: &str) -> HashMap<String, String> {
    let lower = page.to_ascii_lowercase();
    let mut told = HashMap::new();
    if let Some(at) = lower.find("<title")
        && let Some(opened) = lower[at..].find('>').map(|end| at + end + 1)
        && let Some(end) = lower[opened..].find("</title")
    {
        told.insert("title".into(), unescaped(&page[opened..opened + end]));
    }
    let mut from = 0;
    while let Some(at) = lower[from..].find("<meta") {
        let start = from + at + "<meta".len();
        let (mut given, end) = attributes(&page[start..]);
        from = start + end;
        if let Some(name) = given.remove("property").or_else(|| given.remove("name"))
            && let Some(content) = given.remove("content").filter(|content| !content.trim().is_empty())
        {
            told.entry(name.to_lowercase()).or_insert_with(|| unescaped(&content));
        }
    }
    told
}

fn attributes(tag: &str) -> (HashMap<String, String>, usize) {
    let mut given = HashMap::new();
    let mut rest = tag;
    loop {
        rest = rest.trim_start_matches(|letter: char| letter.is_whitespace() || letter == '/');
        if rest.is_empty() || rest.starts_with('>') {
            return (given, tag.len() - rest.len());
        }
        let ends = |letter: char| letter.is_whitespace() || matches!(letter, '=' | '>' | '/');
        let end = rest.char_indices().skip(1).find(|(_, letter)| ends(*letter)).map_or(rest.len(), |(at, _)| at);
        let name = rest[..end].to_ascii_lowercase();
        rest = rest[end..].trim_start();
        let mut value = "";
        if let Some(after) = rest.strip_prefix('=') {
            let after = after.trim_start();
            let quote = after.chars().next().filter(|quote| matches!(quote, '"' | '\''));
            (value, rest) = match quote {
                Some(quote) => after[1..].split_once(quote).unwrap_or((&after[1..], "")),
                None => after.split_at(
                    after.find(|letter: char| letter.is_whitespace() || letter == '>').unwrap_or(after.len()),
                ),
            };
        }
        given.entry(name).or_insert_with(|| value.to_owned());
    }
}

fn unescaped(text: &str) -> String {
    let mut whole = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        whole.push_str(&rest[..at]);
        rest = &rest[at..];
        let named = rest[1..].split_once(';').filter(|(name, _)| name.len() <= 8);
        match named.and_then(|(name, after)| Some((letter(name)?, after))) {
            Some((letter, after)) => {
                whole.push(letter);
                rest = after;
            }
            None => {
                whole.push('&');
                rest = &rest[1..];
            }
        }
    }
    whole + rest
}

fn letter(name: &str) -> Option<char> {
    if let Some(number) = name.strip_prefix('#') {
        let hex = number.strip_prefix(['x', 'X']).map(|hex| u32::from_str_radix(hex, 16));
        return char::from_u32(hex.unwrap_or_else(|| number.parse()).ok()?);
    }
    Some(match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => ' ',
        "ndash" => '–',
        "mdash" => '—',
        "hellip" => '…',
        "middot" => '·',
        "bull" => '•',
        "lsquo" => '‘',
        "rsquo" => '’',
        "ldquo" => '“',
        "rdquo" => '”',
        "laquo" => '«',
        "raquo" => '»',
        "copy" => '©',
        "reg" => '®',
        "trade" => '™',
        _ => return None,
    })
}
