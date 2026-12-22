//! Physical disk enumeration shared by the disk collectors.
//!
//! Disks are probed through `\\.\PhysicalDriveN` handles opened with zero desired
//! access, which Windows allows without administrator rights for device queries.

use std::collections::HashMap;
use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::IO::DeviceIoControl;
use windows::Win32::System::Ioctl::{
    IOCTL_STORAGE_QUERY_PROPERTY, PropertyStandardQuery, STORAGE_PROPERTY_QUERY,
    StorageDeviceProperty,
};
use windows::core::HSTRING;

/// How many `\\.\PhysicalDriveN` indexes are probed.
const MAX_DISKS: u32 = 32;

/// Room for the fixed descriptor plus its vendor, product, revision and serial strings.
const DESCRIPTOR_BUFFER: usize = 1024;

/// A physical disk as reported by the storage stack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhysicalDisk {
    /// The `N` of `\\.\PhysicalDriveN`.
    pub index: u32,
    /// Stable group id, unique among the listed disks, see [`identify`].
    pub id: String,
    /// Vendor and product, e.g. `Samsung SSD 990 PRO 2TB`, or `Disk N` if not reported.
    pub model: String,
}

/// What the device descriptor says about a disk. Unreported strings are empty.
#[derive(Debug, PartialEq, Eq)]
struct Descriptor {
    /// Vendor and product.
    model: String,
    serial: String,
}

/// An open `\\.\PhysicalDriveN` handle, closed on drop.
pub(crate) struct DiskHandle(HANDLE);

impl DiskHandle {
    /// The raw handle, for `DeviceIoControl` calls. Valid while `self` is alive.
    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for DiskHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it exactly once. A failure to close
        // leaves nothing to recover.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Opens physical drive `index` with zero desired access (no admin rights needed).
pub(crate) fn open(index: u32) -> windows::core::Result<DiskHandle> {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{index}"));
    // SAFETY: `path` is a valid null-terminated wide string that outlives the call.
    let handle = unsafe {
        CreateFileW(
            &path,
            0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            None,
            OPEN_EXISTING,
            FILE_FLAGS_AND_ATTRIBUTES(0),
            None,
        )?
    };
    Ok(DiskHandle(handle))
}

/// Lists the physical disks that answer a device descriptor query, in index order.
pub(crate) fn physical_disks() -> Vec<PhysicalDisk> {
    let found = (0..MAX_DISKS)
        .filter_map(|index| {
            let handle = open(index).ok()?;
            let descriptor = query_descriptor(&handle).ok()?;
            Some((index, parse_descriptor(&descriptor)?))
        })
        .collect();
    identify(found)
}

/// Gives each disk, found as `(index, descriptor)`, its group id and display name.
///
/// The id is `disk:` and the sanitized serial number, which survives re-enumeration and
/// re-ordering. It is `disk:<index>` when there is no usable serial, and for every disk
/// whose serial is not unique (some USB bridges report the same one for all their disks):
/// favouring one of them would let the id move to another disk.
fn identify(found: Vec<(u32, Descriptor)>) -> Vec<PhysicalDisk> {
    let slugs: Vec<_> = found.iter().map(|(_, disk)| slug(&disk.serial)).collect();
    let mut uses = HashMap::<&str, usize>::new();
    // A serial that reads like the index of a listed disk could clash with that disk's
    // fallback id, so the indexes count as taken.
    let indexes: Vec<_> = found.iter().map(|(index, _)| index.to_string()).collect();
    for taken in slugs.iter().chain(&indexes) {
        *uses.entry(taken).or_default() += 1;
    }
    found
        .into_iter()
        .zip(&slugs)
        .map(|((index, disk), slug)| PhysicalDisk {
            index,
            id: if slug.is_empty() || uses[slug.as_str()] > 1 {
                format!("disk:{index}")
            } else {
                format!("disk:{slug}")
            },
            model: if disk.model.is_empty() {
                format!("Disk {index}")
            } else {
                disk.model
            },
        })
        .collect()
}

/// The serial number reduced to the characters allowed in an id; empty if none are left.
fn slug(serial: &str) -> String {
    let mut slug = String::new();
    for c in serial.chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    slug.trim_matches('-').to_owned()
}

/// Runs `IOCTL_STORAGE_QUERY_PROPERTY` for the device descriptor.
fn query_descriptor(handle: &DiskHandle) -> windows::core::Result<Vec<u8>> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut buffer = vec![0u8; DESCRIPTOR_BUFFER];
    let mut returned = 0u32;
    // SAFETY: the input is a valid query of the size passed, and the output buffer
    // is `DESCRIPTOR_BUFFER` bytes; `returned` is a valid out-pointer.
    unsafe {
        DeviceIoControl(
            handle.raw(),
            IOCTL_STORAGE_QUERY_PROPERTY,
            Some(std::ptr::from_ref(&query).cast()),
            size_of::<STORAGE_PROPERTY_QUERY>() as u32,
            Some(buffer.as_mut_ptr().cast()),
            DESCRIPTOR_BUFFER as u32,
            Some(&mut returned),
            None,
        )?;
    }
    buffer.truncate((returned as usize).min(DESCRIPTOR_BUFFER));
    Ok(buffer)
}

