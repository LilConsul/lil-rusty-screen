//! Instance names look like `pid_1234_luid_0x00000000_0x0000D1E2_phys_0_eng_0_engtype_3D`
//! (engines) and `luid_0x00000000_0x0000D1E2_phys_0` (adapter memory).
use std::collections::BTreeMap;

use windows::core::w;

use crate::collectors::windows::pdh::{Counter, Format, Query};

/// `(high, low)`, the order counter instance names use.
pub(crate) type LuidKey = (u32, u32);

pub(crate) struct GpuCounters {
    query: Query,
    engine_utilization: Counter,
    dedicated_memory: Counter,
    shared_memory: Counter,
}

impl GpuCounters {
    pub(crate) fn open() -> windows::core::Result<Self> {
        let mut query = Query::open()?;
        let engine_utilization = query.add(w!(r"\GPU Engine(*)\Utilization Percentage"))?;
        let dedicated_memory = query.add(w!(r"\GPU Adapter Memory(*)\Dedicated Usage"))?;
        let shared_memory = query.add(w!(r"\GPU Adapter Memory(*)\Shared Usage"))?;
        query.collect();
        Ok(Self {
            query,
            engine_utilization,
            dedicated_memory,
            shared_memory,
        })
    }

    pub(crate) fn collect(&mut self) {
        self.query.collect();
    }

    /// `None` before the second sample.
    pub(crate) fn engines(&mut self, luid: LuidKey) -> Option<Engines> {
        let mut engines = Engines::default();
        self.query
            .for_each(self.engine_utilization, Format::Double, |name, load| {
                engines.add(name, load, luid);
            })
            .ok()?;
        Some(engines)
    }

    pub(crate) fn dedicated_memory_bytes(&mut self, luid: LuidKey) -> Option<u64> {
        self.adapter_memory_bytes(self.dedicated_memory, luid)
    }

    pub(crate) fn shared_memory_bytes(&mut self, luid: LuidKey) -> Option<u64> {
        self.adapter_memory_bytes(self.shared_memory, luid)
    }

    fn adapter_memory_bytes(&mut self, counter: Counter, luid: LuidKey) -> Option<u64> {
        let mut total = 0.0;
        self.query
            .for_each(counter, Format::Large, |name, bytes| {
                if parse_luid(name) == Some(luid) {
                    total += bytes;
                }
            })
            .ok()?;
        Some(total as u64)
    }
}

fn parse_luid(name: &str) -> Option<LuidKey> {
    let rest = &name[name.find("luid_0x")? + "luid_0x".len()..];
    let (high, rest) = rest.split_once("_0x")?;
    let low = rest.get(..8)?;
    Some((
        u32::from_str_radix(high, 16).ok()?,
        u32::from_str_radix(low, 16).ok()?,
    ))
}

