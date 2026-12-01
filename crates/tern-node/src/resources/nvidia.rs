use nvml_wrapper::Nvml;
use tern_proto::GpuStats;
use tracing::warn;

pub struct Nvidia {
    nvml: Nvml,
}

impl Nvidia {
    pub fn init() -> Option<Self> {
        match Nvml::init() {
            Ok(nvml) => Some(Self { nvml }),
            Err(e) => {
                warn!("NVML unavailable: {e}");
                None
            }
        }
    }

    pub fn stats(&self) -> Option<GpuStats> {
        let dev = self.nvml.device_by_index(0).ok()?;
        let mem = dev.memory_info().ok()?;
        Some(GpuStats {
            name: dev.name().ok()?,
            util_percent: dev.utilization_rates().ok()?.gpu,
            vram_free_mb: mem.free / (1024 * 1024),
            vram_total_mb: mem.total / (1024 * 1024),
        })
    }
}
