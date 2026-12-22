//! An extensible hardware sensor catalog for lil-rusty-screen.
//!
//! # Model
//!
//! Readings are organised as **groups of sensors**. A [`Group`] is a hardware
//! component or logical source (a CPU, one GPU, a volume, a ping target) and holds an
//! ordered list of [`Sensor`]s. Ids are lowercase ASCII made of `[a-z0-9_.:-]`, with
//! `/` separating segments; a group id is a single segment ([`is_valid_group_id`]) so
//! the full address of a reading, `<group id>/<sensor id>`, is unambiguous.
//!
//! Every sensor has a [`Kind`] that fixes the unit of its numbers (%, °C, MHz, MT/s, W,
//! bytes, bytes/s, RPM, s, ms, count; see [`Kind::unit`]) and a [`Value`] that is a
//! number, text or a series of samples.
//!
//! The shape of the catalog is stable: a sensor that a device can never provide (no
//! fan, no power telemetry without the driver that reports it) is absent, and the
//! reason is usually given as a [`Diagnostic`]; a sensor the device does provide but
//! that has no value this sample stays present with `value: None`.
//!
//! # Collectors
//!
//! A source of readings implements [`Collector`]: [`discover`](Collector::discover)
//! finds the devices (and may be repeated to follow hot-plugging) and
//! [`collect`](Collector::collect) writes the current readings into an [`Output`].
//! Failures to discover are reported as a [`CollectorError`] and never stop other
//! collectors. [`collectors::fake::Fake`] is a hardware-free implementation covering
//! every kind.
//!
//! A group has one *primary* collector, the one that publishes it with
//! [`Output::group`]. A *secondary* collector can add sensors to it with
//! [`Output::extend`] (for example disk health next to disk throughput): the runtime
//! appends them to the group with the same id and kind. Nothing is added if the primary
//! does not publish that group, and the primary wins on a sensor id clash.
//!
//! # Runtime
//!
//! [`Sensors::start`] takes a list of collectors, runs each on its own thread at its
//! own interval, and serves the latest merged catalog through [`Sensors::snapshot`] as
//! a [`Snapshot`]. Problems (a collector that cannot discover its hardware, a missing
//! optional driver) surface as [`Diagnostic`]s in the snapshot. [`default_collectors`]
//! builds the standard set from [`Options`].
//!
//! The collectors that read hardware live in `collectors::windows`, which exists only on
//! Windows; the model, the collector trait and the runtime are platform-independent.
//!
//! # Dependency rule
//!
//! Third-party types stay inside the collector that uses them: nothing in this crate's
//! public API exposes types from `windows` or `nvml-wrapper`. System
//! components that are loaded at run time (drivers, DLLs) and may be absent are never
//! hard errors; their absence becomes a diagnostic.
//!
//! The design is described in `docs/superpowers/specs/2026-12-03-sensor-system-design.md`.
//!
//! # Features
//!
//! - `serde`: derives `serde::Serialize` for the data model.

#![warn(missing_docs)]

pub mod collectors;

mod collector;
mod model;
mod runtime;

pub use collector::*;
pub use model::*;
pub use runtime::{Diagnostic, Sensors, Snapshot};

/// Settings for [`default_collectors`].
///
/// Each option enables or tunes one collector; the defaults give the standard set.
///
/// Non-exhaustive so options can be added without breaking callers: start from
/// [`Options::default`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Options {
    /// Reads the GPU power draw in watts through NVIDIA's NVML. Off by default: loading
    /// NVML costs about 20 MB of memory (the Windows data has the power only as a
    /// percentage of the limit). Has no effect without an NVIDIA GPU.
    pub gpu_power_watts: bool,
    /// Host name or IP address to measure latency to; adds the `ping` collector when set.
    pub ping_target: Option<String>,
}

/// Builds the standard set of collectors for this machine, ready for
/// [`Sensors::start`].
///
/// The list is empty on systems other than Windows.
#[must_use]
#[cfg_attr(not(windows), allow(unused_mut, unused_variables))]
pub fn default_collectors(options: &Options) -> Vec<Box<dyn Collector>> {
    let mut list: Vec<Box<dyn Collector>> = Vec::new();
    #[cfg(windows)]
    {
        use collectors::windows::*;

        list.extend([
            Box::new(cpu::CpuCollector::new()) as Box<dyn Collector>,
            Box::new(memory::MemoryCollector::new()),
            Box::new(gpu::GpuCollector::new().with_power_watts(options.gpu_power_watts)),
            Box::new(disk_io::DiskIoCollector::new()),
            Box::new(disk_health::DiskHealthCollector::new()),
            Box::new(volume::VolumeCollector::new()),
            Box::new(network::NetworkCollector::new()),
            Box::new(wifi::WifiCollector::new()),
            Box::new(system::SystemCollector::new()),
            Box::new(processes::ProcessesCollector::new()),
        ]);
        if let Some(target) = &options.ping_target {
            list.push(Box::new(ping::PingCollector::new(target.clone())));
        }
    }
    list
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn default_collectors_adds_ping_only_with_a_target() {
        let names = |options: &Options| -> Vec<&'static str> {
            default_collectors(options)
                .iter()
                .map(|c| c.name())
                .collect()
        };
        assert!(!names(&Options::default()).contains(&"ping"));
        let options = Options {
            ping_target: Some("127.0.0.1".into()),
            ..Options::default()
        };
        assert_eq!(names(&options).last(), Some(&"ping"));
    }
}
