//! Tern networking: discovery, identity, mutual-TLS trust and the QUIC mesh.

mod discovery;
mod error;
mod fsperm;
mod identity;
pub mod local;
mod mesh;
mod paths;
mod tls;
mod trust;

pub use error::NetError;
pub use identity::Identity;
pub use mesh::{Mesh, MeshConfig, PeerSnapshot};
pub use paths::{data_dir, peers_file, validate_name};
pub use trust::TrustStore;
