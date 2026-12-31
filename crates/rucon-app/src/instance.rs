//! Safe single-instance lock file preventing competing Rucon processes from
//! fighting over global hotkeys, Riot API rate limits, or local JSON caches.

use std::{
    env,
    fs::{self, File, OpenOptions, TryLockError},
    path::{Path, PathBuf},
};

pub(crate) struct SingleInstance {
    _lock: File,
}

pub(crate) enum AcquireResult {
    Primary(Option<SingleInstance>),
    AlreadyRunning,
}

fn default_lock_path() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Rucon/rucon.lock"))
}

pub(crate) fn acquire() -> AcquireResult {
    match default_lock_path() {
        Some(path) => acquire_at(&path),
        None => AcquireResult::Primary(None),
    }
}

fn acquire_at(path: &Path) -> AcquireResult {
    if let Some(dir) = path.parent()
        && fs::create_dir_all(dir).is_err()
    {
        return AcquireResult::Primary(None);
    }
    let Ok(file) = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
    else {
        return AcquireResult::Primary(None);
    };
    match file.try_lock() {
        Ok(()) => AcquireResult::Primary(Some(SingleInstance { _lock: file })),
        Err(TryLockError::WouldBlock) => AcquireResult::AlreadyRunning,
        Err(TryLockError::Error(_)) => AcquireResult::Primary(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exclusive_lock_blocks_second_instance_until_released() {
        let path = std::env::temp_dir().join(format!("rucon-instance-{}.lock", std::process::id()));
        let AcquireResult::Primary(Some(first)) = acquire_at(&path) else {
            panic!("expected primary instance lock");
        };
        assert!(matches!(acquire_at(&path), AcquireResult::AlreadyRunning));
        drop(first);
        let second = acquire_at(&path);
        assert!(matches!(second, AcquireResult::Primary(Some(_))));
        drop(second);
        let _ = fs::remove_file(path);
    }
}
