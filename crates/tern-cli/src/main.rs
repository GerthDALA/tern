use anyhow::Context;
use clap::{Parser, Subcommand};
use tern_net::local::{connect, read_frame, write_frame};
use tern_proto::{LocalRequest, LocalResponse, NodeInfo, NodeStatus};

#[derive(Parser)]
#[command(name = "tern", about = "Talk to your local Tern daemon")]
struct Cli {
    /// Name of the local daemon (the `--name` it was started with).
    #[arg(long, default_value = "tern", global = true)]
    node: String,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List the nodes in the mesh.
    Nodes,
}

fn gb(mb: u64) -> String {
    format!("{:.1}", mb as f64 / 1024.0)
}

fn row(n: &NodeInfo) -> [String; 7] {
    let status = match n.status {
        NodeStatus::SelfNode => "self",
        NodeStatus::Online => "online",
        NodeStatus::Offline => "offline",
    };
    let (cpu, ram, gpu) = match &n.heartbeat {
        Some(h) => (
            format!("{:.0}%", h.cpu_percent),
            format!("{} GB", gb(h.ram_free_mb)),
            h.gpu.as_ref().map_or("-".into(), |g| {
                format!(
                    "{} ({}/{} GB free)",
                    g.name.trim_start_matches("NVIDIA GeForce "),
                    gb(g.vram_free_mb),
                    gb(g.vram_total_mb)
                )
            }),
        ),
        None => ("-".into(), "-".into(), "-".into()),
    };
    let seen = n
        .last_seen_ms
        .map_or("—".into(), |ms| format!("{}s ago", ms / 1000));
    [
        n.name.clone(),
        if n.os.is_empty() {
            "-".into()
        } else {
            n.os.clone()
        },
        status.into(),
        cpu,
        ram,
        gpu,
        seen,
    ]
}

fn print_table(nodes: &[NodeInfo]) {
    let mut rows = vec![[
        "NAME",
        "OS",
        "STATUS",
        "CPU",
        "RAM FREE",
        "GPU",
        "LAST SEEN",
    ]
    .map(String::from)];
    rows.extend(nodes.iter().map(row));
    let widths: Vec<usize> = (0..7)
        .map(|c| rows.iter().map(|r| r[c].chars().count()).max().unwrap_or(0))
        .collect();
    for r in &rows {
        let line: Vec<String> = r
            .iter()
            .zip(&widths)
            .map(|(cell, w)| format!("{cell:<w$}"))
            .collect();
        println!("{}", line.join("  ").trim_end());
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.command {
        Command::Nodes => {
            let stream = connect(&cli.node).await.with_context(|| {
                format!("cannot reach daemon `{}`: is ternd running?", cli.node)
            })?;
            let (mut r, mut w) = (&stream, &stream);
            write_frame(&mut w, &LocalRequest::ListNodes).await?;
            match read_frame::<_, LocalResponse>(&mut r).await? {
                LocalResponse::Nodes(nodes) => print_table(&nodes),
            }
        }
    }
    Ok(())
}
