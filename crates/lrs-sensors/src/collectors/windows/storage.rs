//! Disks are probed through `\\.\PhysicalDriveN` handles with zero desired access,
//! which Windows allows without administrator rights for device queries.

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

const MAX_DISKS: u32 = 32;

const DESCRIPTOR_BUFFER: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct PhysicalDisk {
    pub index: u32,
    pub id: String,
    pub model: String,
    /// A card or a stick, by what the device says about its medium.
    pub removable: bool,
}

#[derive(Debug, PartialEq, Eq)]
struct Descriptor {
    model: String,
    serial: String,
    removable: bool,
}

pub(crate) struct DiskHandle(HANDLE);

impl DiskHandle {
    pub(crate) fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for DiskHandle {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it once.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

pub(crate) fn open(index: u32) -> windows::core::Result<DiskHandle> {
    let path = HSTRING::from(format!(r"\\.\PhysicalDrive{index}"));
    // SAFETY: `path` is a null-terminated wide string that outlives the call.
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

/// Ids are `disk:<serial>`, stable across re-ordering. Without a usable serial, or if it is
/// not unique (some USB bridges report one for all their disks), `disk:<index>`; picking
/// one of the duplicates could let the id move to another disk.
fn identify(found: Vec<(u32, Descriptor)>) -> Vec<PhysicalDisk> {
    let slugs: Vec<_> = found.iter().map(|(_, disk)| slug(&disk.serial)).collect();
    let mut uses = HashMap::<&str, usize>::new();
    // A serial that reads like a listed index could clash with that disk's fallback id.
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
            removable: disk.removable,
            model: if disk.model.is_empty() {
                format!("Disk {index}")
            } else {
                disk.model
            },
        })
        .collect()
}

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

fn query_descriptor(handle: &DiskHandle) -> windows::core::Result<Vec<u8>> {
    let query = STORAGE_PROPERTY_QUERY {
        PropertyId: StorageDeviceProperty,
        QueryType: PropertyStandardQuery,
        ..Default::default()
    };
    let mut buffer = vec![0u8; DESCRIPTOR_BUFFER];
    let mut returned = 0u32;
    // SAFETY: the sizes match the buffers; `returned` is a valid out-pointer.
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

/// Offsets in `STORAGE_DEVICE_DESCRIPTOR`.
const REMOVABLE_MEDIA_OFFSET: usize = 10;
const VENDOR_ID_OFFSET: usize = 12;
const PRODUCT_ID_OFFSET: usize = 16;
const SERIAL_NUMBER_OFFSET: usize = 24;
/// The fixed part up to and including `BusType`.
const DESCRIPTOR_MIN_LEN: usize = 28;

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
    Some(Descriptor {
        model,
        serial,
        removable: bytes[REMOVABLE_MEDIA_OFFSET] != 0,
    })
}

/// Offset 0 means the field is absent.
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
            removable: false,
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
        bytes[SERIAL_NUMBER_OFFSET..SERIAL_NUMBER_OFFSET + 4]
            .copy_from_slice(&9999u32.to_ne_bytes());
        bytes[40..44].copy_from_slice(b"ACME");
        bytes[48..53].copy_from_slice(b" SSD ");
        assert_eq!(parse_descriptor(&bytes), Some(descriptor("ACME SSD", "")));
        assert_eq!(parse_descriptor(&bytes[..10]), None);
        bytes[REMOVABLE_MEDIA_OFFSET] = 1;
        assert!(parse_descriptor(&bytes).unwrap().removable);
    }
}
