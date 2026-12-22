//! Current CPU clock, the way Task Manager computes its "Speed".
//!
//! `Processor Frequency` is the fixed base clock and `% Processor Performance`
//! is how far above (turbo) or below (power saving) it the cores run right now.
//! Their product is the effective clock. The `Cpu::frequency` reported by other
//! libraries is usually just the base clock and never changes.

use windows::core::w;

use crate::collectors::windows::pdh::{Counter, Format, Query};

pub(super) struct CpuClock {
    query: Query,
    performance: Counter,
    base_frequency: Counter,
}

impl CpuClock {
    pub(super) fn open() -> windows::core::Result<Self> {
        let mut query = Query::open()?;
        let performance = query.add(w!(
            r"\Processor Information(_Total)\% Processor Performance"
        ))?;
        let base_frequency =
            query.add(w!(r"\Processor Information(_Total)\Processor Frequency"))?;
        query.collect();
        Ok(Self {
            query,
            performance,
            base_frequency,
        })
    }

    /// Takes a new sample. The performance counter is a rate, so it needs two samples.
    pub(super) fn collect(&mut self) {
        self.query.collect();
    }

    pub(super) fn mhz(&self) -> Option<u32> {
        let performance = self.query.value(self.performance, Format::Double)?;
        let base_mhz = self.query.value(self.base_frequency, Format::Double)?;
        effective_mhz(performance, base_mhz)
    }
}

fn effective_mhz(performance_percent: f64, base_mhz: f64) -> Option<u32> {
    let mhz = (performance_percent / 100.0 * base_mhz).round();
    (mhz > 0.0).then_some(mhz as u32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn turbo_is_above_the_base_clock() {
        assert_eq!(effective_mhz(178.0, 2500.0), Some(4450));
    }

    #[test]
    fn power_saving_is_below_the_base_clock() {
        assert_eq!(effective_mhz(40.0, 2500.0), Some(1000));
    }

    #[test]
    fn zero_means_no_value() {
        assert_eq!(effective_mhz(0.0, 2500.0), None);
        assert_eq!(effective_mhz(150.0, 0.0), None);
    }
}
