use anyhow::{Context, Result, bail, ensure};
use data_encoding::HEXLOWER;
use iroh::{PublicKey, Signature};
use sha2::{Digest, Sha256};
use std::{
    env, fs,
    path::{Path, PathBuf},
    process,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use tokio_websockets::{Connector, MaybeTlsStream};

const HOST: &str = "github.com";
const RELEASES: &str = "SpreadSheets600/Tincan/releases";
const PATIENCE: Duration = Duration::from_secs(20);
const MOST_BYTES: usize = 16 * 1024;
const LARGEST_FILE: usize = 200 * 1024 * 1024;
const MOST_HOPS: usize = 4;
const SEAL: &str = "tincan.seal";
const SEALED_BY: &str = "7f7e9b8628fe3cea12c239284fba3525439d62694a0b5ebc7b2050bf4b924204";
const FILE: Option<&str> = if cfg!(all(target_os = "windows", target_arch = "x86_64")) {
    Some("tincan-windows-x64.exe")
} else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
    Some("tincan-linux-x64.tar.gz")
} else if cfg!(all(target_os = "android", target_arch = "aarch64")) {
    Some("tincan-android-arm64.apk")
} else {
    None
};
pub const CAN_UPDATE: bool = FILE.is_some();

pub async fn newer() -> Result<Option<String>> {
    let latest = latest().await?;
    Ok(is_newer(&latest, env!("CARGO_PKG_VERSION")).then_some(latest))
}

pub async fn fetch(version: &str, home: PathBuf, told: impl Fn(u8)) -> Result<PathBuf> {
    let name = FILE.context("there is no file for this system")?;
    ensure!(is_newer(version, env!("CARGO_PKG_VERSION")), "{version} is not newer");
    let seal = download(&at(version, SEAL), MOST_BYTES, |_| {}).await?;
    let sealed = sealed(&String::from_utf8_lossy(&seal), version, name).context("the list of files is not from us")?;
    let file = download(&at(version, name), LARGEST_FILE, told).await?;
    tokio::task::spawn_blocking(move || {
        ensure!(HEXLOWER.encode(&Sha256::digest(&file)) == sealed, "the file is not the one we made");
        install(&home, &file)
    })
    .await?
}

pub fn tidy() {
    if let Ok(program) = env::current_exe() {
        fs::remove_file(program.with_extension("old")).ok();
    }
}

fn at(version: &str, name: &str) -> String {
    format!("https://{HOST}/{RELEASES}/download/v{version}/{name}")
}

async fn latest() -> Result<String> {
    let answer = ask("HEAD", HOST, &format!("{RELEASES}/latest")).await?;
    version(&answer.head).context("GitHub names no version")
}

pub struct Answer {
    pub head: String,
    pub body: Vec<u8>,
    pub stream: MaybeTlsStream<TcpStream>,
}

impl Answer {
    pub fn is_good(&self) -> bool {
        self.head.split(' ').nth(1) == Some("200")
    }
}

pub async fn ask(method: &str, host: &str, path: &str) -> Result<Answer> {
    let asking = async { ask_over(TcpStream::connect((host, 443)).await?, method, host, path).await };
    timeout(PATIENCE, asking).await.context("GitHub does not answer")?
}

pub async fn ask_over(stream: TcpStream, method: &str, host: &str, path: &str) -> Result<Answer> {
    let mut stream = Connector::new()?.wrap(host, stream).await?;
    let ask = format!("{method} /{path} HTTP/1.1\r\nHost: {host}\r\nUser-Agent: Tincan\r\nConnection: close\r\n\r\n");
    stream.write_all(ask.as_bytes()).await?;
    stream.flush().await?;
    let mut answer = Vec::new();
    let end = loop {
        if let Some(at) = answer.windows(4).position(|end| end == b"\r\n\r\n") {
            break at + 4;
        }
        let goes_on = answer.len() < MOST_BYTES && stream.read_buf(&mut answer).await? > 0;
        ensure!(goes_on, "the answer is of no use");
    };
    let body = answer.split_off(end);
    Ok(Answer { head: String::from_utf8_lossy(&answer).into(), body, stream })
}

async fn download(place: &str, largest: usize, told: impl Fn(u8)) -> Result<Vec<u8>> {
    let mut place = place.to_owned();
    for _ in 0..MOST_HOPS {
        let (host, path) = place
            .strip_prefix("https://")
            .and_then(|place| place.split_once('/'))
            .context("GitHub points somewhere strange")?;
        let answer = ask("GET", host, path).await?;
        let good = answer.is_good();
        let Answer { head, mut body, mut stream } = answer;
        if let Some(next) = header(&head, "location") {
            place = next.into();
            continue;
        }
        ensure!(good, "GitHub does not have the file");
        let length: usize = header(&head, "content-length").context("GitHub names no size")?.parse()?;
        ensure!((1..=largest).contains(&length), "the file has a strange size");
        body.reserve_exact(length.saturating_sub(body.len()));
        let mut last = 0;
        while body.len() < length {
            let read = timeout(PATIENCE, stream.read_buf(&mut body)).await.context("GitHub stopped answering")??;
            ensure!(read > 0, "the download broke off");
            let part = (body.len() * 100 / length) as u8;
            if part != last {
                told(part);
                last = part;
            }
        }
        body.truncate(length);
        return Ok(body);
    }
    bail!("GitHub sends us around in circles")
}

pub fn header<'a>(head: &'a str, name: &str) -> Option<&'a str> {
    let mut headers = head.lines().filter_map(|line| line.split_once(':'));
    headers.find(|(header, _)| header.eq_ignore_ascii_case(name)).map(|(_, value)| value.trim())
}

