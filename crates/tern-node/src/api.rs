//! The daemon's local control API (served on the local socket).

use std::sync::Arc;

use interprocess::local_socket::traits::tokio::Listener as _;
use tern_net::{
    local::{self, read_frame, write_frame},
    Mesh, NetError,
};
use tern_proto::{Heartbeat, LocalRequest, LocalResponse, NodeInfo, NodeStatus};
use tokio::{sync::watch, task::JoinHandle};
use tracing::{debug, warn};

pub struct Api {
    pub name: String,
    pub os: String,
    pub hb: watch::Receiver<Heartbeat>,
    pub mesh: Arc<Mesh>,
}

impl Api {
    fn list_nodes(&self) -> Vec<NodeInfo> {
        let mut nodes = vec![NodeInfo {
            name: self.name.clone(),
            os: self.os.clone(),
            status: NodeStatus::SelfNode,
            heartbeat: Some(self.hb.borrow().clone()),
            last_seen_ms: None,
        }];
        nodes.extend(self.mesh.peers().into_iter().map(|p| NodeInfo {
            name: p.name,
            os: p.os,
            status: if p.online {
                NodeStatus::Online
            } else {
                NodeStatus::Offline
            },
            heartbeat: p.heartbeat,
            last_seen_ms: p.last_seen.map(|d| d.as_millis() as u64),
        }));
        nodes
    }

    /// Bind the socket and serve requests until the task is aborted.
    pub fn serve(self: Arc<Self>) -> Result<JoinHandle<()>, NetError> {
        let listener = local::bind(&self.name)?;
        Ok(tokio::spawn(async move {
            loop {
                let conn = match listener.accept().await {
                    Ok(c) => c,
                    Err(e) => {
                        warn!("local socket accept failed: {e}");
                        continue;
                    }
                };
                let api = self.clone();
                tokio::spawn(async move {
                    let mut stream = &conn;
                    let req: LocalRequest = match read_frame(&mut stream).await {
                        Ok(r) => r,
                        Err(e) => return debug!("bad local request: {e}"),
                    };
                    let resp = match req {
                        LocalRequest::ListNodes => LocalResponse::Nodes(api.list_nodes()),
                    };
                    if let Err(e) = write_frame(&mut stream, &resp).await {
                        debug!("local reply failed: {e}");
                    }
                });
            }
        }))
    }
}
