use std::time::Duration;

use windows::Win32::Storage::FileSystem::{
    GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
};
use windows::Win32::System::Diagnostics::Debug::{SEM_FAILCRITICALERRORS, SetThreadErrorMode};
use windows::core::HSTRING;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

const DRIVE_REMOVABLE: u32 = 2;
const DRIVE_FIXED: u32 = 3;

const NAME_BUFFER: usize = 261;

/// Drives are listed on every `collect`, so hot-plugging needs no rediscovery.
#[derive(Debug, Default)]
pub struct VolumeCollector;

impl VolumeCollector {
    #[must_use]
    pub fn new() -> Self {
        Self
    }
}

struct Volume {
    letter: char,
    label: String,
    file_system: String,
    total: u64,
    /// Free space available to the caller (honours quotas).
    free: u64,
}

fn letters(mask: u32) -> impl Iterator<Item = char> {
    ('a'..='z')
        .enumerate()
        .filter(move |(bit, _)| mask & (1 << bit) != 0)
        .map(|(_, letter)| letter)
}

fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

fn read_volume(letter: char) -> Option<Volume> {
    let root = HSTRING::from(format!("{}:\\", letter.to_ascii_uppercase()));
    // SAFETY: `root` is a NUL-terminated wide string that outlives the call.
    let drive_type = unsafe { GetDriveTypeW(&root) };
    if drive_type != DRIVE_FIXED && drive_type != DRIVE_REMOVABLE {
        return None;
    }

    let (mut free, mut total) = (0_u64, 0_u64);
    // SAFETY: `root` is a valid wide string and both out-pointers are live `u64`s.
    unsafe { GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None) }.ok()?;

    let mut label = [0_u16; NAME_BUFFER];
    let mut file_system = [0_u16; NAME_BUFFER];
    // SAFETY: `root` is valid and the API writes at most the buffers' lengths.
    // A failure only leaves them empty.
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

fn volume_name(label: &str, letter: char) -> String {
    let label = if label.is_empty() {
        "Local disk"
    } else {
        label
    };
    format!("{label} ({}:)", letter.to_ascii_uppercase())
}

fn usage(used: u64, total: u64) -> Option<f64> {
    (total > 0).then_some(used as f64 / total as f64 * 100.0)
}

impl Collector for VolumeCollector {
    fn may_provide(&self, id: &str) -> bool {
        id.starts_with("vol:")
    }

    fn name(&self) -> &'static str {
        "volume"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(10)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        // Without this, querying an empty removable drive can pop a modal "insert a disk"
        // dialog that blocks the thread. The mode is per thread, and `collect` runs on this one.
        // SAFETY: only changes a flag of the current thread.
        unsafe { SetThreadErrorMode(SEM_FAILCRITICALERRORS, None) }
            .map_err(|err| CollectorError::with_source("cannot turn off error dialogs", err))
    }

    fn collect(&mut self, out: &mut Output) {
        // SAFETY: no preconditions.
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
