use std::collections::{HashMap, HashSet};
use std::fmt;
use std::time::Duration;

use windows::core::w;

use super::storage::{self, PhysicalDisk};
use crate::collector::{Collector, CollectorError, Output};
use crate::collectors::windows::pdh::{Counter, Format, Query};
use crate::model::{GroupKind, Kind};

/// Publishes a disk only if the storage stack reports it and it has a counter instance,
/// which hides empty card-reader slots.
#[derive(Default)]
pub struct DiskIoCollector {
    counters: Option<Counters>,
    disks: Vec<PhysicalDisk>,
}

impl fmt::Debug for DiskIoCollector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DiskIoCollector")
            .field("disks", &self.disks.len())
            .finish_non_exhaustive()
    }
}

struct Counters {
    query: Query,
    idle: Counter,
    read: Counter,
    write: Counter,
    response: Counter,
}

impl Counters {
    fn open() -> windows::core::Result<Self> {
        let mut query = Query::open()?;
        Ok(Self {
            idle: query.add(w!(r"\PhysicalDisk(*)\% Idle Time"))?,
            read: query.add(w!(r"\PhysicalDisk(*)\Disk Read Bytes/sec"))?,
            write: query.add(w!(r"\PhysicalDisk(*)\Disk Write Bytes/sec"))?,
            response: query.add(w!(r"\PhysicalDisk(*)\Avg. Disk sec/Transfer"))?,
            query,
        })
    }

    /// A single failing counter is noted in `out`; an error means no disk can be listed.
    fn sample(&mut self, out: &mut Output) -> windows::core::Result<Samples> {
        self.query.collect();
        // Any of the counters would do: they all have the same instances.
        let instances = self.query.instances(self.idle)?;
        let mut by_index = |name: &str, counter| {
            let values = self.query.try_values(counter, Format::Double);
            values
                .unwrap_or_else(|err| {
                    out.note(format!("{name} unavailable: {err}"));
                    Vec::new()
                })
                .into_iter()
                .filter_map(|(instance, value)| Some((instance_index(&instance)?, value)))
                .collect::<HashMap<u32, f64>>()
        };
        Ok(Samples {
            idle: by_index("active time", self.idle),
            read: by_index("read speed", self.read),
            write: by_index("write speed", self.write),
            response: by_index("response time", self.response),
            present: indexes(&instances),
            instances,
        })
    }
}

/// By disk index. A present disk without a valid value is missing from that map.
#[derive(Default)]
struct Samples {
    present: HashSet<u32>,
    instances: Vec<String>,
    idle: HashMap<u32, f64>,
    read: HashMap<u32, f64>,
    write: HashMap<u32, f64>,
    response: HashMap<u32, f64>,
}

impl DiskIoCollector {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// PDH instance names start with the disk index: `"0 C: D:"` is disk 0.
fn instance_index(instance: &str) -> Option<u32> {
    let digits = instance
        .split_once(' ')
        .map_or(instance, |(index, _volumes)| index);
    digits.parse().ok()
}

fn indexes(instances: &[String]) -> HashSet<u32> {
    instances
        .iter()
        .filter_map(|instance| instance_index(instance))
        .collect()
}

fn publish(disks: &[PhysicalDisk], samples: &Samples, out: &mut Output) {
    for disk in disks
        .iter()
        .filter(|disk| samples.present.contains(&disk.index))
    {
        let get = |map: &HashMap<u32, f64>| map.get(&disk.index).copied();
        let group = out.group(disk.id.clone(), GroupKind::Disk, disk.model.clone());
        group.text("model", "Model", Some(disk.model.clone()));
        group.number(
            "active",
            "Active time",
            Kind::Load,
            active(get(&samples.idle)),
        );
        group.number("read", "Read speed", Kind::Throughput, get(&samples.read));
        group.number(
            "write",
            "Write speed",
            Kind::Throughput,
            get(&samples.write),
        );
        group.number(
            "response",
            "Response time",
            Kind::Latency,
            get(&samples.response).map(|seconds| seconds * 1000.0),
        );
    }
}

/// The disk with the Windows drive (`"C:"`), and the first other one. A disk with drive letters
/// goes first, and a stick or card never counts.
fn roles<'a>(
    disks: &'a [PhysicalDisk],
    instances: &[String],
    windows: &str,
) -> (Option<&'a PhysicalDisk>, Option<&'a PhysicalDisk>) {
    let drives: HashMap<u32, Vec<&str>> = instances
        .iter()
        .filter_map(|instance| {
            let drives = instance.split(' ').skip(1).collect();
            Some((instance_index(instance)?, drives))
        })
        .collect();
    let system = disks.iter().find(|disk| {
        let drives = drives.get(&disk.index);
        drives.is_some_and(|drives| drives.iter().any(|d| d.eq_ignore_ascii_case(windows)))
    });
    let data = system.and_then(|system| {
        disks
            .iter()
            .filter(|disk| disk.index != system.index && !disk.removable)
            .filter(|disk| drives.contains_key(&disk.index))
            .min_by_key(|disk| (drives[&disk.index].is_empty(), disk.index))
    });
    (system, data)
}

