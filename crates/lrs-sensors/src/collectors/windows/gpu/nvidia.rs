use nvml_wrapper::Nvml;
use nvml_wrapper::enum_wrappers::device::{Clock, TemperatureSensor};
use nvml_wrapper::error::NvmlError;

use super::match_nvml;
use super::values::GpuValues;

pub(crate) struct NvidiaGpus {
    // A `Device` borrows `Nvml`, so keep indices and look the device up on each read.
    nvml: Nvml,
    /// `(bus, device)` per located device; `indices` holds its NVML index, same order.
    locations: Vec<(u32, u32)>,
    indices: Vec<u32>,
}

impl NvidiaGpus {
    pub(crate) fn open() -> Result<Self, NvmlError> {
        let nvml = Nvml::init()?;
        let mut locations = Vec::new();
        let mut indices = Vec::new();
        for index in 0..nvml.device_count()? {
            let Ok(pci) = nvml.device_by_index(index).and_then(|d| d.pci_info()) else {
                continue;
            };
            locations.push((pci.bus, pci.device));
            indices.push(index);
        }
        Ok(Self {
            nvml,
            locations,
            indices,
        })
    }

    pub(crate) fn find(&self, bus: u32, device: u32) -> Option<u32> {
        match_nvml(Some((bus, device)), &self.locations).map(|i| self.indices[i])
    }

    pub(crate) fn read(&self, index: u32) -> Result<GpuValues, NvmlError> {
        let device = self.nvml.device_by_index(index)?;
        let memory = device.memory_info().ok();
        let power_mw = device.power_usage().ok();
        let limit_mw = device.enforced_power_limit().ok().filter(|&mw| mw > 0);

        Ok(GpuValues {
            load_percent: device.utilization_rates().ok().map(|u| u.gpu as f32),
            temperature_c: device
                .temperature(TemperatureSensor::Gpu)
                .ok()
                .map(|t| t as f32),
            fan_rpm: None,
            power_watts: power_mw.map(|mw| mw as f32 / 1000.0),
            power_percent: power_mw
                .zip(limit_mw)
                .map(|(mw, limit)| mw as f32 / limit as f32 * 100.0),
            core_clock_mhz: device.clock_info(Clock::Graphics).ok(),
            memory_clock_mhz: device.clock_info(Clock::Memory).ok(),
            vram_used_bytes: memory.as_ref().map(|m| m.used),
            vram_total_bytes: memory.as_ref().map(|m| m.total),
            shared_used_bytes: None,
        })
    }
}
