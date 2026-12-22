//! The `memory` collector: physical memory, commit charge, kernel pools, page file
//! usage and, from the firmware, the RAM speed, type and module count.

mod smbios;

use std::fmt;
use std::mem::size_of;
use std::time::Duration;

use windows::Win32::System::ProcessStatus::{GetPerformanceInfo, PERFORMANCE_INFORMATION};
use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows::core::w;

use crate::collector::{Collector, CollectorError, Output};
use crate::collectors::windows::pdh::{Counter, Format, Query};
use crate::model::{GroupKind, Kind};
use smbios::SmbiosMemory;

/// Reads system memory through the Win32 memory APIs, a performance counter and the
/// SMBIOS table.
///
/// Publishes one group, `memory`. Page file usage needs a performance counter; when
/// it is unavailable that sensor is absent and every `collect` explains why in a note.
///
/// [`new`](Self::new) does no I/O. The firmware table and the counter are read once,
/// by the single [`discover`](Collector::discover) call (memory never hot-plugs, so
/// `discover_interval` is `None`): a counter that fails to open then stays
/// unavailable until the program restarts.
#[derive(Default)]
pub struct MemoryCollector {
    /// `None` until [`discover`](Collector::discover).
    state: Option<State>,
}

struct State {
    /// Speed, type and slot population only change across a reboot.
    smbios: Option<SmbiosMemory>,
    /// The page file usage counter, or the reason it is unavailable.
    pagefile: Result<PagefileUsage, String>,
}

impl fmt::Debug for MemoryCollector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryCollector")
            .field("discovered", &self.state.is_some())
            .finish_non_exhaustive()
    }
}

struct PagefileUsage {
    query: Query,
    counter: Counter,
}

impl PagefileUsage {
    fn open() -> windows::core::Result<Self> {
        let mut query = Query::open()?;
        let counter = query.add(w!(r"\Paging File(_Total)\% Usage"))?;
        Ok(Self { query, counter })
    }

    /// Percentage of the page file in use, or `None` if the counter has no value.
    fn percent(&mut self) -> Option<f64> {
        self.query.collect();
        self.query.value(self.counter, Format::Double)
    }
}

impl MemoryCollector {
    /// Creates the collector; the firmware and the counter are read by
    /// [`discover`](Collector::discover).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Memory amounts in bytes, as of one instant.
#[derive(Debug, Clone, Copy)]
struct Usage {
    total: u64,
    available: u64,
    commit_used: u64,
    commit_limit: u64,
    cache: u64,
    paged_pool: u64,
    nonpaged_pool: u64,
}

impl Usage {
    fn read() -> windows::core::Result<Self> {
        let mut status = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: `status` is a valid out-pointer with `dwLength` set as required.
        unsafe { GlobalMemoryStatusEx(&mut status)? };

        let mut info = PERFORMANCE_INFORMATION::default();
        // SAFETY: `info` is a valid out-pointer and the size passed is its size.
        unsafe { GetPerformanceInfo(&mut info, size_of::<PERFORMANCE_INFORMATION>() as u32)? };

        // The performance counts are in pages.
        let pages = |count: usize| count as u64 * info.PageSize as u64;
        Ok(Self {
            total: status.ullTotalPhys,
            available: status.ullAvailPhys,
            commit_used: pages(info.CommitTotal),
            commit_limit: pages(info.CommitLimit),
            cache: pages(info.SystemCache),
            paged_pool: pages(info.KernelPaged),
            nonpaged_pool: pages(info.KernelNonpaged),
        })
    }

    fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }
}

impl Collector for MemoryCollector {
    fn name(&self) -> &'static str {
        "memory"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        // Memory is always present: what cannot be read becomes a note, not an error.
        self.state = Some(State {
            smbios: smbios::read(),
            pagefile: PagefileUsage::open()
                .map_err(|err| format!("page file usage unavailable: {err}")),
        });
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let Some(state) = &mut self.state else {
            return;
        };
        let usage = match Usage::read() {
            Ok(usage) => Some(usage),
            Err(err) => {
                out.note(format!("memory usage unavailable: {err}"));
                None
            }
        };
        let pagefile = match &mut state.pagefile {
            Ok(pagefile) => Some(pagefile.percent()),
            Err(reason) => {
                out.note(reason.clone());
                None
            }
        };

        let group = out.group("memory", GroupKind::Memory, "Memory");
        let data = |bytes: fn(&Usage) -> u64| usage.as_ref().map(|u| bytes(u) as f64);
        group.number("used", "Used", Kind::Data, data(Usage::used));
        group.number("available", "Available", Kind::Data, data(|u| u.available));
        group.number("total", "Total", Kind::Data, data(|u| u.total));
        group.number(
            "commit/used",
            "Committed",
            Kind::Data,
            data(|u| u.commit_used),
        );
        group.number(
            "commit/limit",
            "Commit limit",
            Kind::Data,
            data(|u| u.commit_limit),
        );
        group.number("cache", "Cache", Kind::Data, data(|u| u.cache));
        group.number(
            "pool/paged",
            "Paged pool",
            Kind::Data,
            data(|u| u.paged_pool),
        );
        group.number(
            "pool/nonpaged",
            "Non-paged pool",
            Kind::Data,
            data(|u| u.nonpaged_pool),
        );
        if let Some(percent) = pagefile {
            group.number("pagefile/usage", "Page file usage", Kind::Ratio, percent);
        }

        let smbios = state.smbios.as_ref();
        group.number(
            "speed",
            "Speed",
            Kind::TransferRate,
            smbios.and_then(|s| s.speed_mts).map(f64::from),
        );
        group.text(
            "type",
            "Type",
            smbios.and_then(|s| s.kind).map(str::to_owned),
        );
        group.number(
            "modules",
            "Modules",
            Kind::Count,
            smbios.map(|s| f64::from(s.modules)),
        );
        if smbios.is_none() {
            out.note("memory speed and type unavailable: no SMBIOS table");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;

    fn number(out: &Output, id: &str) -> f64 {
        match out.groups()[0].sensor(id).and_then(|s| s.value.as_ref()) {
            Some(Value::Number(n)) => *n,
            other => panic!("{id}: expected a number, got {other:?}"),
        }
    }

    #[test]
    fn memory_collector_reports_totals() {
        let mut c = MemoryCollector::new();
        c.discover().expect("memory discovery cannot fail");
        let mut out = Output::default();
        c.collect(&mut out);
        let total = number(&out, "total");
        assert!(total > 0.0);
        assert!(number(&out, "used") <= total);
        assert!(number(&out, "commit/limit") >= number(&out, "commit/used"));
        if let Some(pagefile) = out.groups()[0].sensor("pagefile/usage") {
            assert_eq!(pagefile.kind, Kind::Ratio);
        }
    }

    #[test]
    fn collect_before_discover_publishes_nothing() {
        let mut c = MemoryCollector::new();
        let mut out = Output::default();
        c.collect(&mut out);
        assert!(out.groups().is_empty());
    }
}
