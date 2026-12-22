//! The `system` collector: host identity, uptime, kernel object counts and battery.

use std::mem::size_of;
use std::time::Duration;

use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{
    ComputerNamePhysicalDnsHostname, GetComputerNameExW, GetTickCount64,
};
use windows::core::{PWSTR, w};

use crate::collector::{Collector, CollectorError, Output};
use crate::collectors::windows::registry;
use crate::model::{GroupKind, Kind};

/// `BatteryFlag` value: the machine has no system battery.
const BATTERY_FLAG_NO_BATTERY: u8 = 128;
/// `BatteryFlag` bit: the battery is charging.
const BATTERY_FLAG_CHARGING: u8 = 8;
/// Marker for "status unknown" in the one-byte power status fields.
const UNKNOWN_U8: u8 = 255;
/// The first Windows 11 build.
const FIRST_WINDOWS_11_BUILD: u32 = 22_000;

/// Reads host identity, uptime, process/thread/handle counts and, on machines that
/// have one, the battery.
///
/// Publishes one group, `system`, named after the computer. The host name and the OS
/// version cannot change while Windows runs, so they are read once in `discover` and
/// `discover_interval` is `None`; the battery sensors appear only while a battery is
/// reported.
#[derive(Debug, Default)]
pub struct SystemCollector {
    hostname: Option<String>,
    os: Option<String>,
}

impl SystemCollector {
    /// Creates the collector; it does no I/O.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Whether a `BatteryFlag` value means a battery is present.
fn has_battery(flag: u8) -> bool {
    flag != BATTERY_FLAG_NO_BATTERY && flag != UNKNOWN_U8
}

/// Describes the power source from `ACLineStatus` and `BatteryFlag`.
fn battery_state(ac_line: u8, flag: u8) -> &'static str {
    if flag & BATTERY_FLAG_CHARGING != 0 {
        "charging"
    } else if ac_line == 1 {
        "plugged in"
    } else if ac_line == 0 {
        "on battery"
    } else {
        "unknown"
    }
}

/// The DNS host name of this computer.
fn read_hostname() -> Option<String> {
    // A DNS label is at most 63 characters, so this always fits.
    let mut buffer = [0u16; 256];
    let mut len = buffer.len() as u32;
    // SAFETY: `buffer` is writable for `len` UTF-16 units and `len` is a valid in/out
    // pointer.
    unsafe {
        GetComputerNameExW(
            ComputerNamePhysicalDnsHostname,
            Some(PWSTR(buffer.as_mut_ptr())),
            &mut len,
        )
    }
    .ok()?;
    // On success `len` excludes the terminating null.
    let name = String::from_utf16_lossy(buffer.get(..len as usize)?);
    (!name.is_empty()).then_some(name)
}

/// The Windows edition, version and build, from the registry.
fn read_os() -> Option<String> {
    let read =
        |value| registry::read_string(w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), value);
    describe_os(
        read(w!("ProductName")).as_deref(),
        read(w!("DisplayVersion")).as_deref(),
        read(w!("CurrentBuildNumber")).as_deref(),
    )
}

/// Formats `"<product> <version> (build <build>)"`, leaving out what is missing; `None`
/// when everything is.
fn describe_os(
    product: Option<&str>,
    version: Option<&str>,
    build: Option<&str>,
) -> Option<String> {
    let windows_11 = build
        .and_then(|b| b.parse::<u32>().ok())
        .is_some_and(|b| b >= FIRST_WINDOWS_11_BUILD);
    // Microsoft never updated `ProductName` for Windows 11.
    let product = product.map(|name| {
        if windows_11 {
            name.replacen("Windows 10", "Windows 11", 1)
        } else {
            name.to_owned()
        }
    });
    let parts: Vec<String> = [
        product,
        version.map(str::to_owned),
        build.map(|b| format!("(build {b})")),
    ]
    .into_iter()
    .flatten()
    .collect();
    (!parts.is_empty()).then(|| parts.join(" "))
}

