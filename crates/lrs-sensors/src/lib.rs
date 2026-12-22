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
//! # Runtime
//!
//! [`Sensors::start`] takes a list of collectors, runs each on its own thread at its
//! own interval, and serves the latest merged catalog through [`Sensors::snapshot`] as
//! a [`Snapshot`]. Problems (a collector that cannot discover its hardware, a missing
//! optional driver) surface as [`Diagnostic`]s in the snapshot. [`default_collectors`]
//! builds the standard set from [`Options`].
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
mod pdh;
mod runtime;

pub use collector::*;
pub use model::*;
pub use runtime::{Diagnostic, Sensors, Snapshot};

/// Settings for [`default_collectors`].
///
/// Options such as the ping target will be added as the matching collectors arrive.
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
}

/// Builds the standard set of collectors for this machine, ready for
/// [`Sensors::start`].
#[must_use]
pub fn default_collectors(options: &Options) -> Vec<Box<dyn Collector>> {
    vec![
        Box::new(collectors::cpu::CpuCollector::new()),
        Box::new(collectors::memory::MemoryCollector::new()),
        Box::new(collectors::gpu::GpuCollector::new().with_power_watts(options.gpu_power_watts)),
    ]
}
