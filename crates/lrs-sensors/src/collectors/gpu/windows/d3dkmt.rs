//! Driver-reported GPU telemetry through the D3DKMT kernel thunks (WDDM 2.4+).
//!
//! This is where Task Manager gets GPU temperature: every WDDM driver can
//! report it, regardless of the vendor.

use std::ffi::c_void;

use windows::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERADDRESS,
    D3DKMT_CLOSEADAPTER, D3DKMT_NODE_PERFDATA, D3DKMT_OPENADAPTERFROMLUID, D3DKMT_QUERYADAPTERINFO,
    D3DKMTCloseAdapter, D3DKMTOpenAdapterFromLuid, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERADDRESS, KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERPERFDATA_CAPS,
    KMTQAITYPE_NODEPERFDATA, KMTQUERYADAPTERINFOTYPE,
};
use windows::Win32::Foundation::LUID;

/// What the driver says it can report. A zero maximum means "not supported".
#[derive(Debug, Clone, Copy)]
pub struct Caps {
    pub max_fan_rpm: u32,
    pub max_temperature_deci_c: u32,
}

/// Raw adapter-wide telemetry, in the units the driver uses.
#[derive(Debug, Clone, Copy)]
pub struct PerfData {
    pub temperature_deci_c: u32,
    pub fan_rpm: u32,
    /// Power draw in tenths of a percent of the power limit.
    pub power_deci_percent: u32,
    pub memory_frequency_hz: u64,
}

pub struct KmtAdapter {
    handle: u32,
}

impl KmtAdapter {
    pub fn open(luid: LUID) -> windows::core::Result<Self> {
        let mut open = D3DKMT_OPENADAPTERFROMLUID {
            AdapterLuid: luid,
            ..Default::default()
        };
        // SAFETY: `open` is a valid, initialized struct the call fills in.
        unsafe { D3DKMTOpenAdapterFromLuid(&mut open) }.ok()?;
        Ok(Self {
            handle: open.hAdapter,
        })
    }

    pub fn caps(&self) -> windows::core::Result<Caps> {
        let mut caps = D3DKMT_ADAPTER_PERFDATACAPS::default();
        self.query(KMTQAITYPE_ADAPTERPERFDATA_CAPS, &mut caps)?;
        Ok(Caps {
            max_fan_rpm: caps.MaxFanRPM,
            max_temperature_deci_c: caps.TemperatureMax,
        })
    }

    pub fn perf_data(&self) -> windows::core::Result<PerfData> {
        let mut data = D3DKMT_ADAPTER_PERFDATA::default();
        self.query(KMTQAITYPE_ADAPTERPERFDATA, &mut data)?;
        Ok(PerfData {
            temperature_deci_c: data.Temperature,
            fan_rpm: data.FanRPM,
            power_deci_percent: data.Power,
            memory_frequency_hz: data.MemoryFrequency,
        })
    }

    /// The adapter's PCI location as `(bus, device)`.
    pub fn pci_address(&self) -> windows::core::Result<(u32, u32)> {
        let mut address = D3DKMT_ADAPTERADDRESS::default();
        self.query(KMTQAITYPE_ADAPTERADDRESS, &mut address)?;
        Ok((address.BusNumber, address.DeviceNumber))
    }

    /// Current clock of engine node 0 (the 3D engine) in Hz.
    pub fn core_frequency_hz(&self) -> windows::core::Result<u64> {
        let mut node = D3DKMT_NODE_PERFDATA::default();
        self.query(KMTQAITYPE_NODEPERFDATA, &mut node)?;
        Ok(node.Frequency)
    }

    fn query<T>(&self, kind: KMTQUERYADAPTERINFOTYPE, out: &mut T) -> windows::core::Result<()> {
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.handle,
            Type: kind,
            pPrivateDriverData: out as *mut T as *mut c_void,
            PrivateDriverDataSize: size_of::<T>() as u32,
        };
        // SAFETY: the handle is open, and the private data pointer and size
        // describe `out`, which stays borrowed for the whole synchronous call.
        unsafe { D3DKMTQueryAdapterInfo(&mut query) }.ok()
    }
}

impl Drop for KmtAdapter {
    fn drop(&mut self) {
        let close = D3DKMT_CLOSEADAPTER {
            hAdapter: self.handle,
        };
        // SAFETY: we own the adapter handle and close it exactly once, here.
        let _ = unsafe { D3DKMTCloseAdapter(&close) };
    }
}