fn parse_engine(name: &str) -> Option<u32> {
    let rest = &name[name.find("_eng_")? + "_eng_".len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn parse_engine_type(name: &str) -> Option<&str> {
    let start = name.find("_engtype_")? + "_engtype_".len();
    Some(&name[start..]).filter(|kind| !kind.is_empty())
}

/// The load of each engine of one adapter, summed over the processes.
#[derive(Debug, Default)]
pub(crate) struct Engines(Vec<Engine>);

#[derive(Debug)]
struct Engine {
    index: u32,
    kind: Option<String>,
    load: f64,
}

impl Engines {
    /// Adapters have a few dozen engines at most, but there is an instance for each process and engine.
    fn add(&mut self, instance: &str, load: f64, luid: LuidKey) {
        if parse_luid(instance) != Some(luid) {
            return;
        }
        let Some(index) = parse_engine(instance) else {
            return;
        };
        let kind = parse_engine_type(instance);
        let mut known = self.0.iter_mut();
        match known.find(|engine| engine.index == index && engine.kind.as_deref() == kind) {
            Some(engine) => engine.load += load,
            None => self.0.push(Engine {
                index,
                kind: kind.map(str::to_owned),
                load,
            }),
        }
    }

    /// The busiest engine, like Task Manager.
    pub(crate) fn busiest_percent(&self) -> f32 {
        let busiest = self.0.iter().map(|engine| engine.load).fold(0.0, f64::max);
        busiest.min(100.0) as f32
    }

    /// A type reports its busiest engine, like Task Manager.
    pub(crate) fn type_loads(&self) -> Vec<(String, f32)> {
        let mut per_type: BTreeMap<&str, f64> = BTreeMap::new();
        for engine in &self.0 {
            if let Some(kind) = &engine.kind {
                let busiest = per_type.entry(kind).or_default();
                *busiest = busiest.max(engine.load);
            }
        }
        per_type
            .into_iter()
            .map(|(kind, load)| (kind.to_owned(), load.min(100.0) as f32))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LUID: LuidKey = (0, 0xD1E2);

    fn engine(pid: u32, luid_low: u32, eng: u32, kind: &str, value: f64) -> (String, f64) {
        (
            format!("pid_{pid}_luid_0x00000000_0x{luid_low:08X}_phys_0_eng_{eng}_engtype_{kind}"),
            value,
        )
    }

    fn engines(values: &[(String, f64)]) -> Engines {
        let mut engines = Engines::default();
        for (name, value) in values {
            engines.add(name, *value, LUID);
        }
        engines
    }

    #[test]
    fn parses_luid_from_engine_and_memory_instances() {
        assert_eq!(
            parse_luid("pid_42_luid_0x00000001_0x0000D1E2_phys_0_eng_3_engtype_Copy"),
            Some((1, 0xD1E2))
        );
        assert_eq!(parse_luid("luid_0x00000000_0x0000D1E2_phys_0"), Some(LUID));
        assert_eq!(parse_luid("no luid here"), None);
    }

    #[test]
    fn parses_engine_index() {
        assert_eq!(
            parse_engine("pid_1_luid_0x0_0x0_phys_0_eng_12_engtype_3D"),
            Some(12)
        );
        assert_eq!(parse_engine("luid_0x00000000_0x0000D1E2_phys_0"), None);
    }

    #[test]
    fn load_is_the_busiest_engine_summed_over_processes() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 30.0),
            engine(2, 0xD1E2, 0, "3D", 25.0), // same engine, another process: adds up
            engine(1, 0xD1E2, 3, "Copy", 40.0),
            engine(1, 0xBEEF, 0, "3D", 99.0), // another adapter
        ];
        assert_eq!(engines(&values).busiest_percent(), 55.0);
    }

    #[test]
    fn load_never_exceeds_100_percent() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 70.0),
            engine(2, 0xD1E2, 0, "3D", 70.0),
        ];
        assert_eq!(engines(&values).busiest_percent(), 100.0);
    }

    #[test]
    fn idle_adapter_has_zero_load() {
        assert_eq!(engines(&[]).busiest_percent(), 0.0);
    }

    #[test]
    fn engine_type_loads_take_busiest_engine_per_type() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 30.0),
            engine(2, 0xD1E2, 0, "3D", 20.0), // same engine, another process: adds up
            engine(1, 0xD1E2, 1, "3D", 40.0), // second 3D engine, less busy
            engine(3, 0xD1E2, 2, "VideoDecode", 15.0),
            engine(1, 0xBEEF, 0, "3D", 99.0), // another adapter
        ];
        assert_eq!(
            engines(&values).type_loads(),
            [("3D".to_owned(), 50.0), ("VideoDecode".to_owned(), 15.0)]
        );
    }

    #[test]
    fn engine_type_load_is_clamped() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 70.0),
            engine(2, 0xD1E2, 0, "3D", 60.0),
        ];
        assert_eq!(engines(&values).type_loads(), [("3D".to_owned(), 100.0)]);
    }
}
