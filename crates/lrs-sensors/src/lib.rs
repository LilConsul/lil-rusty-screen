//! Hardware sensor catalog: [`Group`]s of [`Sensor`]s, filled by [`Collector`]s that
//! [`Sensors`] runs.
//!
//! Ids use `[a-z0-9_.:-]` with `/` between segments. A group id is a single segment, so
//! `<group id>/<sensor id>` is unambiguous.
//!
//! A sensor the device can never provide is absent, usually with a [`Diagnostic`] saying
//! why. One with no value right now stays present with `value: None`.
//!
//! A group's *primary* collector publishes it with [`Output::group`]. *Secondary*
//! collectors add sensors to it with [`Output::extend`].
//!
//! [`only_for`] keeps the collectors that some ids need. Each one claims ids by their group
//! id, matched exactly (`cpu`) or by prefix (`gpu` and digits, `disk:`, `vol:`, `net:`). Wi-Fi
//! claims only the `wifi/` sensors of network groups.
//!
//! Third-party types (`windows`, `nvml-wrapper`) never appear in the public API.

pub mod collectors;

mod collector;
mod model;
mod runtime;

pub use collector::*;
pub use model::*;
pub use runtime::{Diagnostic, Sensors, Snapshot, Waker};

#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct Options {
    /// Power in watts through NVML. Opt-in because loading NVML costs about 20 MB.
    pub gpu_power_watts: bool,
    /// Host name or IP address.
    pub ping_target: Option<String>,
}

/// Empty on systems other than Windows.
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

    fn with_ping() -> Vec<Box<dyn Collector>> {
        default_collectors(&Options {
            ping_target: Some("127.0.0.1".into()),
            ..Options::default()
        })
    }

    #[test]
    fn only_for_keeps_what_the_ids_need() {
        let needed = |ids: &[&str]| -> Vec<&'static str> {
            only_for(with_ping(), ids.iter().copied())
                .iter()
                .map(|c| c.name())
                .collect()
        };
        assert_eq!(
            needed(&["cpu/load/total", "gpu0/temp/core", "memory/load"]),
            ["cpu", "memory", "gpu"]
        );
        assert_eq!(needed(&["disk:0/temp"]), ["disk-io", "disk-health"]);
        assert_eq!(needed(&["vol:c/used"]), ["volume"]);
        assert_eq!(needed(&["net:a/down"]), ["network"]);
        assert_eq!(needed(&["net:a/wifi/signal"]), ["network", "wifi"]);
        assert_eq!(
            needed(&["system/uptime", "processes/top_cpu/1/name", "ping/latency"]),
            ["system", "processes", "ping"]
        );
        assert!(needed(&[]).is_empty());
        assert!(needed(&["nope/x", "cpux/load", "gpu/load", "gpux/load", "cpu"]).is_empty());
    }

    #[test]
    fn every_published_id_is_claimed() {
        for mut collector in with_ping() {
            if collector.discover().is_err() {
                continue;
            }
            let mut out = Output::default();
            collector.collect(&mut out);
            for group in out.groups().iter().chain(out.extensions()) {
                for sensor in &group.sensors {
                    let id = format!("{}/{}", group.id, sensor.id);
                    assert!(collector.may_provide(&id), "{}: {id}", collector.name());
                }
            }
        }
    }
}
