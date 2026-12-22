//! A synthetic collector that exercises every [`Kind`] without touching hardware.

use std::time::Duration;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

/// Number of bands in the fake spectrum.
const BANDS: usize = 32;

/// Radians the waveforms advance per `collect` call.
const STEP: f64 = 0.3;

/// Publishes smoothly varying fake readings, for developing and testing consumers
/// of the catalog on machines (or CI runners) without the real hardware.
///
/// Covers every [`Kind`], two GPU groups (to exercise multi-instance handling), a
/// 32-band spectrum and a sensor that never has a value.
#[derive(Debug, Default)]
pub struct Fake {
    /// Number of completed `collect` calls; drives every waveform.
    tick: u64,
}

impl Fake {
    /// Creates the collector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// A smooth wave in `0.0..=1.0`; `phase` decorrelates the sensors from each other.
fn wave(t: f64, phase: f64) -> f64 {
    0.5 + 0.5 * (t + phase).sin()
}

/// Maps a wave onto `min..=max`.
fn scaled(t: f64, phase: f64, min: f64, max: f64) -> f64 {
    min + (max - min) * wave(t, phase)
}

impl Collector for Fake {
    fn name(&self) -> &'static str {
        "fake"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        self.tick += 1;
        // Precision loss is irrelevant: the tick only feeds a periodic function.
        let t = self.tick as f64 * STEP;

        let cpu = out.group("fake-cpu", GroupKind::Cpu, "Fake CPU");
        cpu.number("load", "Load", Kind::Load, Some(scaled(t, 0.0, 0.0, 100.0)));
        cpu.number(
            "temp",
            "Temperature",
            Kind::Temperature,
            Some(scaled(t, 1.0, 35.0, 85.0)),
        );
        cpu.number(
            "clock",
            "Clock",
            Kind::Clock,
            Some(scaled(t, 2.0, 800.0, 4800.0)),
        );
        cpu.number(
            "power",
            "Power",
            Kind::Power,
            Some(scaled(t, 3.0, 8.0, 95.0)),
        );
        cpu.number(
            "ram-speed",
            "Memory speed",
            Kind::TransferRate,
            Some(6000.0),
        );
        cpu.number("threads", "Threads", Kind::Count, Some(16.0));
        cpu.number("uptime", "Uptime", Kind::Duration, Some(self.tick as f64));

        for (index, phase) in [(0_u32, 0.5), (1, 2.5)] {
            let id = format!("fake-gpu{index}");
            let name = format!("Fake GPU {index}");
            let gpu = out.group(id, GroupKind::Gpu, name);
            gpu.number(
                "load",
                "Load",
                Kind::Load,
                Some(scaled(t, phase, 0.0, 100.0)),
            );
            gpu.number(
                "temp",
                "Temperature",
                Kind::Temperature,
                Some(scaled(t, phase + 1.0, 30.0, 90.0)),
            );
            gpu.number(
                "vram-used",
                "VRAM used",
                Kind::Data,
                Some(scaled(t, phase + 2.0, 5e8, 8e9)),
            );
            gpu.number(
                "fan",
                "Fan",
                Kind::Fan,
                Some(scaled(t, phase + 3.0, 0.0, 3200.0)),
            );
            gpu.number(
                "pcie",
                "PCIe traffic",
                Kind::Throughput,
                Some(scaled(t, phase + 4.0, 0.0, 1.5e9)),
            );
            // The second GPU has no hotspot probe: a permanently unavailable reading.
            let hotspot = (index == 0).then(|| scaled(t, phase + 5.0, 40.0, 100.0));
            gpu.number("hotspot", "Hotspot", Kind::Temperature, hotspot);
        }

        let audio = out.group("fake-audio", GroupKind::Audio, "Fake audio");
        audio.number(
            "volume",
            "Volume",
            Kind::Ratio,
            Some(scaled(t, 0.0, 20.0, 80.0)),
        );
        audio.number(
            "latency",
            "Latency",
            Kind::Latency,
            Some(scaled(t, 1.5, 5.0, 40.0)),
        );
        audio.text("device", "Device", Some("Fake speakers".to_owned()));
        let bands = (0..BANDS)
            .map(|band| wave(t * 2.0, band as f64 * 0.4) as f32)
            .collect();
        audio.series("spectrum", "Spectrum", Kind::Spectrum, Some(bands));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ALL_KINDS, Kind, Value};

    fn collect_once(fake: &mut Fake) -> Output {
        let mut out = Output::default();
        fake.collect(&mut out);
        out
    }

    fn ready() -> Fake {
        let mut fake = Fake::new();
        fake.discover().expect("fake discovery never fails");
        fake
    }

    #[test]
    fn fake_covers_every_kind() {
        let mut fake = ready();
        let mut seen = Vec::new();
        for _ in 0..3 {
            let out = collect_once(&mut fake);
            seen.extend(
                out.groups()
                    .iter()
                    .flat_map(|g| g.sensors.iter().map(|s| s.kind)),
            );
        }
        for kind in ALL_KINDS {
            assert!(seen.contains(&kind), "{kind:?} is not covered");
        }
    }

    #[test]
    fn fake_values_stay_in_range() {
        let mut fake = ready();
        let mut saw_none = false;
        for _ in 0..100 {
            let out = collect_once(&mut fake);
            for sensor in out.groups().iter().flat_map(|g| &g.sensors) {
                saw_none |= sensor.value.is_none();
                match (&sensor.kind, &sensor.value) {
                    (Kind::Load | Kind::Ratio, Some(Value::Number(n))) => {
                        assert!((0.0..=100.0).contains(n), "{} = {n}", sensor.id);
                    }
                    (Kind::Spectrum, Some(Value::Series(bands))) => {
                        assert!(bands.iter().all(|b| (0.0..=1.0).contains(b)));
                    }
                    _ => {}
                }
            }
        }
        assert!(saw_none, "at least one sensor must report no value");
    }

    #[test]
    fn fake_groups_are_stable() {
        let mut fake = ready();
        let ids = |out: &Output| {
            out.groups()
                .iter()
                .map(|g| g.id.clone())
                .collect::<Vec<_>>()
        };
        let first = ids(&collect_once(&mut fake));
        assert_eq!(first, ["fake-cpu", "fake-gpu0", "fake-gpu1", "fake-audio"]);
        assert_eq!(ids(&collect_once(&mut fake)), first);
    }
}
