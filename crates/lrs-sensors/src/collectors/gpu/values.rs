//! One sample of GPU readings, as reported by one backend or merged from several.

/// GPU readings in base units. A field is `None` when the backend does not provide it
/// or has no value for it this sample (like load on the first sample).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct GpuValues {
    pub load_percent: Option<f32>,
    pub temperature_c: Option<f32>,
    pub fan_rpm: Option<u32>,
    pub power_watts: Option<f32>,
    /// Power draw relative to the board power limit.
    pub power_percent: Option<f32>,
    pub core_clock_mhz: Option<u32>,
    pub memory_clock_mhz: Option<u32>,
    pub vram_used_bytes: Option<u64>,
    pub vram_total_bytes: Option<u64>,
    /// System memory the GPU is using (all of it, for an integrated GPU).
    pub shared_used_bytes: Option<u64>,
}

/// Combines the Windows readings with NVML's: NVML wins wherever it has a value,
/// since it reads the driver directly (watts, exact clocks), and Windows fills the gaps.
pub(crate) fn merge(windows: GpuValues, nvml: Option<GpuValues>) -> GpuValues {
    let Some(nvml) = nvml else {
        return windows;
    };
    GpuValues {
        load_percent: nvml.load_percent.or(windows.load_percent),
        temperature_c: nvml.temperature_c.or(windows.temperature_c),
        fan_rpm: nvml.fan_rpm.or(windows.fan_rpm),
        power_watts: nvml.power_watts.or(windows.power_watts),
        power_percent: nvml.power_percent.or(windows.power_percent),
        core_clock_mhz: nvml.core_clock_mhz.or(windows.core_clock_mhz),
        memory_clock_mhz: nvml.memory_clock_mhz.or(windows.memory_clock_mhz),
        vram_used_bytes: nvml.vram_used_bytes.or(windows.vram_used_bytes),
        vram_total_bytes: nvml.vram_total_bytes.or(windows.vram_total_bytes),
        shared_used_bytes: nvml.shared_used_bytes.or(windows.shared_used_bytes),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nvml_wins_and_windows_fills_gaps() {
        let windows = GpuValues {
            temperature_c: Some(49.0),
            fan_rpm: Some(1100),
            shared_used_bytes: Some(1),
            ..GpuValues::default()
        };
        let nvml = GpuValues {
            temperature_c: Some(50.0),
            power_watts: Some(24.0),
            ..GpuValues::default()
        };
        let merged = merge(windows, Some(nvml));
        assert_eq!(merged.temperature_c, Some(50.0));
        assert_eq!(merged.fan_rpm, Some(1100));
        assert_eq!(merged.power_watts, Some(24.0));
        assert_eq!(merged.shared_used_bytes, Some(1));
    }

    #[test]
    fn no_nvml_means_windows_only() {
        let w = GpuValues {
            load_percent: Some(12.0),
            vram_total_bytes: Some(12 << 30),
            ..GpuValues::default()
        };
        assert_eq!(merge(w, None), w);
    }
}
