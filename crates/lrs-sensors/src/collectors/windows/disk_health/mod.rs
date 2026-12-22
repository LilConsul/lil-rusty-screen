//! The `disk-health` collector: per physical disk, the drive temperature and, for
//! NVMe drives, wear, spare capacity, lifetime traffic, power-on time and health,
//! added to the `disk:*` groups of the `disk-io` collector.

mod nvme;

use std::fmt;
use std::mem::{offset_of, size_of};
use std::time::Duration;

use windows::Win32::Foundation::ERROR_ACCESS_DENIED;
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
    STORAGE_TEMPERATURE_DATA_DESCRIPTOR, STORAGE_TEMPERATURE_INFO,
    STORAGE_TEMPERATURE_VALUE_NOT_REPORTED, StorageDeviceTemperatureProperty,
};

use super::storage::{self, DiskHandle, PhysicalDisk};
use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};
use nvme::HealthLog;

/// Room for the temperature descriptor and a few sensor entries.
const TEMPERATURE_BUFFER: usize = 256;

/// Reads drive temperature and NVMe SMART / health data.
///
/// Owns no group: it extends each `disk:<serial>` group of the `disk-io` collector
/// (see [`Output::extend`]) with `temp`, and for NVMe drives `health`, `wear`,
/// `spare`, `written`, `read_total` and `power_on`. What a disk supports is probed by
/// [`discover`](Collector::discover); a disk whose queries are refused for lack of
/// administrator rights gets a note on every `collect`.
///
/// [`new`](Self::new) does no I/O. Disks are re-enumerated every minute.
#[derive(Default)]
pub struct DiskHealthCollector {
    disks: Vec<Disk>,
}

impl fmt::Debug for DiskHealthCollector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiskHealthCollector")
            .field("disks", &self.disks.len())
            .finish()
    }
}

/// A physical disk and the health data it answered for when probed.
struct Disk {
    info: PhysicalDisk,
    /// The storage stack reports a temperature (`StorageDeviceTemperatureProperty`).
    temperature: bool,
    /// The drive returns the NVMe SMART / Health Information log page.
    nvme: bool,
    /// A probe was refused for lack of administrator rights.
    denied: bool,
}

impl DiskHealthCollector {
    /// Creates the collector; the disks are probed by [`discover`](Collector::discover).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// `true` if `err` means Windows wants administrator rights for the query.
fn is_access_denied(err: &windows::core::Error) -> bool {
    err.code() == ERROR_ACCESS_DENIED.to_hresult()
}

/// Probes which health queries `info` answers.
fn probe(info: PhysicalDisk) -> Disk {
    let mut disk = Disk {
        info,
        temperature: false,
        nvme: false,
        denied: false,
    };
    let Ok(handle) = storage::open(disk.info.index) else {
        return disk;
    };
    match temperature(&handle) {
        Ok(celsius) => disk.temperature = celsius.is_some(),
        Err(err) => disk.denied |= is_access_denied(&err),
    }
    match nvme::health_log(&handle) {
        Ok(log) => disk.nvme = log.is_some(),
        Err(err) => disk.denied |= is_access_denied(&err),
    }
    disk
}

/// The drive temperature in °C from `StorageDeviceTemperatureProperty`: the first
/// entry, which Windows documents as the device's overall temperature. `Ok(None)` if
/// the reply holds no entry or the entry has no value.
fn temperature(disk: &DiskHandle) -> windows::core::Result<Option<f64>> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceTemperatureProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // `u64` elements keep the descriptor 8-byte aligned.
    let mut buffer = [0u64; TEMPERATURE_BUFFER / 8];
    let mut returned = 0u32;
    // SAFETY: the input is a valid query of the size passed, the output buffer is
    // `TEMPERATURE_BUFFER` bytes, and `returned` is a valid out-pointer.
    unsafe {
        DeviceIoControl(
            disk.raw(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::from_ref(&query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buffer.as_mut_ptr().cast()),
            TEMPERATURE_BUFFER as u32,
            Some(&mut returned),
            None,
        )?;
    }
    // SAFETY: `buffer` is `TEMPERATURE_BUFFER` initialized bytes and any byte pattern
    // is a valid `u8`.
    let bytes =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), TEMPERATURE_BUFFER) };
    Ok(parse_temperature(
        &bytes[..(returned as usize).min(TEMPERATURE_BUFFER)],
    ))
}

