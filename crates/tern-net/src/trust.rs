//! The set of peers we trust, loaded from `peers.toml` (manual pairing).

use std::path::Path;

use serde::Deserialize;
use tracing::warn;

use crate::{paths::validate_name, NetError};

#[derive(Debug, Deserialize)]
struct PeersFile {
    #[serde(default)]
    peer: Vec<PeerEntry>,
}

#[derive(Debug, Clone, Deserialize)]
struct PeerEntry {
    name: String,
    fingerprint: String,
}

#[derive(Debug, Default)]
pub struct TrustStore {
    peers: Vec<PeerEntry>,
}

fn normalize(fp: &str) -> String {
    fp.trim()
        .trim_start_matches("sha256:")
        .replace(':', "")
        .to_ascii_lowercase()
}

impl TrustStore {
    /// A missing file means "trust nobody", never "trust everybody".
    pub fn load(path: &Path) -> Result<Self, NetError> {
        let text = match std::fs::read_to_string(path) {
            Ok(t) => t,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                warn!("{} not found: no peers are trusted", path.display());
                return Ok(Self::default());
            }
            Err(e) => return Err(e.into()),
        };
        let file: PeersFile = toml::from_str(&text)?;
        for p in &file.peer {
            validate_name(&p.name)?;
        }
        Ok(Self {
            peers: file
                .peer
                .into_iter()
                .map(|p| PeerEntry {
                    fingerprint: normalize(&p.fingerprint),
                    ..p
                })
                .collect(),
        })
    }

    /// Name of the trusted peer owning this `sha256:...` fingerprint.
    pub fn name_for(&self, fingerprint: &str) -> Option<&str> {
        let fp = normalize(fingerprint);
        self.peers
            .iter()
            .find(|p| p.fingerprint == fp)
            .map(|p| p.name.as_str())
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.peers.iter().map(|p| p.name.as_str())
    }

    pub fn contains_name(&self, name: &str) -> bool {
        self.peers.iter().any(|p| p.name == name)
    }
}
