use clap::Parser;
use tern_node::resources::{os_name, Sampler};

#[derive(Parser)]
#[command(name = "ternd", about = "Tern node daemon")]
struct Args {
    /// Print local resources every 2 s and exit on Ctrl-C.
    #[arg(long)]
    print_resources: bool,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    let args = Args::parse();
    if args.print_resources {
        let mut s = Sampler::new().await?;
        loop {
            let h = s.sample();
            println!("[{}] {h:?}", os_name());
            tokio::time::sleep(std::time::Duration::from_secs(2)).await;
        }
    }
    Ok(())
}
