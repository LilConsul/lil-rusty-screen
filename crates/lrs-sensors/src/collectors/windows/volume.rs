//! The `volume` collector: per mounted fixed or removable drive, its label, file
//! system and space usage.

use std::time::Duration;

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::core::HSTRING;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

/// `GetDriveTypeW` result for removable media (USB sticks, card readers).
const DRIVE_REMOVABLE: u32 = 2;
/// `GetDriveTypeW` result for fixed disks.
const DRIVE_FIXED: u32 = 3;

/// Capacity of the label and file system name buffers, in UTF-16 units
/// (`MAX_PATH + 1`, above what either name can reach).
const NAME_BUFFER: usize = 261;

/// Reads space usage of the mounted drives.
///
/// Publishes one group per fixed or removable drive letter (`vol:<letter>`) that
/// is ready, with its label, file system, used, free and total space and usage.
/// Drives are enumerated on every [`collect`](Collector::collect), so a plugged
/// drive appears, and an unplugged one disappears, without a rediscovery.
///
/// [`new`](Self::new) does no I/O.
#[derive(Debug, Default)]
pub struct VolumeCollector;

impl VolumeCollector {
    /// Creates the collector.
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

/// A ready drive and its numbers.
struct Volume {
    letter: char,
    label: String,
    file_system: String,
    total: u64,
    /// Free space available to the caller (honours quotas).
    free: u64,
}

/// The drive letters set in a `GetLogicalDrives` bitmask (bit 0 is `A:`).
fn letters(mask: u32) -> impl Iterator<Item = char> {
    ('a'..='z')
        .enumerate()
        .filter(move |(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| letter)
}

/// Decodes a NUL-terminated UTF-16 buffer.
fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Reads one drive; `None` when it is not a fixed or removable drive or is not ready.
fn read_volume(letter: char) -> Option<Volume> {
    let root = HSTRING::from(format!("{}:\\", letter.to_ascii_uppercase()));
    // SAFETY: `root` is a valid NUL-terminated wide string that outlives the call.
    let drive_type = unsafe { GetDriveTypeW(&root) };
    if drive_type != DRIVE_FIXED && drive_type != DRIVE_REMOVABLE {
        return None;
    }

    let (mut free, mut total) = (0_u64, 0_u64);
    // SAFETY: `root` is a valid wide string and both out pointers refer to live
    // `u64`s for the duration of the call.
    unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.ok()?;

    let mut label = [0_u16; NAME_BUFFER];
    let mut file_system = [0_u16; NAME_BUFFER];
    // SAFETY: `root` is a valid wide string; the buffers are live and the API
    // writes at most their lengths. A failure only leaves them empty.
    let named = unsafe {
        GetVolumeInformationW(
            &root,
            Some(&mut label),
            None,
            None,
            None,
            Some(&mut file_system),
        )
    }
    .is_ok();

    Some(Volume {
        letter,
        label: if named {
            from_wide(&label)
        } else {
            String::new()
        },
        file_system: if named {
            from_wide(&file_system)
        } else {
            String::new()
        },
        total,
        free,
    })
}

/// The display name: `"Data (D:)"`, or `"Local disk (C:)"` without a label.
fn volume_name(label: &str, letter: char) -> String {
    let label = if label.is_empty() {
        "Local disk"
    } else {
        label
    };
    format!("{label} ({}:)", letter.to_ascii_uppercase())
}

/// Used share of the total, in percent; `None` for an empty volume.
fn usage(used: u64, total: u64) -> Option<f64> {
    (total > 0).then(|| used as f64 / total as f64 * 100.0)
}

impl Collector for VolumeCollector {
    fn name(&self) -> &'static str {
        "volume"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(10)
    }

    /// Never rediscovers: `collect` enumerates the drives itself.
    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        // Querying a removable drive without a medium can make Windows show a modal
        // "insert a disk" dialog, which would also block this thread. With this mode the
        // query just fails. `discover` runs before any query and on the same thread, and
        // the mode is per thread, so the rest of the program is not affected.
        // SAFETY: the call only changes a flag of the current thread; no old mode is asked for.
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) }
            .map_err(|err| CollectorError::with_source("cannot turn off error dialogs", err))
    }

    fn collect(&mut self, out: &mut Output) {
        // SAFETY: `GetLogicalDrives` takes no arguments and has no preconditions.
        let mask = unsafe { GetLogicalDrives() };
        for volume in letters(mask).filter_map(read_volume) {
            let used = volume.total.saturating_sub(volume.free);
            let group = out.group(
                format!("vol:{}", volume.letter),
                GroupKind::Volume,
                volume_name(&volume.label, volume.letter),
            );
            group.text("label", "Label", Some(volume.label.clone()));
            group.text("fs", "File system", Some(volume.file_system.clone()));
            group.number("used", "Used", Kind::Data, Some(used as f64));
            group.number("free", "Free", Kind::Data, Some(volume.free as f64));
            group.number("total", "Total", Kind::Data, Some(volume.total as f64));
            group.number("usage", "Usage", Kind::Ratio, usage(used, volume.total));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{is_valid_group_id, is_valid_id};

    #[test]
    fn usage_ratio() {
        assert_eq!(usage(25, 100), Some(25.0));
        assert_eq!(usage(0, 0), None);
    }

    #[test]
    fn volume_name_uses_label_or_fallback() {
        assert_eq!(volume_name("Data", 'D'), "Data (D:)");
        assert_eq!(volume_name("", 'C'), "Local disk (C:)");
    }

    #[test]
    fn schedule_is_ten_seconds_without_rediscovery() {
        let collector = VolumeCollector::new();
        assert_eq!(collector.interval(), Duration::from_secs(10));
        assert_eq!(collector.discover_interval(), None);
    }

    #[test]
    fn letters_follow_the_bitmask() {
        assert_eq!(letters(0b101).collect::<Vec<_>>(), ['a', 'c']);
        assert_eq!(letters(0).count(), 0);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = VolumeCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for _ in 0..2 {
            let mut out = Output::default();
            collector.collect(&mut out);
            assert!(
                out.groups().iter().any(|group| group.id == "vol:c"),
                "no vol:c group"
            );
            for group in out.groups() {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
        }
    }
}
