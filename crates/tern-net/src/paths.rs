//! Where Tern keeps its state. Plain `std::env`, no extra crates.

use std::{env, path::PathBuf};

use crate::NetError;

/// Node names end up in paths and mDNS records: keep them boring.
pub fn validate_name(name: &str) -> Result<(), NetError> {
    let ok = !name.is_empty()
        && name.len() <= 32
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if ok {
        Ok(())
    } else {
        Err(NetError::Config(format!(
            "invalid node name {name:?}: use 1-32 chars of [A-Za-z0-9_-]"
        )))
    }
}

fn var(k: &str) -> Option<PathBuf> {
    env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

#[cfg(unix)]
fn base_data() -> Result<PathBuf, NetError> {
    var("XDG_DATA_HOME")
        .or_else(|| var("HOME").map(|h| h.join(".local/share")))
        .ok_or_else(|| NetError::Config("neither XDG_DATA_HOME nor HOME is set".into()))
}

#[cfg(unix)]
fn base_config() -> Result<PathBuf, NetError> {
    var("XDG_CONFIG_HOME")
        .or_else(|| var("HOME").map(|h| h.join(".config")))
        .ok_or_else(|| NetError::Config("neither XDG_CONFIG_HOME nor HOME is set".into()))
}

#[cfg(windows)]
fn base_data() -> Result<PathBuf, NetError> {
    var("LOCALAPPDATA").ok_or_else(|| NetError::Config("LOCALAPPDATA is not set".into()))
}

#[cfg(windows)]
fn base_config() -> Result<PathBuf, NetError> {
    var("APPDATA").ok_or_else(|| NetError::Config("APPDATA is not set".into()))
}

/// `~/.local/share/tern/<name>/`
pub fn data_dir(name: &str) -> Result<PathBuf, NetError> {
    validate_name(name)?;
    Ok(base_data()?.join("tern").join(name))
}

/// `~/.config/tern/peers.toml`
pub fn peers_file() -> Result<PathBuf, NetError> {
    Ok(base_config()?.join("tern").join("peers.toml"))
}
