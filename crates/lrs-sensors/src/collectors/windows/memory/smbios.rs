//! RAM speed, type and module count from the SMBIOS tables the firmware hands to
//! Windows.
//!
//! Each installed module is a "Memory Device" structure (type 17) that records its
//! memory type, its rated speed and the speed it is actually configured to run at.

use windows::Win32::System::SystemInformation::{GetSystemFirmwareTable, RSMB};

/// `RawSMBIOSData` header in front of the table: version info and table length.
const RAW_HEADER_LEN: usize = 8;
const MEMORY_DEVICE: u8 = 17;
const END_OF_TABLE: u8 = 127;

// Offsets inside a type 17 structure.
const SIZE: usize = 0x0C;
const MEMORY_TYPE: usize = 0x12;
const SPEED: usize = 0x15;
const CONFIGURED_SPEED: usize = 0x20;
const EXTENDED_SPEED: usize = 0x54;
const EXTENDED_CONFIGURED_SPEED: usize = 0x58;

/// What the firmware reports about the installed RAM.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(super) struct SmbiosMemory {
    /// Fastest configured speed in MT/s (megatransfers per second: the "3200" in
    /// DDR4-3200). `None` if the firmware does not report it.
    pub speed_mts: Option<u32>,
    /// Memory technology of the first populated slot, e.g. `"DDR5"`.
    pub kind: Option<&'static str>,
    /// Number of populated slots.
    pub modules: u32,
}

/// Reads and parses the firmware's SMBIOS table; `None` if Windows has none.
pub(super) fn read() -> Option<SmbiosMemory> {
    // SAFETY: with no buffer the call only returns the size it needs.
    let size = unsafe { GetSystemFirmwareTable(RSMB, 0, None) };
    if size == 0 {
        return None;
    }
    let mut buffer = vec![0u8; size as usize];
    // SAFETY: the buffer is a valid writable slice; the function writes at most its length.
    let written = unsafe { GetSystemFirmwareTable(RSMB, 0, Some(&mut buffer)) };
    if written == 0 || written as usize > buffer.len() {
        return None;
    }
    buffer.truncate(written as usize);
    Some(parse(&buffer))
}

/// Summarises the memory devices of a raw SMBIOS table.
fn parse(raw: &[u8]) -> SmbiosMemory {
    let Some(table) = raw.get(RAW_HEADER_LEN..) else {
        return SmbiosMemory::default();
    };
    // A size of 0 means an empty slot.
    let populated: Vec<&[u8]> = structures(table)
        .filter(|s| s[0] == MEMORY_DEVICE)
        .filter(|device| read_u16(device, SIZE).is_some_and(|size| size != 0))
        .collect();
    SmbiosMemory {
        speed_mts: populated.iter().filter_map(|d| module_speed_mts(d)).max(),
        kind: populated
            .first()
            .and_then(|device| device.get(MEMORY_TYPE).copied())
            .and_then(memory_type_name),
        modules: populated.len() as u32,
    }
}

/// Name of an SMBIOS memory type code; `None` for codes this crate does not name.
fn memory_type_name(code: u8) -> Option<&'static str> {
    Some(match code {
        0x18 => "DDR3",
        0x1A => "DDR4",
        0x1B => "LPDDR",
        0x1C => "LPDDR2",
        0x1D => "LPDDR3",
        0x1E => "LPDDR4",
        0x22 => "DDR5",
        0x23 => "LPDDR5",
        _ => return None,
    })
}

/// The formatted part of every structure in the table, in order.
fn structures(table: &[u8]) -> impl Iterator<Item = &[u8]> {
    let mut rest = table;
    std::iter::from_fn(move || {
        let length = *rest.get(1)? as usize;
        if rest[0] == END_OF_TABLE || length < 4 {
            return None;
        }
        let formatted = rest.get(..length)?;
        // The formatted part is followed by its strings, ending with a double null.
        let strings_len = rest[length..].windows(2).position(|pair| pair == [0, 0])? + 2;
        rest = &rest[length + strings_len..];
        Some(formatted)
    })
}

fn module_speed_mts(device: &[u8]) -> Option<u32> {
    let configured = speed_field(device, CONFIGURED_SPEED, EXTENDED_CONFIGURED_SPEED);
    configured.or_else(|| speed_field(device, SPEED, EXTENDED_SPEED))
}

/// A 16-bit speed, or its 32-bit extended field when the speed is too large (0xFFFF).
/// 0 means unknown.
fn speed_field(device: &[u8], offset: usize, extended_offset: usize) -> Option<u32> {
    let speed = match read_u16(device, offset)? {
        0xFFFF => read_u32(device, extended_offset)? & 0x7FFF_FFFF,
        speed => u32::from(speed),
    };
    (speed != 0).then_some(speed)
}

