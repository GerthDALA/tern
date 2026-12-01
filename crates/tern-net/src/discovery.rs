//! mDNS discovery of other Tern nodes on the LAN (`_tern._udp.local.`).

use std::net::{Ipv4Addr, SocketAddr};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use tokio::sync::mpsc;
use tracing::{debug, warn};

use crate::NetError;

const SERVICE_TYPE: &str = "_tern._udp.local.";

#[derive(Debug)]
pub enum DiscoveryEvent {
    Found {
        name: String,
        addrs: Vec<SocketAddr>,
    },
    Lost {
        name: String,
    },
}

pub struct Discovery {
    daemon: ServiceDaemon,
}

impl Discovery {
    pub fn start(
        name: &str,
        port: u16,
        tx: mpsc::UnboundedSender<DiscoveryEvent>,
    ) -> Result<Self, NetError> {
        let daemon = ServiceDaemon::new()?;
        let host = format!("tern-{name}.local.");
        let props = [("name", name)];
        let info =
            ServiceInfo::new(SERVICE_TYPE, name, &host, "", port, &props[..])?.enable_addr_auto();
        daemon.register(info)?;
        let rx = daemon.browse(SERVICE_TYPE)?;

        let me = name.to_string();
        tokio::spawn(async move {
            while let Ok(event) = rx.recv_async().await {
                match event {
                    ServiceEvent::ServiceResolved(svc) => {
                        let Some(peer) = svc.get_property_val_str("name") else {
                            continue;
                        };
                        if peer == me {
                            continue; // ourselves
                        }
                        let addrs: Vec<SocketAddr> = svc
                            .get_addresses_v4()
                            .into_iter()
                            .map(|ip: Ipv4Addr| SocketAddr::from((ip, svc.get_port())))
                            .collect();
                        if addrs.is_empty() {
                            continue;
                        }
                        debug!("mdns resolved {peer} at {addrs:?}");
                        let _ = tx.send(DiscoveryEvent::Found {
                            name: peer.to_string(),
                            addrs,
                        });
                    }
                    ServiceEvent::ServiceRemoved(_, fullname) => {
                        let instance = mdns_sd::instance_name_unescaped(&fullname);
                        if instance != me {
                            let _ = tx.send(DiscoveryEvent::Lost { name: instance });
                        }
                    }
                    _ => {}
                }
            }
            warn!("mdns browse channel closed");
        });
        Ok(Self { daemon })
    }
}

impl Drop for Discovery {
    fn drop(&mut self) {
        let _ = self.daemon.shutdown();
    }
}