/// PDH can overshoot 100 % idle, hence the clamp.
fn active(idle: Option<f64>) -> Option<f64> {
    idle.map(|idle| (100.0 - idle).clamp(0.0, 100.0))
}

impl Collector for DiskIoCollector {
    fn may_provide(&self, id: &str) -> bool {
        id.starts_with("disk:")
    }

    fn name(&self) -> &'static str {
        "disk-io"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        if self.counters.is_none() {
            let counters = Counters::open().map_err(|err| {
                CollectorError::with_source("cannot open the physical disk counters", err)
            })?;
            self.counters = Some(counters);
        }
        self.disks = storage::physical_disks();
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let Some(counters) = &mut self.counters else {
            return;
        };
        match counters.sample(out) {
            Ok(samples) => {
                publish(&self.disks, &samples, out);
                let windows = std::env::var("SystemDrive").unwrap_or_else(|_| "C:".to_owned());
                let (system, data) = roles(&self.disks, &samples.instances, &windows);
                if let Some(disk) = system {
                    out.alias("disk:system", "System disk", &disk.id);
                }
                if let Some(disk) = data {
                    out.alias("disk:data", "Second disk", &disk.id);
                }
            }
            Err(err) => out.note(format!("physical disk counters unavailable: {err}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Group, Value, is_valid_group_id, is_valid_id};

    #[test]
    fn instance_index_parses_leading_number() {
        assert_eq!(instance_index("0 C: D:"), Some(0));
        assert_eq!(instance_index("12"), Some(12));
        assert_eq!(instance_index("_Total"), None);
        assert_eq!(instance_index(""), None);
    }

    #[test]
    fn active_time_is_inverse_of_idle() {
        assert_eq!(active(Some(25.0)), Some(75.0));
        assert_eq!(active(Some(103.0)), Some(0.0));
        assert_eq!(active(None), None);
    }

    fn disk(index: u32) -> PhysicalDisk {
        PhysicalDisk {
            index,
            id: format!("disk:{index}"),
            model: format!("Disk {index}"),
            removable: false,
        }
    }

    #[test]
    fn disks_have_roles() {
        let stick = PhysicalDisk {
            removable: true,
            ..disk(0)
        };
        let disks = [stick, disk(1), disk(2), disk(3)];
        let found = |instances: &[&str]| {
            let instances: Vec<_> = instances.iter().map(|&i| i.to_owned()).collect();
            let (system, data) = roles(&disks, &instances, "C:");
            (system.map(|disk| disk.index), data.map(|disk| disk.index))
        };
        let all = ["0 F:", "1", "2 D: C:", "3 E:", "_Total"];
        assert_eq!(found(&all), (Some(2), Some(3)));
        assert_eq!(found(&["0 F:", "1", "2 C:"]), (Some(2), Some(1)));
        assert_eq!(found(&["0 F:", "2 C: D:"]), (Some(2), None));
        assert_eq!(found(&["1 D:"]), (None, None));
    }

    #[test]
    fn disk_with_an_invalid_sample_stays_present() {
        let instances = ["0 C:", "1", "_Total"].map(String::from);
        let samples = Samples {
            present: indexes(&instances),
            idle: HashMap::from([(0, 40.0)]),
            ..Samples::default()
        };
        let mut out = Output::default();
        publish(&[disk(0), disk(1), disk(2)], &samples, &mut out);

        let groups = out.groups();
        let ids: Vec<_> = groups.iter().map(|group| group.id.as_str()).collect();
        assert_eq!(ids, ["disk:0", "disk:1"]);
        let shape =
            |group: &Group| -> Vec<String> { group.sensors.iter().map(|s| s.id.clone()).collect() };
        assert_eq!(shape(&groups[0]), shape(&groups[1]));
        let value = |disk: usize, id: &str| groups[disk].sensor(id).unwrap().value.clone();
        assert_eq!(value(0, "active"), Some(Value::Number(60.0)));
        for id in ["active", "read", "write", "response"] {
            assert_eq!(value(1, id), None, "{id}");
        }
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = DiskIoCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for sample in 0..2 {
            if sample > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            let mut out = Output::default();
            collector.collect(&mut out);
            assert!(
                collector.disks.is_empty() || !out.groups().is_empty(),
                "no disk in sample {sample}: {:?}",
                out.notes()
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
