use std::mem::offset_of;

use windows::Win32::Foundation::ERROR_INSUFFICIENT_BUFFER;
use windows::Win32::System::SystemInformation::{
    GROUP_AFFINITY, GetLogicalProcessorInformationEx, LOGICAL_PROCESSOR_RELATIONSHIP,
    PROCESSOR_RELATIONSHIP, RelationProcessorCore, SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX,
};

/// On hybrid CPUs this covers both P and E cores.
pub(super) fn physical_cores() -> windows::core::Result<Vec<GROUP_AFFINITY>> {
    let mut length = 0u32;
    // SAFETY: a null buffer with zero length only asks for the size.
    match unsafe { GetLogicalProcessorInformationEx(RelationProcessorCore, None, &mut length) } {
        Err(err) if err.code() == ERROR_INSUFFICIENT_BUFFER.to_hresult() => {}
        Err(err) => return Err(err),
        Ok(()) => return Ok(Vec::new()),
    }

    // `u64` elements keep the records 8-byte aligned.
    let mut buffer = vec![0u64; (length as usize).div_ceil(8)];
    // SAFETY: the buffer is at least `length` bytes and aligned.
    unsafe {
        GetLogicalProcessorInformationEx(
            RelationProcessorCore,
            Some(
                buffer
                    .as_mut_ptr()
                    .cast::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>(),
            ),
            &mut length,
        )?;
    }

    // SAFETY: the allocation holds at least `length` initialized bytes.
    let bytes =
        unsafe { std::slice::from_raw_parts(buffer.as_ptr().cast::<u8>(), length as usize) };
    Ok(parse_core_records(bytes))
}

type Record = SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX;

/// Records are shorter than `size_of::<Record>()` (the union is sized by its largest
/// variant), so fields are copied out after bounds checks and no `&Record` is formed.
fn parse_core_records(bytes: &[u8]) -> Vec<GROUP_AFFINITY> {
    const RELATIONSHIP: usize = offset_of!(Record, Relationship);
    const SIZE: usize = offset_of!(Record, Size);
    // Union variants start at the union's own offset.
    const GROUP_MASK: usize =
        offset_of!(Record, Anonymous) + offset_of!(PROCESSOR_RELATIONSHIP, GroupMask);

    let mut cores = Vec::new();
    let mut offset = 0usize;
    while offset < bytes.len() {
        let Some(size) = read_field::<u32>(bytes, offset + SIZE).filter(|&size| size != 0) else {
            break;
        };
        let Some(record) = offset
            .checked_add(size as usize)
            .and_then(|end| bytes.get(offset..end))
        else {
            break;
        };
        let relationship = read_field::<LOGICAL_PROCESSOR_RELATIONSHIP>(record, RELATIONSHIP);
        if relationship == Some(RelationProcessorCore)
            // A core belongs to exactly one group, so `GroupMask[0]` is the mask.
            && let Some(mask) = read_field::<GROUP_AFFINITY>(record, GROUP_MASK)
        {
            // Rebuilt rather than copied, so the reserved fields are zero.
            cores.push(GROUP_AFFINITY {
                Mask: mask.Mask,
                Group: mask.Group,
                ..Default::default()
            });
        }
        offset += size as usize;
    }
    cores
}

fn read_field<T: PlainData>(bytes: &[u8], offset: usize) -> Option<T> {
    let field = bytes.get(offset..offset.checked_add(size_of::<T>())?)?;
    // SAFETY: in-bounds initialized bytes, an unaligned read, and any pattern is a valid `T`.
    Some(unsafe { field.as_ptr().cast::<T>().read_unaligned() })
}

/// # Safety
///
/// No padding, no invalid bit patterns and no drop glue.
unsafe trait PlainData: Copy {}
// SAFETY: a `u32` is valid for every bit pattern.
unsafe impl PlainData for u32 {}
// SAFETY: a transparent `i32` newtype; unknown relationships are skipped by the caller.
unsafe impl PlainData for LOGICAL_PROCESSOR_RELATIONSHIP {}
// SAFETY: `repr(C)` integers without padding.
unsafe impl PlainData for GROUP_AFFINITY {}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_core_has_a_logical_processor() {
        let cores = physical_cores().expect("core enumeration works on every Windows");
        assert!(!cores.is_empty());
        assert!(cores.iter().all(|core| core.Mask != 0));
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        assert!(cores.len() <= threads);
    }

    /// A record as Windows lays it out: 48 bytes, far shorter than the Rust struct.
    fn core_record(group: u16, mask: usize) -> Vec<u8> {
        let mut record = vec![0u8; 48];
        record[0..4].copy_from_slice(&RelationProcessorCore.0.to_ne_bytes());
        record[4..8].copy_from_slice(&48u32.to_ne_bytes());
        record[30..32].copy_from_slice(&1u16.to_ne_bytes()); // GroupCount
        record[32..40].copy_from_slice(&mask.to_ne_bytes());
        record[40..42].copy_from_slice(&group.to_ne_bytes());
        record[42..48].fill(0xFF); // reserved bytes must not leak into the result
        record
    }

    #[test]
    fn exactly_sized_records_are_parsed_in_bounds() {
        assert!(size_of::<SYSTEM_LOGICAL_PROCESSOR_INFORMATION_EX>() > 48);
        let bytes = [core_record(0, 0b11), core_record(1, 0b100)].concat();
        let cores = parse_core_records(&bytes);
        let expected = [(0, 0b11), (1, 0b100)].map(|(group, mask)| GROUP_AFFINITY {
            Mask: mask,
            Group: group,
            ..Default::default()
        });
        assert_eq!(cores, expected);
    }

    #[test]
    fn truncated_or_empty_records_stop_the_walk() {
        let mut bytes = core_record(0, 1);
        bytes.extend_from_slice(&core_record(0, 2)[..40]);
        assert_eq!(parse_core_records(&bytes).len(), 1);
        let mut zero_size = core_record(0, 1);
        zero_size[4..8].fill(0);
        assert!(parse_core_records(&zero_size).is_empty());
    }
}
