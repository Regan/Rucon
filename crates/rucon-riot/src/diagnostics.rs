//! Optional, bounded diagnostic log. Callers supply static event names only.
//! No request bodies, URLs, account identifiers or credentials are written.
use std::{
    env,
    fs::{self, OpenOptions},
    io::Write,
    path::PathBuf,
    sync::{Mutex, OnceLock},
    time::SystemTime,
};

const MAX_BYTES: u64 = 256 * 1024;

pub(crate) fn record(event: &'static str) {
    static LOG: OnceLock<Option<Mutex<PathBuf>>> = OnceLock::new();
    let Some(path) = LOG.get_or_init(|| {
        if env::var("RUCON_DIAGNOSTICS").as_deref() != Ok("1") {
            return None;
        }
        let dir = PathBuf::from(env::var_os("LOCALAPPDATA")?).join("Rucon");
        fs::create_dir_all(&dir).ok()?;
        Some(Mutex::new(dir.join("diagnostics.log")))
    }) else {
        return;
    };
    if let Ok(path) = path.lock() {
        let rotate = fs::metadata(&*path).is_ok_and(|m| m.len() >= MAX_BYTES);
        if rotate {
            let backup = path.with_extension("log.1");
            let _ = fs::remove_file(&backup);
            let _ = fs::rename(&*path, &backup);
        }
        if let Ok(mut file) = OpenOptions::new()
            .create(true)
            .write(true)
            .append(!rotate)
            .truncate(rotate)
            .open(&*path)
        {
            let timestamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs();
            let _ = writeln!(file, "time={timestamp} event={event}");
        }
    }
}
