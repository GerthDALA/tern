//! The mesh: accepts and dials peers, runs the Hello/Heartbeat session on one
//! bidirectional QUIC stream, and keeps the peer table.
//!
//! Dial rule: when two nodes discover each other, only the one whose name sorts
//! first dials. That avoids two parallel connections between the same pair.

use std::{
    collections::{HashMap, HashSet},
    net::SocketAddr,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use tern_proto::{
    decode_payload, encode_frame, parse_header, Capability, Heartbeat, Hello, Message,
    PROTO_VERSION,
};
use tokio::{
    sync::{mpsc, watch},
    task::JoinHandle,
    time::{interval, timeout, MissedTickBehavior},
};
use tracing::{debug, info, warn};

use crate::{
    discovery::{Discovery, DiscoveryEvent},
    identity::{fingerprint_of, Identity},
    paths::validate_name,
    tls, NetError, TrustStore,
};

pub const HEARTBEAT_EVERY: Duration = Duration::from_secs(2);
pub const OFFLINE_AFTER: Duration = Duration::from_secs(6);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);

pub struct MeshConfig {
    pub name: String,
    pub port: u16,
    pub os: String,
    pub capabilities: Vec<Capability>,
    pub data_dir: PathBuf,
    pub peers_file: PathBuf,
}

#[derive(Debug, Clone)]
pub struct PeerSnapshot {
    pub name: String,
    pub os: String,
    pub online: bool,
    pub heartbeat: Option<Heartbeat>,
    pub last_seen: Option<Duration>,
}

struct PeerState {
    os: String,
    conn: Option<quinn::Connection>,
    heartbeat: Option<Heartbeat>,
    last_seen: Option<Instant>,
    online: bool,
}

struct Inner {
    cfg: MeshConfig,
    trust: Arc<TrustStore>,
    endpoint: quinn::Endpoint,
    hb: watch::Receiver<Heartbeat>,
    table: Mutex<HashMap<String, PeerState>>,
    known: Mutex<HashMap<String, Vec<SocketAddr>>>,
    dialing: Mutex<HashSet<String>>,
    backoff: Mutex<HashMap<String, Backoff>>,
}

/// Retry pacing for peers that fail before completing the Hello exchange.
#[derive(Default)]
struct Backoff {
    established: u64,
    fails: u32,
    next: Option<Instant>,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

pub struct Mesh {
    inner: Arc<Inner>,
    fingerprint: String,
    tasks: Vec<JoinHandle<()>>,
    _discovery: Discovery,
}

impl Mesh {
    /// `hb` carries this node's latest local stats; they are sent to peers
    /// every [`HEARTBEAT_EVERY`].
    pub async fn start(cfg: MeshConfig, hb: watch::Receiver<Heartbeat>) -> Result<Self, NetError> {
        validate_name(&cfg.name)?;
        let identity = Identity::load_or_create(&cfg.data_dir)?;
        let fingerprint = identity.fingerprint();
        let trust = Arc::new(TrustStore::load(&cfg.peers_file)?);
        let (server_cfg, client_cfg) = tls::build_configs(&identity, trust.clone())?;

        let mut endpoint =
            quinn::Endpoint::server(server_cfg, SocketAddr::from(([0, 0, 0, 0], cfg.port)))?;
        endpoint.set_default_client_config(client_cfg);

        let mut table = HashMap::new();
        for n in trust.names().filter(|n| *n != cfg.name) {
            table.insert(
                n.to_string(),
                PeerState {
                    os: String::new(),
                    conn: None,
                    heartbeat: None,
                    last_seen: None,
                    online: false,
                },
            );
        }

        let (dtx, mut drx) = mpsc::unbounded_channel();
        let discovery = Discovery::start(&cfg.name, cfg.port, dtx)?;
        info!(
            "node {} listening on udp/{} (fingerprint {fingerprint})",
            cfg.name, cfg.port
        );

        let inner = Arc::new(Inner {
            cfg,
            trust,
            endpoint,
            hb,
            table: Mutex::new(table),
            known: Mutex::default(),
            dialing: Mutex::default(),
            backoff: Mutex::default(),
        });
        let mut tasks = Vec::new();

        // Accept incoming connections.
        let i = inner.clone();
        tasks.push(tokio::spawn(async move {
            while let Some(incoming) = i.endpoint.accept().await {
                let i = i.clone();
                tokio::spawn(async move {
                    let remote = incoming.remote_address();
                    match incoming.await {
                        Ok(conn) => {
                            if let Err(e) = session(i, conn, None, false).await {
                                info!("session from {remote} ended: {e}");
                            }
                        }
                        Err(e) => warn!("rejected connection from {remote}: {e}"),
                    }
                });
            }
        }));

        // Remember discovered peers (only ones we trust).
        let i = inner.clone();
        tasks.push(tokio::spawn(async move {
            while let Some(ev) = drx.recv().await {
                match ev {
                    DiscoveryEvent::Found { name, addrs } => {
                        if !i.trust.contains_name(&name) {
                            warn!("discovered {name} but it is not in peers.toml: ignoring");
                            continue;
                        }
                        let mut known = lock(&i.known);
                        let entry = known.entry(name.clone()).or_default();
                        // mDNS re-announces often; merge addresses and log only news.
                        let before = entry.len();
                        for a in addrs {
                            if !entry.contains(&a) {
                                entry.push(a);
                            }
                        }
                        if entry.len() != before {
                            info!("discovered peer {name} at {entry:?}");
                        }
                    }
                    DiscoveryEvent::Lost { name } => {
                        debug!("mdns: {name} went away");
                        lock(&i.known).remove(&name);
                    }
                }
            }
        }));

        // Dial manager: (re)connect to known peers we are responsible for dialing.
        let i = inner.clone();
        tasks.push(tokio::spawn(async move {
            let mut tick = interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                let todo: Vec<(String, Vec<SocketAddr>)> = lock(&i.known)
                    .iter()
                    .filter(|(n, _)| i.cfg.name.as_str() < n.as_str())
                    .map(|(n, a)| (n.clone(), a.clone()))
                    .collect();
                for (name, addrs) in todo {
                    let connected = lock(&i.table).get(&name).is_some_and(|p| p.conn.is_some());
                    let waiting = lock(&i.backoff)
                        .get(&name)
                        .and_then(|b| b.next)
                        .is_some_and(|t| t > Instant::now());
                    if connected || waiting || !lock(&i.dialing).insert(name.clone()) {
                        continue;
                    }
                    let i = i.clone();
                    tokio::spawn(async move {
                        let before = lock(&i.backoff)
                            .entry(name.clone())
                            .or_default()
                            .established;
                        dial(&i, &name, &addrs).await;
                        let mut backoff = lock(&i.backoff);
                        let b = backoff.entry(name.clone()).or_default();
                        if b.established == before {
                            b.fails = (b.fails + 1).min(3);
                            b.next = Some(Instant::now() + Duration::from_secs(1 << b.fails));
                        } else {
                            b.fails = 0;
                            b.next = None;
                        }
                        drop(backoff);
                        lock(&i.dialing).remove(&name);
                    });
                }
            }
        }));

