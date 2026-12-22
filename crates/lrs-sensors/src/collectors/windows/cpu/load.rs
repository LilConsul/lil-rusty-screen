//! CPU load per logical processor and in total, from the same performance
//! counters Task Manager reads.

use windows::core::w;

use crate::collectors::windows::pdh::{Counter, Format, Query};

pub(super) struct CpuLoad {
    query: Query,
    counter: Counter,
}

/// One sample: total load and the load of each logical processor, in percent.
#[derive(Debug, Default, PartialEq)]
pub(super) struct Load {
    pub(super) total: Option<f64>,
    pub(super) threads: Vec<f64>,
}

impl CpuLoad {
    pub(super) fn open() -> windows::core::Result<Self> {
        let mut query = Query::open()?;
        let counter = query.add(w!(r"\Processor Information(*)\% Processor Time"))?;
        query.collect();
        Ok(Self { query, counter })
    }

    /// Takes a new sample. Load is a rate, so it needs two samples.
    pub(super) fn collect(&mut self) {
        self.query.collect();
    }

    pub(super) fn load(&self) -> Load {
        self.query
            .values(self.counter, Format::Double)
            .map(|values| parse(&values))
            .unwrap_or_default()
    }
}

/// Splits `(instance, percent)` pairs into the total and the logical processors.
///
/// Instances are `_Total`, `<group>,_Total` and `<group>,<index>`; the threads are
/// returned ordered by group, then index.
fn parse(values: &[(String, f64)]) -> Load {
    let mut total = None;
    let mut threads = Vec::new();
    for (name, value) in values {
        let value = value.clamp(0.0, 100.0);
        if name == "_Total" {
            total = Some(value);
        } else if let Some((group, index)) = name.split_once(',')
            && let (Ok(group), Ok(index)) = (group.parse::<u32>(), index.parse::<u32>())
        {
            threads.push(((group, index), value));
        }
    }
    threads.sort_by_key(|&(key, _)| key);
    Load {
        total,
        threads: threads.into_iter().map(|(_, value)| value).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pair(name: &str, value: f64) -> (String, f64) {
        (name.to_owned(), value)
    }

    #[test]
    fn splits_total_and_threads_in_order() {
        let load = parse(&[
            pair("0,10", 3.0),
            pair("_Total", 50.0),
            pair("0,2", 20.0),
            pair("0,_Total", 40.0),
            pair("1,0", 7.0),
        ]);
        assert_eq!(load.total, Some(50.0));
        assert_eq!(load.threads, [20.0, 3.0, 7.0]);
    }

    #[test]
    fn clamps_to_a_percentage() {
        let load = parse(&[pair("_Total", 100.4), pair("0,0", -0.2)]);
        assert_eq!(load.total, Some(100.0));
        assert_eq!(load.threads, [0.0]);
    }
}
