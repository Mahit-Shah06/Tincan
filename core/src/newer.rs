use anyhow::{Context, Result, ensure};
use std::time::Duration;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_websockets::Connector;

const HOST: &str = "github.com";
const PATIENCE: Duration = Duration::from_secs(20);
const MOST_BYTES: u64 = 16 * 1024;

pub async fn newer() -> Result<Option<String>> {
    let latest = timeout(PATIENCE, latest()).await.context("GitHub does not answer")??;
    Ok(is_newer(&latest, env!("CARGO_PKG_VERSION")).then_some(latest))
}

async fn latest() -> Result<String> {
    let stream = TcpStream::connect((HOST, 443)).await?;
    let mut stream = Connector::new()?.wrap(HOST, stream).await?;
    let ask = format!(
        "HEAD /SpreadSheets600/Tincan/releases/latest HTTP/1.1\r\nHost: {HOST}\r\nUser-Agent: Tincan\r\nConnection: close\r\n\r\n"
    );
    stream.write_all(ask.as_bytes()).await?;
    stream.flush().await?;
    let mut answer = Vec::new();
    let mut stream = stream.take(MOST_BYTES);
    while !answer.ends_with(b"\r\n\r\n") {
        ensure!(stream.read_buf(&mut answer).await? > 0, "GitHub said nothing of use");
    }
    version(&String::from_utf8_lossy(&answer)).context("GitHub names no version")
}

fn version(answer: &str) -> Option<String> {
    let mut headers = answer.lines().filter_map(|line| line.split_once(':'));
    let (_, place) = headers.find(|(name, _)| name.eq_ignore_ascii_case("location"))?;
    let version = place.trim().rsplit_once("/releases/tag/v")?.1;
    numbers(version).map(|_| version.into())
}

fn numbers(version: &str) -> Option<[u32; 3]> {
    let numbers: Option<Vec<_>> = version.split('.').map(|number| number.parse().ok()).collect();
    numbers?.try_into().ok()
}

fn is_newer(latest: &str, ours: &str) -> bool {
    numbers(latest).is_some_and(|latest| numbers(ours).is_some_and(|ours| latest > ours))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_newer_version_is_told_apart() {
        let answer =
            |tag: &str| format!("HTTP/1.1 302 Found\r\nLocation: https://github.com/a/b/releases/tag/{tag}\r\n\r\n");
        assert_eq!(version(&answer("v1.10.2")).as_deref(), Some("1.10.2"));
        for tag in ["v1.10", "v1.0.0-beta", "1.0.0", "v1.0.0/../../x", "v1.0.0.0"] {
            assert_eq!(version(&answer(tag)), None);
        }
        assert_eq!(version("HTTP/1.1 200 OK\r\n\r\n"), None);
        assert!(is_newer("1.10.0", "1.9.9") && is_newer("2.0.0", "1.9.9"));
        assert!(!is_newer("1.0.0", "1.0.0") && !is_newer("0.4.0", "1.0.0"));
    }
}
