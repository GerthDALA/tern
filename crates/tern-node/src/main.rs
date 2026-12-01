use std::{path::PathBuf, time::Duration};

use anyhow::Context;
use clap::Parser;
use std::sync::Arc;
use tern_net::{data_dir, peers_file, Identity, Mesh, MeshConfig};
use tern_node::api::Api;
use tern_node::resources::{os_name, Sampler};
use tokio::sync::watch;
use tracing::info;

#[derive(Parser)]
#[command(name = "ternd", about = "Tern node daemon")]
struct Args {
    /// Node name (letters, digits, '-' and '_').
    #[arg(long, default_value = "tern")]
    name: String,
    /// UDP port for the QUIC endpoint.
    #[arg(long, default_value_t = 7001)]
    port: u16,
    /// Trusted peers file (default: ~/.config/tern/peers.toml).
    #[arg(long)]
    peers: Option<PathBuf>,
    /// Print local resources every 2 s and exit on Ctrl-C.
    #[arg(long)]
    print_resources: bool,
    /// Print this node's certificate fingerprint and exit.
    #[arg(long)]
    fingerprint: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with_target(false)
        .init();
    let args = Args::parse();

    if args.print_resources {
        let mut s = Sampler::new().await?;
        loop {
            println!("[{}] {:?}", os_name(), s.sample());
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
    }

    let dir = data_dir(&args.name)?;
    if args.fingerprint {
        println!("{}", Identity::load_or_create(&dir)?.fingerprint());
        return Ok(());
    }

    let mut sampler = Sampler::new().await?;
    let (hb_tx, hb_rx) = watch::channel(sampler.sample());
    tokio::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_secs(2)).await;
            let _ = hb_tx.send(sampler.sample());
        }
    });

    let name = args.name.clone();
    let mesh = Mesh::start(
        MeshConfig {
            name: args.name,
            port: args.port,
            os: os_name(),
            capabilities: vec![],
            data_dir: dir,
            peers_file: match args.peers {
                Some(p) => p,
                None => peers_file()?,
            },
        },
        hb_rx.clone(),
    )
    .await
    .context("starting mesh")?;
    let api = Arc::new(Api {
        name,
        os: os_name(),
        hb: hb_rx,
        mesh: Arc::new(mesh),
    });
    let server = api.serve().context("binding local socket")?;
    info!("ternd running; Ctrl-C to stop");
    tokio::signal::ctrl_c().await?;
    server.abort();
    Ok(())
}
