//! Private file/dir creation. Secrets must not be readable by other users.

use std::{io, path::Path};

#[cfg(unix)]
mod imp {
    use super::*;
    use std::{
        fs::{DirBuilder, OpenOptions},
        io::Write,
        os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    };

    pub fn create_private_dir(path: &Path) -> io::Result<()> {
        DirBuilder::new().recursive(true).mode(0o700).create(path)
    }

    pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut f = OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(path)?;
        f.write_all(bytes)
    }
}

#[cfg(not(unix))]
mod imp {
    use super::*;

    // On Windows the per-user profile directory is already ACL'd to the user.
    pub fn create_private_dir(path: &Path) -> io::Result<()> {
        std::fs::create_dir_all(path)
    }

    pub fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
        std::fs::write(path, bytes)
    }
}

pub use imp::{create_private_dir, write_private};
