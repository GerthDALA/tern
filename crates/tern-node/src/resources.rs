//! Local resource sampling: CPU, RAM and (optionally) NVIDIA GPU stats.

use std::time::Duration;

use sysinfo::{MemoryRefreshKind, System, MINIMUM_CPU_UPDATE_INTERVAL};
use tern_proto::{GpuStats, Heartbeat};

#[cfg(feature = "nvidia")]
mod nvidia;

pub struct Sampler {
    sys: System,
    #[cfg(feature = "nvidia")]
    gpu: Option<nvidia::Nvidia>,
}

impl Sampler {
    /// CPU usage is a delta between two refreshes, so prime it once here.
    pub async fn new() -> Result<Self, sysinfo::Error> {
        let mut sys = System::new()?;
        sys.refresh_cpu_usage();
        tokio::time::sleep(MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(200))).await;
        Ok(Self {
            sys,
            #[cfg(feature = "nvidia")]
            gpu: nvidia::Nvidia::init(),
        })
    }

    pub fn sample(&mut self) -> Heartbeat {
        self.sys.refresh_cpu_usage();
        self.sys
            .refresh_memory_specifics(MemoryRefreshKind::nothing().with_ram());
        Heartbeat {
            cpu_percent: self.sys.global_cpu_usage(),
            ram_free_mb: self.sys.available_memory() / (1024 * 1024),
            ram_total_mb: self.sys.total_memory() / (1024 * 1024),
            gpu: self.gpu_stats(),
            idle_secs: None, // presence detection arrives in Phase 5
        }
    }

    #[cfg(feature = "nvidia")]
    fn gpu_stats(&self) -> Option<GpuStats> {
        self.gpu.as_ref().and_then(|g| g.stats())
    }

    #[cfg(not(feature = "nvidia"))]
    fn gpu_stats(&self) -> Option<GpuStats> {
        None
    }
}

pub fn os_name() -> String {
    System::distribution_id()
}
