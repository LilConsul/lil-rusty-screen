//! The NVMe SMART / Health Information log page (log id `0x02`), read through the
//! Windows storage protocol pass-through, which needs no vendor driver.

use std::mem::{offset_of, size_of};

use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, NVMeDataTypeLogPage, PropertyStandardQuery, ProtocolTypeNvme,
    STORAGE_PROPERTY_QUERY, STORAGE_PROTOCOL_DATA_DESCRIPTOR, STORAGE_PROTOCOL_SPECIFIC_DATA,
    StorageDeviceProtocolSpecificProperty,
};

use crate::collectors::windows::storage::DiskHandle;

/// Log identifier of the SMART / Health Information page.
const HEALTH_LOG_ID: u32 = 0x02;
/// Size of the SMART / Health Information page.
const HEALTH_LOG_LEN: usize = 512;
/// One NVMe "data unit" is 1000 sectors of 512 bytes.
const DATA_UNIT_BYTES: f64 = 512_000.0;

/// Offsets in the log page (NVMe 1.4, section 5.14.1.2). Multi-byte fields are
/// little-endian; the 16-byte counters are `u128`.
const CRITICAL_WARNING: usize = 0;
const COMPOSITE_TEMPERATURE: usize = 1;
const AVAILABLE_SPARE: usize = 3;
const PERCENTAGE_USED: usize = 5;
const DATA_UNITS_READ: usize = 32;
const DATA_UNITS_WRITTEN: usize = 48;
const POWER_ON_HOURS: usize = 128;

/// The readings taken from one SMART / Health Information log page, in base units.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct HealthLog {
    /// Composite temperature in °C; `None` when the drive reports 0 K (no sensor).
    pub temperature: Option<f64>,
    /// Remaining spare capacity in percent.
    pub spare: f64,
    /// Vendor estimate of life used in percent; may exceed 100.
    pub wear: f64,
    /// Bytes read by the host over the drive's life.
    pub read: f64,
    /// Bytes written by the host over the drive's life.
    pub written: f64,
    /// Powered-on time in seconds.
    pub power_on: f64,
    /// `true` when no critical warning bit is set.
    pub healthy: bool,
}

impl HealthLog {
    /// Parses a log page; `None` if `bytes` is shorter than the 512-byte page.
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

/// Where the protocol-specific block starts, in the query and in the reply.
const QUERY_SPECIFIC: usize = offset_of!(STORAGE_PROPERTY_QUERY, AdditionalParameters);
const REPLY_SPECIFIC: usize = offset_of!(STORAGE_PROTOCOL_DATA_DESCRIPTOR, ProtocolSpecificData);
/// Room for the query or reply header, the protocol block and the log page.
const BUFFER_LEN: usize = if QUERY_SPECIFIC > REPLY_SPECIFIC {
    QUERY_SPECIFIC
} else {
    REPLY_SPECIFIC
} + size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>()
    + HEALTH_LOG_LEN;

/// Reads the SMART / Health Information log page of an NVMe drive.
///
/// Fails on drives that do not speak NVMe, and with access denied when Windows
/// requires administrator rights for the pass-through.
pub(super) fn health_log(disk: &DiskHandle) -> windows::core::Result<Option<HealthLog>> {
    // `u64` elements keep both the query and the reply 8-byte aligned.
    let mut buffer = vec![0u64; BUFFER_LEN.div_ceil(8)];
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProtocolSpecificProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    // The documented layout: the protocol block lives in `AdditionalParameters`, and
    // the log page follows it at `ProtocolDataOffset` (relative to the block).
    let specific = STORAGE_PROTOCOL_SPECIFIC_DATA {
        ProtocolType: ProtocolTypeNvme,
        DataType: NVMeDataTypeLogPage.0 as u32,
        ProtocolDataRequestValue: HEALTH_LOG_ID,
        ProtocolDataOffset: size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() as u32,
        ProtocolDataLength: HEALTH_LOG_LEN as u32,
        ..Default::default()
    };
    let base = buffer.as_mut_ptr().cast::<u8>();
    // SAFETY: the buffer holds at least `BUFFER_LEN` bytes, which covers the query
    // (written first) and the protocol block at `QUERY_SPECIFIC` (overwriting the
    // query's one-byte `AdditionalParameters` and its padding); both offsets are
    // multiples of 4 in an 8-byte aligned allocation, so the writes are aligned.
    unsafe {
        base.cast::<STORAGE_PROPERTY_QUERY>().write(query);
        base.add(QUERY_SPECIFIC)
            .cast::<STORAGE_PROTOCOL_SPECIFIC_DATA>()
            .write(specific);
    }

    let mut returned = 0u32;
    // SAFETY: input and output are the same live buffer of `BUFFER_LEN` bytes, as the
    // documented usage does (the I/O manager copies the input before writing the
    // output); `returned` is a valid out-pointer.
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

    // SAFETY: the allocation holds `BUFFER_LEN` initialized bytes (zeroed, then partly
    // overwritten by the driver), any byte pattern is a valid `u8`, and `buffer` is not
    // touched while `bytes` is alive.
    let bytes = unsafe { std::slice::from_raw_parts(base.cast_const(), BUFFER_LEN) };
    let bytes = &bytes[..(returned as usize).min(BUFFER_LEN)];
    Ok(log_page(bytes).and_then(HealthLog::parse))
}

/// The log page inside a `STORAGE_PROTOCOL_DATA_DESCRIPTOR` reply, bounds-checked
/// against the bytes the driver returned.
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
        // A page claiming to run past the reply is rejected.
        assert_eq!(log_page(&reply[..BUFFER_LEN - 1]), None);
        assert_eq!(log_page(&reply[..10]), None);
    }
}