        // Reaper: no heartbeat for OFFLINE_AFTER => offline.
        let i = inner.clone();
        tasks.push(tokio::spawn(async move {
            let mut tick = interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                for (name, p) in lock(&i.table).iter_mut() {
                    if p.online && p.last_seen.is_none_or(|t| t.elapsed() > OFFLINE_AFTER) {
                        p.online = false;
                        warn!("peer {name} is OFFLINE (no heartbeat for {OFFLINE_AFTER:?})");
                        if let Some(c) = &p.conn {
                            c.close(2u8.into(), b"stale");
                        }
                    }
                }
            }
        }));

        Ok(Self {
            inner,
            fingerprint,
            tasks,
            _discovery: discovery,
        })
    }

    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Every trusted peer, online or not, sorted by name.
    pub fn peers(&self) -> Vec<PeerSnapshot> {
        let mut v: Vec<_> = lock(&self.inner.table)
            .iter()
            .map(|(name, p)| PeerSnapshot {
                name: name.clone(),
                os: p.os.clone(),
                online: p.online,
                heartbeat: p.heartbeat.clone(),
                last_seen: p.last_seen.map(|t| t.elapsed()),
            })
            .collect();
        v.sort_by(|a, b| a.name.cmp(&b.name));
        v
    }
}

impl Drop for Mesh {
    fn drop(&mut self) {
        for t in &self.tasks {
            t.abort();
        }
        self.inner.endpoint.close(0u8.into(), b"shutdown");
    }
}

impl Inner {
    fn hello(&self) -> Hello {
        Hello {
            proto_version: PROTO_VERSION,
            node_name: self.cfg.name.clone(),
            os: self.cfg.os.clone(),
            capabilities: self.cfg.capabilities.clone(),
        }
    }
}

async fn dial(inner: &Arc<Inner>, name: &str, addrs: &[SocketAddr]) {
    for addr in addrs {
        let attempt = async {
            let connecting = inner
                .endpoint
                .connect(*addr, "tern")
                .map_err(|e| NetError::Session(e.to_string()))?;
            connecting
                .await
                .map_err(|e| NetError::Session(e.to_string()))
        };
        match timeout(Duration::from_secs(3), attempt).await {
            Ok(Ok(conn)) => {
                if let Err(e) = session(inner.clone(), conn, Some(name.to_string()), true).await {
                    info!("session with {name} ended: {e}");
                }
                return;
            }
            Ok(Err(e)) => debug!("dial {name}@{addr}: {e}"),
            Err(_) => debug!("dial {name}@{addr}: timed out"),
        }
    }
}

/// Which trusted peer owns the certificate presented on this connection?
fn peer_name(trust: &TrustStore, conn: &quinn::Connection) -> Option<String> {
    let id = conn.peer_identity()?;
    let certs = id
        .downcast::<Vec<rustls::pki_types::CertificateDer<'static>>>()
        .ok()?;
    let first = certs.first()?;
    trust.name_for(&fingerprint_of(first)).map(str::to_owned)
}