fn sealed(seal: &str, version: &str, name: &str) -> Option<String> {
    let (signature, list) = seal.split_once('\n')?;
    let signature = HEXLOWER.decode(signature.as_bytes()).ok()?.try_into().ok()?;
    let key: PublicKey = SEALED_BY.parse().ok()?;
    key.verify(list.as_bytes(), &Signature::from_bytes(&signature)).ok()?;
    let mut lines = list.lines();
    if lines.next()? != format!("tincan {version}") {
        return None;
    }
    let (hash, _) = lines.filter_map(|line| line.split_once("  ")).find(|(_, file)| *file == name)?;
    Some(hash.into())
}

fn install(home: &Path, file: &[u8]) -> Result<PathBuf> {
    if cfg!(target_os = "android") {
        let package = home.join("update.apk");
        fs::write(&package, file)?;
        return Ok(package);
    }
    let program = env::current_exe()?;
    let fresh = program.with_extension("new");
    unpack(home, file, &fresh).with_context(|| format!("{} could not be written", fresh.display()))?;
    fs::set_permissions(&fresh, fs::metadata(&program)?.permissions())?;
    swap(&program, &fresh)?;
    Ok(program)
}

fn unpack(home: &Path, file: &[u8], fresh: &Path) -> Result<()> {
    if !cfg!(target_os = "linux") {
        fs::write(fresh, file)?;
        return Ok(fs::File::options().write(true).open(fresh)?.sync_all()?);
    }
    let program = fs::File::create(fresh)?;
    let archive = home.join("update.tar.gz");
    fs::write(&archive, file)?;
    let mut tar = process::Command::new("tar");
    tar.arg("-xzOf").arg(&archive).arg("tincan/tincan").stdout(program.try_clone()?);
    let unpacked = tar.status();
    fs::remove_file(&archive)?;
    ensure!(unpacked?.success(), "tar could not unpack it");
    Ok(program.sync_all()?)
}

fn swap(program: &Path, fresh: &Path) -> Result<()> {
    let old = program.with_extension("old");
    fs::rename(program, &old)?;
    if let Err(error) = fs::rename(fresh, program) {
        fs::rename(&old, program)?;
        return Err(error.into());
    }
    Ok(())
}

fn version(head: &str) -> Option<String> {
    let version = header(head, "location")?.rsplit_once("/releases/tag/v")?.1;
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

    const SEALED: &str = "\
5233f9ea989b345e124146b27d47d3ae1b6c0863cd720bb50ed9015ea257f370b9d787abc1fb79527dfd02fabc942d83e23ebe89873374d6a56b87c9031a9e00
tincan 0.0.0
23ca849f771dd65cc66b88579432b10c10a7caa3bcd8b481939dce7c0b76c812  tincan-android-arm64.apk
4d67b2afe8ae18d054825e82295cfd29d242fdd9c6874137783c3846bdff05bf  tincan-linux-x64.tar.gz
6bdd4737e7d73eb6d3fb160d0f4c60c5eaef576d5953569cdab0285f74fd0f99  tincan-windows-x64.exe
";

    #[test]
    fn only_a_sealed_file_of_that_version_is_taken() {
        let name = "tincan-linux-x64.tar.gz";
        let hash = "4d67b2afe8ae18d054825e82295cfd29d242fdd9c6874137783c3846bdff05bf";
        assert_eq!(sealed(SEALED, "0.0.0", name).as_deref(), Some(hash));
        assert_eq!(sealed(SEALED, "0.0.1", name), None);
        assert_eq!(sealed(SEALED, "0.0.0", "tincan-macos-arm64.zip"), None);
        assert_eq!(sealed(&SEALED.replace("4d67", "4d68"), "0.0.0", name), None);
        assert_eq!(sealed(&SEALED.replace("tincan 0.0.0", "tincan 0.0.1"), "0.0.1", name), None);
        assert_eq!(sealed(&SEALED.replacen("5233", "5234", 1), "0.0.0", name), None);
        assert_eq!(sealed("", "0.0.0", name), None);
    }

    #[test]
    fn a_new_program_takes_the_place_of_the_old_one() {
        let folder = tempfile::tempdir().unwrap();
        let (program, fresh) = (folder.path().join("tincan.exe"), folder.path().join("tincan.new"));
        fs::write(&program, "old").unwrap();
        assert!(swap(&program, &fresh).is_err());
        assert_eq!(fs::read(&program).unwrap(), b"old");
        fs::write(&fresh, "new").unwrap();
        swap(&program, &fresh).unwrap();
        assert_eq!(fs::read(&program).unwrap(), b"new");
        assert_eq!(fs::read(folder.path().join("tincan.old")).unwrap(), b"old");
    }

    #[tokio::test]
    #[ignore = "needs GitHub"]
    async fn a_file_arrives_from_github() {
        let place = at("1.0.0", "tincan-macos-arm64.zip");
        let last = std::sync::atomic::AtomicU8::new(0);
        let told = |part| last.store(part, std::sync::atomic::Ordering::Relaxed);
        let file = download(&place, LARGEST_FILE, told).await.unwrap();
        assert_eq!((file.len(), last.into_inner()), (12_397_766, 100));
        assert_eq!(
            HEXLOWER.encode(&Sha256::digest(&file)),
            "74599f01235b4f0c595c4fd927d746ea8646edbf447c56aa00bddc62bbd32744"
        );
        assert!(download(&place, 1000, |_| {}).await.is_err());
        assert!(download(&at("1.0.0", "nothing"), LARGEST_FILE, |_| {}).await.is_err());
    }
}
