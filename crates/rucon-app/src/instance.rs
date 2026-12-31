//! Safe single-instance lock file preventing competing Rucon processes from
//! fighting over global hotkeys, Riot API rate limits, or local JSON caches.
//!
//! Uses a sibling `rucon.wake` file (because Windows `File::try_lock()` blocks
//! cross-process reads on `rucon.lock`) holding `<port>:<nonce>` so a second
//! launch wakes the already-running instance and brings its window forward.

use rucon_storage::write_atomic;
use std::{
    collections::hash_map::RandomState,
    env,
    fs::{self, File, OpenOptions, TryLockError},
    hash::BuildHasher,
    io::{BufRead, BufReader, Read, Write},
    net::{TcpListener, TcpStream},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const IO_TIMEOUT: Duration = Duration::from_millis(250);
const MAX_WAKE_BYTES: u64 = 256;

pub(crate) struct SingleInstance {
    _lock: File,
    wake_path: Option<PathBuf>,
    wake_port: Option<u16>,
    stop: Arc<AtomicBool>,
    running: Arc<AtomicBool>,
    listener: Option<JoinHandle<()>>,
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if self.running.load(Ordering::Acquire)
            && let Some(port) = self.wake_port
        {
            let _ = TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                IO_TIMEOUT,
            );
        }
        if let Some(handle) = self.listener.take() {
            let _ = handle.join();
        }
        if let Some(path) = self.wake_path.take() {
            let _ = fs::remove_file(path);
        }
    }
}

pub(crate) enum AcquireResult {
    Primary(Option<SingleInstance>),
    AlreadyRunning,
}

fn default_lock_path() -> Option<PathBuf> {
    Some(PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Rucon/rucon.lock"))
}

pub(crate) fn acquire(on_wake: impl Fn() + Send + 'static) -> AcquireResult {
    match default_lock_path() {
        Some(path) => acquire_at(&path, on_wake),
        None => AcquireResult::Primary(None),
    }
}

fn acquire_at(path: &Path, on_wake: impl Fn() + Send + 'static) -> AcquireResult {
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
    let wake_path = path.with_extension("wake");
    match file.try_lock() {
        Ok(()) => {
            let stop = Arc::new(AtomicBool::new(false));
            let running = Arc::new(AtomicBool::new(false));
            let (stored_wake, wake_port, listener) =
                match start_wake_listener(&wake_path, &stop, &running, on_wake) {
                    Some((port, handle)) => (Some(wake_path), Some(port), Some(handle)),
                    None => {
                        // Remove any stale wake file from a previous crashed run.
                        let _ = fs::remove_file(&wake_path);
                        (None, None, None)
                    }
                };
            AcquireResult::Primary(Some(SingleInstance {
                _lock: file,
                wake_path: stored_wake,
                wake_port,
                stop,
                running,
                listener,
            }))
        }
        Err(TryLockError::WouldBlock) => {
            signal_primary(&wake_path);
            AcquireResult::AlreadyRunning
        }
        Err(TryLockError::Error(_)) => AcquireResult::Primary(None),
    }
}

fn start_wake_listener(
    wake_path: &Path,
    stop: &Arc<AtomicBool>,
    running: &Arc<AtomicBool>,
    on_wake: impl Fn() + Send + 'static,
) -> Option<(u16, JoinHandle<()>)> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
    let port = listener.local_addr().ok()?.port();
    let nonce = format!(
        "{:016x}",
        RandomState::new().hash_one((std::process::id(), Instant::now()))
    );
    let wake_nonce = nonce.clone();
    let stop_flag = stop.clone();
    let running_flag = running.clone();
    running_flag.store(true, Ordering::Release);
    let handle = thread::Builder::new()
        .name("rucon-wake".into())
        .spawn(move || {
            struct RunningGuard(Arc<AtomicBool>);
            impl Drop for RunningGuard {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::Release);
                }
            }
            let _guard = RunningGuard(running_flag);
            while !stop_flag.load(Ordering::Acquire) {
                let Ok((stream, _)) = listener.accept() else {
                    break;
                };
                if stop_flag.load(Ordering::Acquire) {
                    break;
                }
                let _ = stream.set_read_timeout(Some(IO_TIMEOUT));
                let mut msg = String::new();
                if BufReader::new(stream.take(64)).read_line(&mut msg).is_err() {
                    continue;
                }
                if msg.trim() == wake_nonce {
                    on_wake();
                }
            }
        })
        .ok()?;
    if write_atomic(wake_path, |w| writeln!(w, "{port}:{nonce}")).is_err() {
        stop.store(true, Ordering::Release);
        if running.load(Ordering::Acquire) {
            let _ = TcpStream::connect_timeout(
                &std::net::SocketAddr::from(([127, 0, 0, 1], port)),
                IO_TIMEOUT,
            );
        }
        let _ = handle.join();
        return None;
    }
    Some((port, handle))
}

fn signal_primary(wake_path: &Path) {
    let Ok(file) = File::open(wake_path) else {
        return;
    };
    let mut raw = String::new();
    if file
        .take(MAX_WAKE_BYTES + 1)
        .read_to_string(&mut raw)
        .is_err()
        || raw.len() as u64 > MAX_WAKE_BYTES
    {
        return;
    }
    let Some((port_str, nonce)) = raw.trim().split_once(':') else {
        return;
    };
    let Ok(port) = port_str.parse::<u16>() else {
        return;
    };
    if port == 0 || nonce.is_empty() {
        return;
    }
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    if let Ok(mut stream) = TcpStream::connect_timeout(&addr, IO_TIMEOUT) {
        let _ = stream.set_write_timeout(Some(IO_TIMEOUT));
        let _ = writeln!(stream, "{nonce}");
        let _ = stream.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn exclusive_lock_wakes_primary_on_relaunch_and_cleans_up_on_drop() {
        let path = std::env::temp_dir().join(format!("rucon-instance-{}.lock", std::process::id()));
        let wake_path = path.with_extension("wake");
        let wakes = Arc::new(AtomicUsize::new(0));
        let wake_counter = wakes.clone();

        let AcquireResult::Primary(Some(first)) = acquire_at(&path, move || {
            wake_counter.fetch_add(1, Ordering::SeqCst);
        }) else {
            panic!("expected primary instance lock");
        };
        assert!(wake_path.is_file());

        assert!(matches!(
            acquire_at(&path, || {}),
            AcquireResult::AlreadyRunning
        ));
        let deadline = Instant::now() + Duration::from_millis(500);
        while wakes.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(wakes.load(Ordering::SeqCst), 1);

        drop(first);
        assert!(!wake_path.exists());

        let second = acquire_at(&path, || {});
        assert!(matches!(second, AcquireResult::Primary(Some(_))));
        drop(second);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn signal_primary_ignores_corrupt_or_oversized_wake_files() {
        let wake = std::env::temp_dir().join(format!("rucon-bad-wake-{}.wake", std::process::id()));
        for bad in ["", "notaport:abc", "0:abc", "12345:", &"x".repeat(512)] {
            fs::write(&wake, bad).unwrap();
            signal_primary(&wake);
        }
        let _ = fs::remove_file(wake);
    }
}
