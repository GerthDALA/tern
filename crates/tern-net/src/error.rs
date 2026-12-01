use thiserror::Error;

#[derive(Debug, Error)]
pub enum NetError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("tls: {0}")]
    Tls(#[from] rustls::Error),
    #[error("certificate generation: {0}")]
    Rcgen(#[from] rcgen::Error),
    #[error("peers file: {0}")]
    Toml(#[from] toml::de::Error),
    #[error("mdns: {0}")]
    Mdns(#[from] mdns_sd::Error),
    #[error("protocol: {0}")]
    Proto(#[from] tern_proto::ProtoError),
    #[error("config: {0}")]
    Config(String),
    #[error("session: {0}")]
    Session(String),
}
