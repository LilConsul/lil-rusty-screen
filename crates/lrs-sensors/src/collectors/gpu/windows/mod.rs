//! Vendor-neutral GPU backend built on what Windows itself exposes:
//! DXGI to find the adapters, D3DKMT for telemetry, performance counters for
//! load and memory usage. Works for NVIDIA, AMD and Intel alike, as long as the
//! driver reports the data (if Task Manager shows a GPU temperature, so do we).

mod d3dkmt;
mod pdh;

use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ADAPTER_DESC1, DXGI_ADAPTER_FLAG_SOFTWARE, IDXGIFactory1,
};

use self::d3dkmt::{Caps, KmtAdapter};
use self::pdh::GpuCounters;
use super::values::GpuValues;

pub(crate) use self::pdh::LuidKey;

/// PCI vendor id of NVIDIA, whose adapters NVML can also read.
pub(crate) const NVIDIA_VENDOR_ID: u32 = 0x10DE;

pub(crate) struct WindowsGpu {
    name: String,
    luid: LuidKey,
    vendor_id: u32,
    vram_total_bytes: u64,
    adapter: KmtAdapter,
    caps: Option<Caps>,
    /// Without counters we still have telemetry, just no load and memory usage.
    counters: Option<GpuCounters>,
}

impl WindowsGpu {
    /// Tries to open every hardware adapter, in DXGI order (the primary display
    /// adapter first). Each adapter is opened on its own, so one that fails does not
    /// hide the others: its slot holds a message naming it and giving the reason.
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
        })
    }

    /// The adapter description, e.g. `NVIDIA GeForce RTX 3060`.
    pub(crate) fn name(&self) -> &str {
        &self.name
    }

    pub(crate) fn is_nvidia(&self) -> bool {
        self.vendor_id == NVIDIA_VENDOR_ID
    }

    /// Whether the driver reports a temperature (a zero maximum means it does not).
    pub(crate) fn has_temperature(&self) -> bool {
        self.caps.is_some_and(|c| c.max_temperature_deci_c > 0)
    }

    /// Whether the driver reports a fan speed (a zero maximum means it does not).
    pub(crate) fn has_fan(&self) -> bool {
        self.caps.is_some_and(|c| c.max_fan_rpm > 0)
    }

    /// The adapter's PCI location as `(bus, device)`, used to find it in NVML.
    pub(crate) fn pci_location(&self) -> Option<(u32, u32)> {
        self.adapter.pci_address().ok()
    }

    /// Takes a new counter sample. Load is time-based, so call this once per
    /// collection interval before reading.
    pub(crate) fn refresh(&mut self) {
        if let Some(counters) = &mut self.counters {
            counters.collect();
        }
    }

    /// Load per engine type (`3D`, `Copy`, `VideoDecode`, ...), sorted by type.
    pub(crate) fn engine_loads(&self) -> Vec<(String, f32)> {
        self.counters
            .as_ref()
            .map(|c| c.engine_type_loads(self.luid))
            .unwrap_or_default()
    }

    /// Fails when the driver telemetry cannot be read this sample.
    pub(crate) fn read(&self) -> windows::core::Result<GpuValues> {
        let perf = self.adapter.perf_data()?;
        let counters = self.counters.as_ref();
        Ok(GpuValues {
            load_percent: counters.and_then(|c| c.utilization_percent(self.luid)),
            temperature_c: self
                .has_temperature()
                .then(|| perf.temperature_deci_c as f32 / 10.0),
            fan_rpm: self.has_fan().then_some(perf.fan_rpm),
            power_watts: None,
            power_percent: (perf.power_deci_percent > 0)
                .then(|| perf.power_deci_percent as f32 / 10.0),
            core_clock_mhz: self
                .adapter
                .core_frequency_hz()
                .ok()
                .filter(|&hz| hz > 0)
                .map(hz_to_mhz),
            memory_clock_mhz: (perf.memory_frequency_hz > 0)
                .then(|| hz_to_mhz(perf.memory_frequency_hz)),
            vram_used_bytes: counters.and_then(|c| c.dedicated_memory_bytes(self.luid)),
            vram_total_bytes: Some(self.vram_total_bytes),
            shared_used_bytes: counters.and_then(|c| c.shared_memory_bytes(self.luid)),
        })
    }
}

/// The LUIDs of every hardware adapter, in DXGI order, without opening them: a cheap
/// way to tell whether the set of adapters changed.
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

/// All real (non-software) adapters DXGI knows about.
fn hardware_adapters() -> windows::core::Result<Vec<DXGI_ADAPTER_DESC1>> {
    // SAFETY: plain COM factory creation; the result is reference-counted by `windows`.
    let factory: IDXGIFactory1 = unsafe { CreateDXGIFactory1()? };
    let mut adapters = Vec::new();
    let mut index = 0;
    // SAFETY: `EnumAdapters1` returns an error once `index` passes the last adapter.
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
