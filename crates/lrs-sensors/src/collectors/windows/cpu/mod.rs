mod brand;
mod clock;
mod load;
mod topology;

use std::fmt;
use std::time::Duration;

use windows::Win32::System::SystemInformation::GROUP_AFFINITY;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};
use clock::CpuClock;
use load::CpuLoad;

#[derive(Default)]
pub struct CpuCollector {
    state: Option<State>,
}

impl fmt::Debug for CpuCollector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CpuCollector")
            .field("brand", &self.state.as_ref().map(|s| s.brand.as_str()))
            .finish_non_exhaustive()
    }
}

impl CpuCollector {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

struct State {
    brand: String,
    threads: usize,
    cores: Result<Vec<GROUP_AFFINITY>, String>,
    // Optional: performance counters can be disabled on a broken system.
    load: Option<CpuLoad>,
    clock: Option<CpuClock>,
}

impl Collector for CpuCollector {
    fn may_provide(&self, id: &str) -> bool {
        id.starts_with("cpu/")
    }

    fn name(&self) -> &'static str {
        "cpu"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        let brand = brand::read().unwrap_or_default();
        let cores = topology::physical_cores().map_err(|err| err.to_string());
        self.state = Some(State {
            brand,
            threads: std::thread::available_parallelism().map_or(1, usize::from),
            cores,
            load: CpuLoad::open().ok(),
            clock: CpuClock::open().ok(),
        });
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let Some(state) = &mut self.state else {
            return;
        };
        // Load and clock are deltas between two samples, one per `collect`.
        if let Some(load) = &mut state.load {
            load.collect();
        }
        if let Some(clock) = &mut state.clock {
            clock.collect();
        }

        let name = if state.brand.is_empty() {
            "CPU"
        } else {
            &state.brand
        };
        let group = out.group("cpu", GroupKind::Cpu, name);
        group.text(
            "model",
            "Model",
            (!state.brand.is_empty()).then(|| state.brand.clone()),
        );
        group.number(
            "cores",
            "Cores",
            Kind::Count,
            state.cores.as_ref().ok().map(|cores| cores.len() as f64),
        );
        let load = state.load.as_ref().map(CpuLoad::load).unwrap_or_default();
        group.number(
            "threads",
            "Threads",
            Kind::Count,
            Some(state.threads as f64),
        );
        group.number("load/total", "Total load", Kind::Load, load.total);
        for index in 0..state.threads {
            group.number(
                &format!("load/thread{index}"),
                &format!("Thread {index} load"),
                Kind::Load,
                load.threads.get(index).copied(),
            );
        }
        group.number(
            "clock/effective",
            "Effective clock",
            Kind::Clock,
            state.clock.as_ref().and_then(CpuClock::mhz).map(f64::from),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;

    #[test]
    fn publishes_model_and_load() {
        let mut c = CpuCollector::new();
        c.discover().expect("CPU discovery works on every Windows");
        let mut out = Output::default();
        c.collect(&mut out);
        let g = &out.groups()[0];
        assert_eq!(g.id, "cpu");
        assert!(
            matches!(g.sensor("model").unwrap().value, Some(Value::Text(ref s)) if !s.is_empty())
        );
        assert!(g.sensor("load/total").is_some());
        assert!(g.sensor("threads").is_some());
        assert!(g.sensor("load/thread0").is_some());
        assert!(g.sensor("load/core0").is_none());
    }
}