/// The first entry's temperature from the bytes of a
/// `STORAGE_TEMPERATURE_DATA_DESCRIPTOR`, bounds-checked against the reply. `None` for
/// the marker Windows uses when the drive did not report the temperature.
fn parse_temperature(reply: &[u8]) -> Option<f64> {
    const INFO_COUNT: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, InfoCount);
    const FIRST: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo)
        + offset_of!(STORAGE_TEMPERATURE_INFO, Temperature);
    let count = u16::from_ne_bytes(reply.get(INFO_COUNT..INFO_COUNT + 2)?.try_into().ok()?);
    let raw = u16::from_ne_bytes(reply.get(FIRST..FIRST + 2)?.try_into().ok()?);
    let reported = count > 0 && u32::from(raw) != STORAGE_TEMPERATURE_VALUE_NOT_REPORTED;
    reported.then(|| f64::from(raw.cast_signed()))
}

/// One sample of a disk's health queries.
#[derive(Default)]
struct Reading {
    temperature: Option<f64>,
    log: Option<HealthLog>,
    denied: bool,
}

/// Runs the queries `disk` answered when probed. A failed query leaves its values
/// `None`, so the published shape stays the same.
fn read(disk: &Disk) -> Reading {
    let mut reading = Reading::default();
    let Ok(handle) = storage::open(disk.info.index) else {
        return reading;
    };
    if disk.temperature {
        match temperature(&handle) {
            Ok(celsius) => reading.temperature = celsius,
            Err(err) => reading.denied |= is_access_denied(&err),
        }
    }
    if disk.nvme {
        match nvme::health_log(&handle) {
            Ok(log) => reading.log = log,
            Err(err) => reading.denied |= is_access_denied(&err),
        }
    }
    reading
}

impl Collector for DiskHealthCollector {
    fn name(&self) -> &'static str {
        "disk-health"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(60)
    }

    fn discover_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(60))
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        self.disks = storage::physical_disks().into_iter().map(probe).collect();
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        for disk in &self.disks {
            let reading = read(disk);
            if disk.denied || reading.denied {
                // The diagnostic carries the collector name, so the message omits it.
                out.note(format!(
                    "{}: SMART data needs admin rights",
                    disk.info.model
                ));
            }
            if !disk.temperature && !disk.nvme {
                continue;
            }
            let log = reading.log.as_ref();
            let group = out.extend(disk.info.id.clone(), GroupKind::Disk);
            group.number(
                "temp",
                "Temperature",
                Kind::Temperature,
                reading
                    .temperature
                    .or_else(|| log.and_then(|log| log.temperature)),
            );
            if disk.nvme {
                group.text(
                    "health",
                    "Health",
                    log.map(|log| if log.healthy { "ok" } else { "warning" }.to_owned()),
                );
                group.number("wear", "Wear", Kind::Ratio, log.map(|log| log.wear));
                group.number(
                    "spare",
                    "Available spare",
                    Kind::Ratio,
                    log.map(|log| log.spare),
                );
                group.number(
                    "written",
                    "Data written",
                    Kind::Data,
                    log.map(|log| log.written),
                );
                group.number(
                    "read_total",
                    "Data read",
                    Kind::Data,
                    log.map(|log| log.read),
                );
                group.number(
                    "power_on",
                    "Power-on time",
                    Kind::Duration,
                    log.map(|log| log.power_on),
                );
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{is_valid_group_id, is_valid_id};

    #[test]
    fn temperature_descriptor_is_bounds_checked() {
        const COUNT: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, InfoCount);
        const FIRST: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo)
            + offset_of!(STORAGE_TEMPERATURE_INFO, Temperature);
        let mut reply = vec![0u8; size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>()];
        reply[FIRST..FIRST + 2].copy_from_slice(&41i16.to_ne_bytes());
        assert_eq!(parse_temperature(&reply), None, "no entries");
        reply[COUNT..COUNT + 2].copy_from_slice(&1u16.to_ne_bytes());
        assert_eq!(parse_temperature(&reply), Some(41.0));
        assert_eq!(parse_temperature(&reply[..FIRST + 1]), None);
        reply[FIRST..FIRST + 2].copy_from_slice(&(-5i16).to_ne_bytes());
        assert_eq!(parse_temperature(&reply), Some(-5.0));
    }

    #[test]
    fn unreported_temperature_is_none() {
        const COUNT: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, InfoCount);
        const FIRST: usize = offset_of!(STORAGE_TEMPERATURE_DATA_DESCRIPTOR, TemperatureInfo)
            + offset_of!(STORAGE_TEMPERATURE_INFO, Temperature);
        let mut reply = vec![0u8; size_of::<STORAGE_TEMPERATURE_DATA_DESCRIPTOR>()];
        reply[COUNT..COUNT + 2].copy_from_slice(&1u16.to_ne_bytes());
        reply[FIRST..FIRST + 2].copy_from_slice(&0x8000u16.to_ne_bytes());
        assert_eq!(parse_temperature(&reply), None);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = DiskHealthCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for _ in 0..2 {
            let mut out = Output::default();
            collector.collect(&mut out);
            for group in out.groups().iter().chain(out.extensions()) {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
        }
    }
}
