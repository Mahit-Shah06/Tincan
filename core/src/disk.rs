use crate::saved;
use anyhow::{Context, Result};
use std::{
    collections::HashSet,
    fs,
    io::{ErrorKind, Write},
    path::{Path, PathBuf},
    sync::mpsc,
};

enum Work {
    Replace(PathBuf, Vec<u8>),
    Append(PathBuf, Vec<u8>),
    Remove(PathBuf),
    Settle(mpsc::Sender<()>),
}

impl Work {
    fn path(&self) -> Option<&Path> {
        match self {
            Self::Replace(path, _) | Self::Append(path, _) | Self::Remove(path) => Some(path),
            Self::Settle(_) => None,
        }
    }

    fn starts_over(&self) -> bool {
        matches!(self, Self::Replace(..) | Self::Remove(_))
    }

    fn run(self) -> Result<()> {
        match self {
            Self::Replace(path, bytes) => {
                fs::create_dir_all(path.parent().unwrap_or(&path))?;
                saved::replace(&path, &bytes)
            }
            Self::Append(path, bytes) => {
                let mut options = fs::OpenOptions::new();
                options.create(true).append(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                Ok(options.open(path)?.write_all(&bytes)?)
            }
            Self::Remove(path) => match fs::remove_file(path) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
                _ => Ok(()),
            },
            Self::Settle(done) => {
                done.send(()).ok();
                Ok(())
            }
        }
    }
}

#[derive(Clone)]
pub struct Disk(mpsc::Sender<Work>);

impl Disk {
    pub fn start(trouble: impl Fn(String) + Send + 'static) -> Result<Self> {
        let (work, waiting) = mpsc::channel::<Work>();
        let run = move || {
            while let Ok(first) = waiting.recv() {
                for work in worth_doing(std::iter::once(first).chain(waiting.try_iter()).collect()) {
                    if let Err(error) = work.run() {
                        trouble(format!("Something could not be saved: {error:#}"));
                    }
                }
            }
        };
        std::thread::Builder::new().name("tincan-disk".into()).spawn(run).context("nothing can be saved")?;
        Ok(Self(work))
    }

    pub fn replace(&self, path: PathBuf, bytes: Vec<u8>) {
        self.0.send(Work::Replace(path, bytes)).ok();
    }

    pub fn append(&self, path: PathBuf, bytes: Vec<u8>) {
        self.0.send(Work::Append(path, bytes)).ok();
    }

    pub fn remove(&self, path: PathBuf) {
        self.0.send(Work::Remove(path)).ok();
    }

    pub fn settle(&self) {
        let (done, settled) = mpsc::channel();
        if self.0.send(Work::Settle(done)).is_ok() {
            settled.recv().ok();
        }
    }
}

fn worth_doing(batch: Vec<Work>) -> Vec<Work> {
    let mut starts_over = HashSet::new();
    let mut left: Vec<_> = batch
        .into_iter()
        .rev()
        .filter(|work| {
            let Some(path) = work.path() else { return true };
            let needed = !starts_over.contains(path);
            if work.starts_over() {
                starts_over.insert(path.to_path_buf());
            }
            needed
        })
        .collect();
    left.reverse();
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_stays_is_written() {
        let (one, two) = (PathBuf::from("one"), PathBuf::from("two"));
        let batch = vec![
            Work::Append(one.clone(), vec![1]),
            Work::Replace(two.clone(), vec![2]),
            Work::Replace(one.clone(), vec![3]),
            Work::Append(one.clone(), vec![4]),
            Work::Remove(two.clone()),
        ];
        let left: Vec<_> = worth_doing(batch)
            .into_iter()
            .map(|work| match work {
                Work::Replace(path, bytes) | Work::Append(path, bytes) => (path, bytes),
                Work::Remove(path) => (path, vec![]),
                Work::Settle(_) => unreachable!(),
            })
            .collect();
        assert_eq!(left, [(one.clone(), vec![3]), (one, vec![4]), (two, vec![])]);
    }
}