fn sess<E: std::fmt::Display>(e: E) -> NetError {
    NetError::Session(e.to_string())
}

async fn write_msg(send: &mut quinn::SendStream, msg: &Message) -> Result<(), NetError> {
    send.write_all(&encode_frame(msg)?).await.map_err(sess)
}

async fn read_msg(recv: &mut quinn::RecvStream) -> Result<Message, NetError> {
    let mut header = [0u8; 4];
    recv.read_exact(&mut header).await.map_err(sess)?;
    let mut payload = vec![0u8; parse_header(header)?];
    recv.read_exact(&mut payload).await.map_err(sess)?;
    Ok(decode_payload(&payload)?)
}

async fn session(
    inner: Arc<Inner>,
    conn: quinn::Connection,
    expected: Option<String>,
    dialer: bool,
) -> Result<(), NetError> {
    let result = run_session(&inner, &conn, expected, dialer).await;
    conn.close(0u8.into(), b"bye");
    result
}

async fn run_session(
    inner: &Arc<Inner>,
    conn: &quinn::Connection,
    expected: Option<String>,
    dialer: bool,
) -> Result<(), NetError> {
    let trusted = peer_name(&inner.trust, conn)
        .ok_or_else(|| NetError::Session("peer certificate not trusted".into()))?;
    if expected.as_ref().is_some_and(|e| *e != trusted) {
        return Err(NetError::Session(format!(
            "expected {expected:?} but certificate belongs to {trusted}"
        )));
    }

    // Hello exchange: the dialer opens the stream and speaks first.
    let hello = Message::Hello(inner.hello());
    let handshake = async {
        if dialer {
            let (mut send, mut recv) = conn.open_bi().await.map_err(sess)?;
            write_msg(&mut send, &hello).await?;
            let theirs = read_msg(&mut recv).await?;
            Ok::<_, NetError>((send, recv, theirs))
        } else {
            let (mut send, mut recv) = conn.accept_bi().await.map_err(sess)?;
            let theirs = read_msg(&mut recv).await?;
            write_msg(&mut send, &hello).await?;
            Ok((send, recv, theirs))
        }
    };
    let (mut send, mut recv, theirs) = timeout(HANDSHAKE_TIMEOUT, handshake)
        .await
        .map_err(|_| NetError::Session("hello timed out".into()))??;
    let Message::Hello(peer) = theirs else {
        return Err(NetError::Session("expected Hello first".into()));
    };
    if peer.proto_version != PROTO_VERSION {
        return Err(NetError::Session(format!(
            "protocol version {} unsupported",
            peer.proto_version
        )));
    }
    if peer.node_name != trusted {
        return Err(NetError::Session(format!(
            "peer claims to be {} but its certificate belongs to {trusted}",
            peer.node_name
        )));
    }

    {
        let mut table = lock(&inner.table);
        let p = table.entry(trusted.clone()).or_insert(PeerState {
            os: String::new(),
            conn: None,
            heartbeat: None,
            last_seen: None,
            online: false,
        });
        if let Some(old) = p.conn.replace(conn.clone()) {
            old.close(1u8.into(), b"replaced");
        }
        p.os = peer.os.clone();
        p.online = true;
        p.last_seen = Some(Instant::now());
    }
    lock(&inner.backoff)
        .entry(trusted.clone())
        .or_default()
        .established += 1;
    info!(
        "peer {trusted} ONLINE ({}, {:?})",
        peer.os, peer.capabilities
    );

    let writer = async {
        let mut tick = interval(HEARTBEAT_EVERY);
        tick.set_missed_tick_behavior(MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let hb = inner.hb.borrow().clone();
            write_msg(&mut send, &Message::Heartbeat(hb)).await?;
        }
    };
    let reader = async {
        loop {
            match read_msg(&mut recv).await? {
                Message::Heartbeat(hb) => {
                    debug!("heartbeat from {trusted}: {hb:?}");
                    let mut table = lock(&inner.table);
                    if let Some(p) = table.get_mut(&trusted) {
                        if !p.online {
                            info!("peer {trusted} ONLINE again");
                        }
                        p.online = true;
                        p.heartbeat = Some(hb);
                        p.last_seen = Some(Instant::now());
                    }
                }
                Message::Hello(_) => return Err(NetError::Session("unexpected Hello".into())),
            }
        }
    };
    let result: Result<(), NetError> = tokio::select! {
        r = writer => r,
        r = reader => r,
    };

    // Only clear state if no newer connection replaced ours.
    let mut table = lock(&inner.table);
    if let Some(p) = table.get_mut(&trusted) {
        if p.conn
            .as_ref()
            .is_some_and(|c| c.stable_id() == conn.stable_id())
        {
            p.conn = None;
            if p.online {
                p.online = false;
                warn!("peer {trusted} is OFFLINE (connection closed)");
            }
        }
    }
    result
}
