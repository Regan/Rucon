use std::{
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

#[derive(PartialEq, Eq)]
struct Stamp {
    modified: SystemTime,
    bytes: u64,
}

impl Stamp {
    fn read(path: &Path, ttl: Option<Duration>) -> Option<Self> {
        let meta = fs::metadata(path).ok()?;
        let modified = meta.modified().ok()?;
        if let Some(ttl) = ttl
            && modified.elapsed().ok()? >= ttl
        {
            return None;
        }
        Some(Self {
            modified,
            bytes: meta.len(),
        })
    }
}

/// A changed, invalid file clears its previous contents. Do not retain a stale
/// identity or a previously shared profile while a replacement is unreadable.
pub(super) struct Cache<T> {
    path: PathBuf,
    stamp: Option<Stamp>,
    value: Option<T>,
}

impl<T> Cache<T> {
    pub(super) fn new(path: PathBuf) -> Self {
        Self {
            path,
            stamp: None,
            value: None,
        }
    }

    pub(super) fn value(&self) -> Option<&T> {
        self.value.as_ref()
    }

    pub(super) fn invalid(&self) -> bool {
        self.stamp.is_some() && self.value.is_none()
    }

    pub(super) fn refresh(&mut self, ttl: Option<Duration>, load: fn(&Path) -> Option<T>) -> bool {
        let stamp = Stamp::read(&self.path, ttl);
        if self.stamp == stamp {
            return false;
        }
        self.value = stamp.as_ref().and_then(|_| load(&self.path));
        self.stamp = stamp;
        true
    }
}