/// Offsets of the string offset fields inside `STORAGE_DEVICE_DESCRIPTOR`.
const VENDOR_ID_OFFSET: usize = 12;
const PRODUCT_ID_OFFSET: usize = 16;
const SERIAL_NUMBER_OFFSET: usize = 24;
/// Size of the fixed part up to and including `BusType`.
const DESCRIPTOR_MIN_LEN: usize = 28;

/// Extracts the model and serial number from the bytes of a `STORAGE_DEVICE_DESCRIPTOR`.
/// Every offset is bounds-checked against the bytes the driver returned.
fn parse_descriptor(bytes: &[u8]) -> Option<Descriptor> {
    if bytes.len() < DESCRIPTOR_MIN_LEN {
        return None;
    }
    let field = |at: usize| -> String {
        let offset = u32::from_ne_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]]);
        c_string(bytes, offset as usize)
    };
    let vendor = field(VENDOR_ID_OFFSET);
    let product = field(PRODUCT_ID_OFFSET);
    let serial = field(SERIAL_NUMBER_OFFSET);

    let model = [vendor, product]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    Some(Descriptor { model, serial })
}

/// The trimmed NUL-terminated string at `offset`; empty for offset 0 (field absent)
/// or an offset outside the buffer.
fn c_string(bytes: &[u8], offset: usize) -> String {
    let Some(tail) = bytes.get(offset..).filter(|_| offset != 0) else {
        return String::new();
    };
    let end = tail.iter().position(|&b| b == 0).unwrap_or(tail.len());
    String::from_utf8_lossy(&tail[..end]).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::is_valid_group_id;

    /// The ids [`identify`] gives to disks with these indexes and serials.
    fn ids(disks: &[(u32, &str)]) -> Vec<String> {
        let found = disks
            .iter()
            .map(|&(index, serial)| (index, descriptor("ACME SSD", serial)))
            .collect();
        let disks = identify(found);
        for disk in &disks {
            assert!(is_valid_group_id(&disk.id), "{}", disk.id);
        }
        disks.into_iter().map(|disk| disk.id).collect()
    }

    fn descriptor(model: &str, serial: &str) -> Descriptor {
        Descriptor {
            model: model.to_owned(),
            serial: serial.to_owned(),
        }
    }

    #[test]
    fn disk_id_is_sanitized_serial_or_index() {
        assert_eq!(
            ids(&[
                (0, "  S4EWNX0R 123456_ "),
                (1, "WD-WX41A"),
                (2, "  "),
                (3, ""),
            ]),
            ["disk:s4ewnx0r-123456", "disk:wd-wx41a", "disk:2", "disk:3"]
        );
    }

    #[test]
    fn disks_sharing_a_serial_are_identified_by_index() {
        assert_eq!(
            ids(&[(0, "ABC"), (1, "X1"), (4, "ABC")]),
            ["disk:0", "disk:x1", "disk:4"]
        );
        // Different serials that sanitize to the same id clash just as well.
        assert_eq!(ids(&[(0, "ab_1"), (1, "AB-1")]), ["disk:0", "disk:1"]);
    }

    #[test]
    fn serial_never_takes_the_index_id_of_another_disk() {
        assert_eq!(
            ids(&[(0, ""), (1, "0"), (2, "1")]),
            ["disk:0", "disk:1", "disk:2"]
        );
        assert_eq!(ids(&[(0, "7")]), ["disk:7"]);
    }

    #[test]
    fn blank_model_falls_back_to_the_disk_number() {
        let disks = identify(vec![
            (0, descriptor("ACME SSD", "A")),
            (3, descriptor("", "B")),
        ]);
        let models: Vec<_> = disks.iter().map(|disk| disk.model.as_str()).collect();
        assert_eq!(models, ["ACME SSD", "Disk 3"]);
    }

    #[test]
    fn descriptor_strings_are_bounds_checked() {
        let mut bytes = vec![0u8; 64];
        bytes[VENDOR_ID_OFFSET..VENDOR_ID_OFFSET + 4].copy_from_slice(&40u32.to_ne_bytes());
        bytes[PRODUCT_ID_OFFSET..PRODUCT_ID_OFFSET + 4].copy_from_slice(&48u32.to_ne_bytes());
        // A serial offset past the end of the buffer is treated as absent.
        bytes[SERIAL_NUMBER_OFFSET..SERIAL_NUMBER_OFFSET + 4]
            .copy_from_slice(&9999u32.to_ne_bytes());
        bytes[40..44].copy_from_slice(b"ACME");
        bytes[48..53].copy_from_slice(b" SSD ");
        assert_eq!(parse_descriptor(&bytes), Some(descriptor("ACME SSD", "")));
        assert_eq!(parse_descriptor(&bytes[..10]), None);
    }
}
