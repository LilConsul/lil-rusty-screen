//! Vendor-neutral readings from Windows itself: DXGI, D3DKMT and performance counters.

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

use super::counters::{Engines, GpuCounters};
use super::d3dkmt::{Caps, KmtAdapter};
use super::values::GpuValues;

pub(crate) use super::counters::LuidKey;

pub(crate) const NVIDIA_VENDOR_ID: u32 = 0x10DE;

pub(crate) struct WindowsGpu {
    name: String,
    luid: LuidKey,
    vendor_id: u32,
    vram_total_bytes: u64,
    adapter: KmtAdapter,
    caps: Option<Caps>,
    /// Without counters there is still telemetry, only no load or memory usage.
    counters: Option<GpuCounters>,
    /// At the last `refresh`.
    engines: Option<Engines>,
}

impl WindowsGpu {
    pub(crate) fn all_adapters() -> windows::core::Result<Vec<(LuidKey, Result<Self, String>)>> {
        Ok(hardware_adapters()?
            .iter()
            .map(|desc| {
                let name = description(desc);
                let gpu = Self::open(desc, name.clone())
                    .map_err(|err| format!("{name} unavailable: cannot open the adapter: {err}"));
                (luid_key(desc), gpu)
            })
            .collect())
    }

    fn open(desc: &DXGI_ADAPTER_DESC1, name: String) -> windows::core::Result<Self> {
        let adapter = KmtAdapter::open(desc.AdapterLuid)?;
        Ok(Self {
            name,
            luid: luid_key(desc),
            vendor_id: desc.VendorId,
            vram_total_bytes: desc.DedicatedVideoMemory as u64,
            caps: adapter.caps().ok(),
            adapter,
            counters: GpuCounters::open().ok(),
            engines: None,
        })
    }

    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn is_nvidia(&self) -> bool {
        self.vendor_id == NVIDIA_VENDOR_ID
    }

    /// A zero maximum means the driver does not report it.
    pub(crate) fn has_temperature(&self) -> bool {
        self.caps.is_some_and(|c| c.max_temperature_deci_c > 0)
    }

    pub(crate) fn has_fan(&self) -> bool {
        self.caps.is_some_and(|c| c.max_fan_rpm > 0)
    }

    pub(crate) fn pci_location(&self) -> Option<(u32, u32)> {
        self.adapter.pci_address().ok()
    }

    /// Load is time-based: call once per interval, before `read`.
    pub(crate) fn refresh(&mut self) {
        if let Some(counters) = &mut self.counters {
            counters.collect();
            self.engines = counters.engines(self.luid);
        }
    }

    pub(crate) fn engine_loads(&self) -> Vec<(String, f32)> {
        self.engines
            .as_ref()
            .map(Engines::type_loads)
            .unwrap_or_default()
    }

    pub(crate) fn read(&mut self) -> windows::core::Result<GpuValues> {
        let perf = self.adapter.perf_data()?;
        let (vram_used_bytes, shared_used_bytes) = match &mut self.counters {
            Some(counters) => (
                counters.dedicated_memory_bytes(self.luid),
                counters.shared_memory_bytes(self.luid),
            ),
            None => (None, None),
        };
        Ok(GpuValues {
            load_percent: self.engines.as_ref().map(Engines::busiest_percent),
            temperature_c: self
                .has_temperature()
                .then_some(perf.temperature_deci_c as f32 / 10.0),
            fan_rpm: self.has_fan().then_some(perf.fan_rpm),
            power_watts: None,
            power_percent: (perf.power_deci_percent > 0)
                .then_some(perf.power_deci_percent as f32 / 10.0),
            core_clock_mhz: self
                .adapter
                .core_frequency_hz()
                .ok()
                .filter(|&hz| hz > 0)
                .map(hz_to_mhz),
            memory_clock_mhz: (perf.memory_frequency_hz > 0)
                .then(|| hz_to_mhz(perf.memory_frequency_hz)),
            vram_used_bytes,
            vram_total_bytes: Some(self.vram_total_bytes),
            shared_used_bytes,
        })
    }
}

pub(crate) fn adapter_luids() -> windows::core::Result<Vec<LuidKey>> {
    Ok(hardware_adapters()?.iter().map(luid_key).collect())
}

fn description(desc: &DXGI_ADAPTER_DESC1) -> String {
    String::from_utf16_lossy(&desc.Description)
        .trim_end_matches('\0')
        .trim()
        .to_owned()
}

fn luid_key(desc: &DXGI_ADAPTER_DESC1) -> LuidKey {
    (desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart)
}

fn hz_to_mhz(hz: u64) -> u32 {
    (hz / 1_000_000) as u32
}

fn hardware_adapters() -> windows::core::Result<Vec<DXGI_ADAPTER_DESC1>> {
    // SAFETY: plain COM factory creation.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut adapters = Vec::new();
    let mut index = 0;
    // SAFETY: fails once `index` passes the last adapter.
    while let Ok(adapter) = unsafe { factory.EnumAdapters1(index) } {
        index += 1;
        // SAFETY: `adapter` is a valid COM interface returned above.
        let desc = unsafe { adapter.GetDesc1()? };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 {
            adapters.push(desc);
        }
    }
    Ok(adapters)
}