fn read_u16(bytes: &[u8], offset: usize) -> Option<u16> {
    Some(u16::from_le_bytes(*bytes.get(offset..)?.first_chunk()?))
}

fn read_u32(bytes: &[u8], offset: usize) -> Option<u32> {
    Some(u32::from_le_bytes(*bytes.get(offset..)?.first_chunk()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    const DDR4: u8 = 0x1A;

    /// A type 17 structure (SMBIOS 3.3 length) with one string and the given fields;
    /// `kind` is the memory type byte.
    fn memory_device(size_mb: u16, kind: u8, speed: u16, configured: u16) -> Vec<u8> {
        let mut s = vec![0u8; 0x5C];
        s[0] = MEMORY_DEVICE;
        s[1] = 0x5C;
        s[MEMORY_TYPE] = kind;
        s[SIZE..SIZE + 2].copy_from_slice(&size_mb.to_le_bytes());
        s[SPEED..SPEED + 2].copy_from_slice(&speed.to_le_bytes());
        s[CONFIGURED_SPEED..CONFIGURED_SPEED + 2].copy_from_slice(&configured.to_le_bytes());
        s.extend_from_slice(b"DIMM 0\0\0");
        s
    }

    fn raw_table(structures: &[Vec<u8>]) -> Vec<u8> {
        let mut raw = vec![0u8; RAW_HEADER_LEN];
        // A structure without strings (type 0, BIOS info), to test the skipping.
        raw.extend_from_slice(&[0, 4, 0, 0, 0, 0]);
        for s in structures {
            raw.extend_from_slice(s);
        }
        raw.extend_from_slice(&[END_OF_TABLE, 4, 0, 0, 0, 0]);
        raw
    }

    #[test]
    fn configured_speed_wins_over_rated_speed() {
        let raw = raw_table(&[memory_device(8192, DDR4, 3600, 3200)]);
        assert_eq!(parse(&raw).speed_mts, Some(3200));
    }

    #[test]
    fn falls_back_to_rated_speed() {
        let raw = raw_table(&[memory_device(8192, DDR4, 2666, 0)]);
        assert_eq!(parse(&raw).speed_mts, Some(2666));
    }

    #[test]
    fn empty_slots_are_ignored() {
        let raw = raw_table(&[
            memory_device(0, DDR4, 4800, 4800),
            memory_device(8192, DDR4, 3200, 3200),
        ]);
        assert_eq!(parse(&raw).speed_mts, Some(3200));
    }

    #[test]
    fn extended_speed_is_used_above_65534() {
        let mut device = memory_device(8192, DDR4, 0xFFFF, 0xFFFF);
        device[EXTENDED_CONFIGURED_SPEED..EXTENDED_CONFIGURED_SPEED + 4]
            .copy_from_slice(&70_000u32.to_le_bytes());
        assert_eq!(parse(&raw_table(&[device])).speed_mts, Some(70_000));
    }

    #[test]
    fn truncated_table_is_not_a_panic() {
        let raw = raw_table(&[memory_device(8192, DDR4, 3200, 3200)]);
        assert_eq!(parse(&raw[..20]).speed_mts, None);
        assert_eq!(parse(&[]).speed_mts, None);
    }

    #[test]
    fn ddr4_type_is_recognised() {
        let raw = raw_table(&[
            memory_device(8192, DDR4, 3200, 3200),
            memory_device(8192, DDR4, 3200, 3200),
        ]);
        let memory = parse(&raw);
        assert_eq!(memory.kind, Some("DDR4"));
        assert_eq!(memory.modules, 2);
    }

    #[test]
    fn ddr5_type_is_recognised() {
        let raw = raw_table(&[memory_device(16384, 0x22, 4800, 4800)]);
        assert_eq!(parse(&raw).kind, Some("DDR5"));
    }

    #[test]
    fn unknown_type_is_none() {
        let raw = raw_table(&[memory_device(8192, 0x02, 3200, 3200)]);
        let memory = parse(&raw);
        assert_eq!(memory.kind, None);
        assert_eq!(memory.modules, 1);
    }

    #[test]
    fn empty_slots_do_not_count_as_modules() {
        let raw = raw_table(&[
            memory_device(8192, DDR4, 3200, 3200),
            memory_device(0, DDR4, 0, 0),
        ]);
        assert_eq!(parse(&raw).modules, 1);
    }
}
