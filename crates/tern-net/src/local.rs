//! Local control socket between `tern` (CLI) and `ternd`. Never a network port.
//!
//! * Unix: a socket file inside the node's data dir, which is mode 0700, so the
//!   filesystem permissions are the authentication. (We deliberately avoid
//!   Linux *abstract* sockets: they have no file permissions at all.)
//! * Windows: a named pipe, whose default ACL admits only the creating user,
//!   administrators and SYSTEM.

use interprocess::local_socket::{
    tokio::{prelude::*, Listener, Stream},
    ListenerOptions, Name,
};
use serde::{de::DeserializeOwned, Serialize};
use tern_proto::{decode_payload, encode_frame, parse_header};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::{fsperm, paths::data_dir, NetError};

#[cfg(unix)]
fn socket_name(node: &str) -> Result<Name<'static>, NetError> {
    use interprocess::local_socket::GenericFilePath;
    Ok(data_dir(node)?
        .join("ternd.sock")
        .to_fs_name::<GenericFilePath>()?)
}

#[cfg(windows)]
fn socket_name(node: &str) -> Result<Name<'static>, NetError> {
    use interprocess::local_socket::GenericNamespaced;
    crate::paths::validate_name(node)?;
    Ok(format!("tern-{node}").to_ns_name::<GenericNamespaced>()?)
}

/// Start listening for the local CLI. Replaces a stale socket left by a crash.
pub fn bind(node: &str) -> Result<Listener, NetError> {
    fsperm::create_private_dir(&data_dir(node)?)?;
    Ok(ListenerOptions::new()
        .name(socket_name(node)?)
        .try_overwrite(true)
        .create_tokio()?)
}

pub async fn connect(node: &str) -> Result<Stream, NetError> {
    Ok(Stream::connect(socket_name(node)?).await?)
}

pub async fn write_frame<W, T>(w: &mut W, value: &T) -> Result<(), NetError>
where
    W: AsyncWrite + Unpin,
    T: Serialize,
{
    w.write_all(&encode_frame(value)?).await?;
    Ok(())
}

pub async fn read_frame<R, T>(r: &mut R) -> Result<T, NetError>
where
    R: AsyncRead + Unpin,
    T: DeserializeOwned,
{
    let mut header = [0u8; 4];
    r.read_exact(&mut header).await?;
    let mut payload = vec![0u8; parse_header(header)?];
    r.read_exact(&mut payload).await?;
    Ok(decode_payload(&payload)?)
}
