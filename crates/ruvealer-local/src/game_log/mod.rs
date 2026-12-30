mod parser;

use ruvealer_core::MatchState;
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::{Duration, SystemTime},
};

const IDLE_LIMIT: Duration = Duration::from_secs(15 * 60);
const READ_BUFFER: usize = 32 * 1024;

#[derive(Default)]
pub(super) struct GameLog {
    tail: Tail,
    found: bool,
}

impl GameLog {
    pub(super) fn state(&self) -> Option<&MatchState> {
        self.found.then_some(&self.tail.state)
    }

    pub(super) fn refresh(&mut self, path: &Path) -> bool {
        let found = self.found;
        match self.tail.read(path) {
            Ok(changed) => {
                self.found = true;
                changed || !found
            }
            Err(_) => {
                *self = Self::default();
                found
            }
        }
    }
}

#[derive(Default)]
struct Tail {
    offset: u64,
    created: Option<SystemTime>,
    state: MatchState,
}

impl Tail {
    fn read(&mut self, path: &Path) -> io::Result<bool> {
        let meta = fs::metadata(path)?;
        let created = meta.created().ok();
        let rotated = created != self.created || meta.len() < self.offset;
        let stale = meta.modified()?.elapsed().unwrap_or_default() > IDLE_LIMIT;
        if !rotated && !stale && self.offset == meta.len() {
            return Ok(false);
        }
        let previous = self.state;
        if rotated || stale {
            self.created = created;
            self.offset = if stale { meta.len() } else { 0 };
            self.state = MatchState::default();
        }
        if self.offset < meta.len() {
            self.read_lines(path, meta.len())?;
        }
        Ok(self.state != previous)
    }

    fn read_lines(&mut self, path: &Path, end: u64) -> io::Result<()> {
        let mut file = File::open(path)?;
        file.seek(SeekFrom::Start(self.offset))?;
        let mut reader = BufReader::with_capacity(READ_BUFFER, file.take(end - self.offset));
        let mut bytes = Vec::new();
        loop {
            bytes.clear();
            let n = reader.read_until(b'\n', &mut bytes)?;
            // A partially flushed line must be read again on the next update.
            if !bytes.ends_with(b"\n") {
                break;
            }
            self.offset += n as u64;
            if let Ok(line) = std::str::from_utf8(&bytes) {
                parser::parse(&mut self.state, line);
            }
        }
        Ok(())
    }
}
