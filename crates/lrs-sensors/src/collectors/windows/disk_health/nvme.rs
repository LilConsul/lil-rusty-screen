//! The NVMe SMART log, read through the storage protocol pass-through (no vendor driver).

use std::mem::{offset_of, size_of};

use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, NVMeDataTypeLogPage, PropertyStandardQuery, ProtocolTypeNvme,
    STORAGE_PROPERTY_QUERY, STORAGE_PROTOCOL_DATA_DESCRIPTOR, STORAGE_PROTOCOL_SPECIFIC_DATA,
    StorageDeviceProtocolSpecificProperty,
};

use crate::collectors::windows::storage::DiskHandle;

const HEALTH_LOG_ID: u32 = 0x02;
const HEALTH_LOG_LEN: usize = 512;
/// One NVMe "data unit" is 1000 sectors of 512 bytes.
const DATA_UNIT_BYTES: f64 = 512_000.0;

/// Offsets in the log page (NVMe 1.4, 5.14.1.2). Little-endian; the 16-byte counters are `u128`.
const CRITICAL_WARNING: usize = 0;
const COMPOSITE_TEMPERATURE: usize = 1;
const AVAILABLE_SPARE: usize = 3;
const PERCENTAGE_USED: usize = 5;
const DATA_UNITS_READ: usize = 32;
const DATA_UNITS_WRITTEN: usize = 48;
const POWER_ON_HOURS: usize = 128;

#[derive(Debug, Clone, PartialEq)]
pub(super) struct HealthLog {
    /// °C; `None` when the drive reports 0 K (no sensor).
    pub temperature: Option<f64>,
    pub spare: f64,
    /// Vendor estimate of life used in percent; may exceed 100.
    pub wear: f64,
    pub read: f64,
    pub written: f64,
    /// Seconds.
    pub power_on: f64,
    /// No critical warning bit is set.
    pub healthy: bool,
}

impl HealthLog {
    pub(super) fn parse(bytes: &[u8]) -> Option<Self> {
        let page = bytes.get(..HEALTH_LOG_LEN)?;
        let counter = |at: usize| {
            let mut field = [0u8; 16];
            field.copy_from_slice(&page[at..at + 16]);
            u128::from_le_bytes(field) as f64
        };
        let kelvin =
            u16::from_le_bytes([page[COMPOSITE_TEMPERATURE], page[COMPOSITE_TEMPERATURE + 1]]);
        Some(Self {
            // Integer offset, as the NVMe specification and drive tools use.
            temperature: (kelvin != 0).then(|| f64::from(i32::from(kelvin) - 273)),
            spare: f64::from(page[AVAILABLE_SPARE]),
            wear: f64::from(page[PERCENTAGE_USED]),
            read: counter(DATA_UNITS_READ) * DATA_UNIT_BYTES,
            written: counter(DATA_UNITS_WRITTEN) * DATA_UNIT_BYTES,
            power_on: counter(POWER_ON_HOURS) * 3600.0,
            healthy: page[CRITICAL_WARNING] == 0,
        })
    }
}

const QUERY_SPECIFIC: usize = offset_of!(STORAGE_PROPERTY_QUERY, AdditionalParameters);
const REPLY_SPECIFIC: usize = offset_of!(STORAGE_PROTOCOL_DATA_DESCRIPTOR, ProtocolSpecificData);
const BUFFER_LEN: usize = if QUERY_SPECIFIC > REPLY_SPECIFIC {
    QUERY_SPECIFIC
} else {
    REPLY_SPECIFIC
} + size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>()
    + HEALTH_LOG_LEN;