impl Collector for SystemCollector {
    fn name(&self) -> &'static str {
        "system"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        self.hostname = read_hostname();
        self.os = read_os();
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let mut info = PERFORMANCE_INFORMATION::default();
        // SAFETY: `info` is a valid out-pointer and the size passed is its size.
        let counts =
            unsafe { GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32) };
        if let Err(err) = &counts {
            out.note(format!("process counts unavailable: {err}"));
        }
        let count = |value: u32| counts.is_ok().then_some(f64::from(value));

        let mut power = SYSTEM_POWER_STATUS::default();
        // SAFETY: `power` is a valid out-pointer to a SYSTEM_POWER_STATUS.
        let power = match unsafe { GetSystemPowerStatus(&mut power) } {
            Ok(()) => Some(power),
            Err(err) => {
                out.note(format!("battery status unavailable: {err}"));
                None
            }
        };

        // SAFETY: no preconditions.
        let uptime_ms = unsafe { GetTickCount64() };

        let group = out.group(
            "system",
            GroupKind::System,
            self.hostname.as_deref().unwrap_or("System"),
        );
        group.text("hostname", "Host name", self.hostname.clone());
        group.text("os", "Operating system", self.os.clone());
        group.number(
            "uptime",
            "Uptime",
            Kind::Duration,
            Some((uptime_ms / 1000) as f64),
        );
        group.number(
            "processes",
            "Processes",
            Kind::Count,
            count(info.ProcessCount),
        );
        group.number("threads", "Threads", Kind::Count, count(info.ThreadCount));
        group.number("handles", "Handles", Kind::Count, count(info.HandleCount));

        if let Some(power) = power.filter(|p| has_battery(p.BatteryFlag)) {
            let charge = (power.BatteryLifePercent != UNKNOWN_U8)
                .then(|| f64::from(power.BatteryLifePercent));
            group.number("battery/charge", "Battery charge", Kind::Ratio, charge);
            group.text(
                "battery/state",
                "Battery state",
                Some(battery_state(power.ACLineStatus, power.BatteryFlag).to_owned()),
            );
            let remaining =
                (power.BatteryLifeTime != u32::MAX).then(|| f64::from(power.BatteryLifeTime));
            group.number(
                "battery/remaining",
                "Battery time remaining",
                Kind::Duration,
                remaining,
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::{Collector, Output};
    use crate::model::{Value, is_valid_group_id, is_valid_id};

    #[test]
    fn windows_11_is_named_by_its_build() {
        // The registry still says "Windows 10" on Windows 11.
        assert_eq!(
            describe_os(Some("Windows 10 Pro"), Some("25H2"), Some("26200")).as_deref(),
            Some("Windows 11 Pro 25H2 (build 26200)")
        );
        assert_eq!(
            describe_os(Some("Windows 10 Pro"), None, Some("22000")).as_deref(),
            Some("Windows 11 Pro (build 22000)")
        );
    }

    #[test]
    fn windows_10_keeps_its_name() {
        assert_eq!(
            describe_os(Some("Windows 10 Home"), Some("22H2"), Some("19045")).as_deref(),
            Some("Windows 10 Home 22H2 (build 19045)")
        );
    }

    #[test]
    fn missing_os_parts_are_left_out() {
        assert_eq!(
            describe_os(Some("Windows 10 Pro"), None, Some("19045")).as_deref(),
            Some("Windows 10 Pro (build 19045)")
        );
        assert_eq!(
            describe_os(Some("Windows 10 Pro"), Some("22H2"), None).as_deref(),
            Some("Windows 10 Pro 22H2")
        );
        assert_eq!(
            describe_os(None, None, Some("26200")).as_deref(),
            Some("(build 26200)")
        );
        assert_eq!(describe_os(None, None, None), None);
    }

    #[test]
    fn battery_state_cases() {
        assert_eq!(battery_state(1, 8), "charging");
        assert_eq!(battery_state(1, 1), "plugged in");
        assert_eq!(battery_state(0, 2), "on battery");
        assert_eq!(battery_state(255, 0), "unknown");
    }

    #[test]
    fn has_battery_cases() {
        assert!(!has_battery(128));
        assert!(!has_battery(255));
        assert!(has_battery(0));
        assert!(has_battery(1));
        assert!(has_battery(8));
    }

    #[test]
    fn schedule() {
        let collector = SystemCollector::new();
        assert_eq!(collector.name(), "system");
        assert_eq!(collector.interval(), Duration::from_secs(5));
        assert_eq!(collector.discover_interval(), None);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = SystemCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for _ in 0..2 {
            let mut out = Output::default();
            collector.collect(&mut out);
            for group in out.groups() {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
            let value = |id: &str| out.groups()[0].sensor(id).and_then(|s| s.value.clone());
            assert!(matches!(value("uptime"), Some(Value::Number(_))));
            for id in ["hostname", "os"] {
                assert!(matches!(value(id), Some(Value::Text(_))), "{id}");
            }
        }
    }
}
