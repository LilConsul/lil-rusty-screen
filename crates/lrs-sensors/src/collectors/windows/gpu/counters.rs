//! GPU load and memory usage from Windows performance counters, the same
//! counters Task Manager uses.
//!
//! - `\GPU Engine(*)\Utilization Percentage`: one instance per process and engine,
//!   e.g. `pid_1234_luid_0x00000000_0x0000D1E2_phys_0_eng_0_engtype_3D`.
//! - `\GPU Adapter Memory(*)\Dedicated Usage` and `\Shared Usage`: one instance per
//!   adapter, e.g. `luid_0x00000000_0x0000D1E2_phys_0`.

use std::collections::{BTreeMap, HashMap};

use windows::core::w;

use crate::collectors::windows::pdh::{Counter, Format, Query};

/// An adapter LUID as `(high, low)`, the way counter instance names spell it.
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

    /// Takes a new sample. Utilization is the difference between two samples.
    pub(crate) fn collect(&mut self) {
        self.query.collect();
    }

    /// Load of the busiest engine, like Task Manager. `None` before the second sample.
    pub(crate) fn utilization_percent(&self, luid: LuidKey) -> Option<f32> {
        let values = self.query.values(self.engine_utilization, Format::Double)?;
        busiest_engine_percent(&values, luid)
    }

    /// Load per engine type (`3D`, `Copy`, `VideoDecode`, ...); empty before the
    /// second sample.
    pub(crate) fn engine_type_loads(&self, luid: LuidKey) -> Vec<(String, f32)> {
        self.query
            .values(self.engine_utilization, Format::Double)
            .map(|values| engine_type_loads(&values, luid))
            .unwrap_or_default()
    }

    pub(crate) fn dedicated_memory_bytes(&self, luid: LuidKey) -> Option<u64> {
        self.adapter_memory_bytes(self.dedicated_memory, luid)
    }

    pub(crate) fn shared_memory_bytes(&self, luid: LuidKey) -> Option<u64> {
        self.adapter_memory_bytes(self.shared_memory, luid)
    }

    fn adapter_memory_bytes(&self, counter: Counter, luid: LuidKey) -> Option<u64> {
        let values = self.query.values(counter, Format::Large)?;
        let total: f64 = values
            .iter()
            .filter(|(name, _)| parse_luid(name) == Some(luid))
            .map(|(_, value)| value)
            .sum();
        Some(total as u64)
    }
}

/// Parses `luid_0x<high>_0x<low>` out of a counter instance name.
fn parse_luid(name: &str) -> Option<LuidKey> {
    let rest = &name[name.find("luid_0x")? + "luid_0x".len()..];
    let (high, rest) = rest.split_once("_0x")?;
    let low = rest.get(..8)?;
    Some((
        u32::from_str_radix(high, 16).ok()?,
        u32::from_str_radix(low, 16).ok()?,
    ))
}

/// Parses the engine index from `..._eng_<n>_...`.
fn parse_engine(name: &str) -> Option<u32> {
    let rest = &name[name.find("_eng_")? + "_eng_".len()..];
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

/// Parses the engine type from the `..._engtype_<type>` suffix.
fn parse_engine_type(name: &str) -> Option<&str> {
    let start = name.find("_engtype_")? + "_engtype_".len();
    Some(&name[start..]).filter(|kind| !kind.is_empty())
}

/// Sums every process on each engine of the adapter, then takes the busiest engine.
fn busiest_engine_percent(values: &[(String, f64)], luid: LuidKey) -> Option<f32> {
    let mut per_engine: HashMap<u32, f64> = HashMap::new();
    for (name, value) in values {
        if parse_luid(name) == Some(luid)
            && let Some(engine) = parse_engine(name)
        {
            *per_engine.entry(engine).or_default() += value;
        }
    }
    let busiest = per_engine.into_values().fold(0.0, f64::max);
    Some(busiest.min(100.0) as f32)
}

/// Load per engine type of the adapter, sorted by type name: every process is summed
/// per engine, and a type with several engines (e.g. two `Copy` engines) reports its
/// busiest one, as Task Manager does.
pub(crate) fn engine_type_loads(values: &[(String, f64)], luid: LuidKey) -> Vec<(String, f32)> {
    let mut per_engine: BTreeMap<(&str, u32), f64> = BTreeMap::new();
    for (name, value) in values {
        if parse_luid(name) == Some(luid)
            && let (Some(engine), Some(kind)) = (parse_engine(name), parse_engine_type(name))
        {
            *per_engine.entry((kind, engine)).or_default() += value;
        }
    }
    let mut per_type: BTreeMap<&str, f64> = BTreeMap::new();
    for ((kind, _), load) in per_engine {
        let busiest = per_type.entry(kind).or_default();
        *busiest = busiest.max(load);
    }
    per_type
        .into_iter()
        .map(|(kind, load)| (kind.to_owned(), load.min(100.0) as f32))
        .collect()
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
            engine(1, 0xBEEF, 0, "3D", 99.0), // another adapter: ignored
        ];
        assert_eq!(busiest_engine_percent(&values, LUID), Some(55.0));
    }

    #[test]
    fn load_never_exceeds_100_percent() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 70.0),
            engine(2, 0xD1E2, 0, "3D", 70.0),
        ];
        assert_eq!(busiest_engine_percent(&values, LUID), Some(100.0));
    }

    #[test]
    fn idle_adapter_has_zero_load() {
        assert_eq!(busiest_engine_percent(&[], LUID), Some(0.0));
    }

    #[test]
    fn engine_type_loads_take_busiest_engine_per_type() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 30.0),
            engine(2, 0xD1E2, 0, "3D", 20.0), // same engine, another process: adds up
            engine(1, 0xD1E2, 1, "3D", 40.0), // second 3D engine, less busy than eng_0
            engine(3, 0xD1E2, 2, "VideoDecode", 15.0),
            engine(1, 0xBEEF, 0, "3D", 99.0), // another adapter: ignored
        ];
        assert_eq!(
            engine_type_loads(&values, LUID),
            [("3D".to_owned(), 50.0), ("VideoDecode".to_owned(), 15.0)]
        );
    }

    #[test]
    fn engine_type_load_is_clamped() {
        let values = vec![
            engine(1, 0xD1E2, 0, "3D", 70.0),
            engine(2, 0xD1E2, 0, "3D", 60.0),
        ];
        assert_eq!(engine_type_loads(&values, LUID), [("3D".to_owned(), 100.0)]);
    }
}