/// Windows may require admin rights for the pass-through (access denied).
pub(super) fn health_log(disk: &DiskHandle) -> windows::core::Result<Option<HealthLog>> {
    // `u64` elements keep both the query and the reply 8-byte aligned.
    let mut buffer = vec![0u64; BUFFER_LEN.div_ceil(8)];
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProtocolSpecificProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // The protocol block lives in `AdditionalParameters`; `ProtocolDataOffset` is relative to it.
    let specific = STORAGE_PROTOCOL_SPECIFIC_DATA {
        ProtocolType: ProtocolTypeNvme,
        DataType: NVMeDataTypeLogPage.0 as u32,
        ProtocolDataRequestValue: HEALTH_LOG_ID,
        ProtocolDataOffset: size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() as u32,
        ProtocolDataLength: HEALTH_LOG_LEN as u32,
        ..Default::default()
    };
    let base = buffer.as_mut_ptr().cast::<u8>();
    // SAFETY: `BUFFER_LEN` covers the query and the protocol block at `QUERY_SPECIFIC`
    // (which overwrites `AdditionalParameters`); both writes are aligned.
    unsafe {
        base.cast::<STORAGE_PROPERTY_QUERY>().write(query);
        base.add(QUERY_SPECIFIC)
            .cast::<STORAGE_PROTOCOL_SPECIFIC_DATA>()
            .write(specific);
    }

    let mut returned = 0u32;
    // SAFETY: one live buffer of `BUFFER_LEN` bytes for input and output, as documented
    // (the input is copied before the output is written).
    unsafe {
        DeviceIoControl(
            disk.raw(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(base.cast_const().cast()),
            BUFFER_LEN as u32,
            Some(base.cast()),
            BUFFER_LEN as u32,
            Some(&mut returned),
            None,
        )?;
    }

    // SAFETY: `BUFFER_LEN` initialized bytes; `buffer` is untouched while `bytes` lives.
    let bytes = unsafe { std::slice::from_raw_parts(base.cast_const(), BUFFER_LEN) };
    let bytes = &bytes[..(returned as usize).min(BUFFER_LEN)];
    Ok(log_page(bytes).and_then(HealthLog::parse))
}

fn log_page(reply: &[u8]) -> Option<&[u8]> {
    let field = |offset: usize| -> Option<usize> {
        let at = REPLY_SPECIFIC + offset;
        let raw = reply.get(at..at + 4)?;
        Some(u32::from_ne_bytes(raw.try_into().ok()?) as usize)
    };
    let offset = field(offset_of!(
        STORAGE_PROTOCOL_SPECIFIC_DATA,
        ProtocolDataOffset
    ))?;
    let length = field(offset_of!(
        STORAGE_PROTOCOL_SPECIFIC_DATA,
        ProtocolDataLength
    ))?;
    let start = REPLY_SPECIFIC.checked_add(offset)?;
    reply.get(start..start.checked_add(length)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(buf: &mut [u8], at: usize, bytes: &[u8]) {
        buf[at..at + bytes.len()].copy_from_slice(bytes);
    }

    #[test]
    fn nvme_health_log_is_parsed() {
        let mut buf = [0u8; 512];
        put(&mut buf, 1, &318u16.to_le_bytes());
        buf[3] = 100;
        buf[5] = 3;
        put(&mut buf, 48, &1_000_000u128.to_le_bytes());
        put(&mut buf, 128, &1234u128.to_le_bytes());
        let log = HealthLog::parse(&buf).expect("a full log page parses");
        assert_eq!(log.temperature, Some(45.0));
        assert_eq!(log.spare, 100.0);
        assert_eq!(log.wear, 3.0);
        assert_eq!(log.written, 512_000_000_000.0);
        assert_eq!(log.power_on, 1234.0 * 3600.0);
        assert!(log.healthy);
    }

    #[test]
    fn units_read_warning_and_overrun_wear_are_parsed() {
        let mut buf = [0u8; 512];
        buf[0] = 0b100;
        // The drive may outlive the vendor's estimate; the field saturates at 255.
        buf[5] = 130;
        put(&mut buf, 32, &2_000u128.to_le_bytes());
        let log = HealthLog::parse(&buf).expect("a full log page parses");
        assert!(!log.healthy);
        assert_eq!(log.wear, 130.0);
        assert_eq!(log.read, 1_024_000_000.0);
        assert_eq!(log.written, 0.0);
    }

    #[test]
    fn short_buffer_is_rejected() {
        assert!(HealthLog::parse(&[0; 100]).is_none());
    }

    #[test]
    fn zero_kelvin_is_no_temperature() {
        let log = HealthLog::parse(&[0; 512]).expect("a full log page parses");
        assert_eq!(log.temperature, None);
    }

    #[test]
    fn log_page_is_bounds_checked() {
        let offset =
            REPLY_SPECIFIC + offset_of!(STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataOffset);
        let length =
            REPLY_SPECIFIC + offset_of!(STORAGE_PROTOCOL_SPECIFIC_DATA, ProtocolDataLength);
        let mut reply = vec![0u8; BUFFER_LEN];
        put(&mut reply, offset, &40u32.to_ne_bytes());
        put(&mut reply, length, &512u32.to_ne_bytes());
        assert_eq!(log_page(&reply).map(<[u8]>::len), Some(512));
        assert_eq!(log_page(&reply[..BUFFER_LEN - 1]), None);
        assert_eq!(log_page(&reply[..10]), None);
    }
}
