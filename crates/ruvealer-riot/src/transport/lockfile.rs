use crate::error::{Result, RiotError};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::{fs, path::Path};

/// Parsed Riot Client local lockfile (`name:pid:port:password:protocol`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Lockfile {
    pub(crate) port: u16,
    pub(crate) password: String,
}

impl Lockfile {
    pub(crate) fn read(path: &Path) -> Result<Self> {
        let raw = fs::read_to_string(path).map_err(|_| RiotError::ClientClosed)?;
        Self::parse(&raw).ok_or(RiotError::ClientClosed)
    }

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let parts: Vec<_> = raw.trim().split(':').collect();
        match parts.as_slice() {
            [_, _, port, password, _] => Some(Self {
                port: port.parse().ok()?,
                password: (*password).to_owned(),
            }),
            _ => None,
        }
    }

    pub(crate) fn basic_auth_header(&self) -> String {
        format!(
            "Basic {}",
            STANDARD.encode(format!("riot:{}", self.password))
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_valid_and_rejects_broken_lockfiles() {
        let lf = Lockfile::parse("Riot Client:1234:51234:s3cr3t:https\r\n").unwrap();
        assert_eq!(lf.port, 51234);
        assert_eq!(lf.password, "s3cr3t");
        assert!(lf.basic_auth_header().starts_with("Basic "));
        assert_eq!(Lockfile::parse("broken"), None);
    }
}
