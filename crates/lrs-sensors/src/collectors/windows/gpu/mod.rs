//! The `gpu` collector: every hardware adapter, integrated ones included, read the
//! way Windows reads it (D3DKMT and performance counters), with NVML on top for
//! NVIDIA cards when [`GpuCollector::with_power_watts`] asks for it.

mod adapter;
mod counters;
mod d3dkmt;
mod nvidia;
mod values;

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{Group, GroupKind, Kind};
use adapter::{LuidKey, WindowsGpu};
use nvidia::NvidiaGpus;
use values::{GpuValues, merge};

/// Reads every GPU through DXGI, D3DKMT and performance counters. NVIDIA GPUs are
/// additionally read through NVML, whose values win where both report the same reading,
/// but only after [`with_power_watts`](Self::with_power_watts): the library costs about
/// 20 MB and is what adds the power draw in watts.
///
/// Publishes one group per hardware adapter, named after it, with the id `gpu{N}`
/// where `N` is the adapter's index in the DXGI enumeration of hardware adapters (the
/// primary display adapter first). An adapter that cannot be opened is left out with a
/// note and leaves a gap in the numbering, so the others keep their ids. The `backend`
/// sensor says whether NVML contributes (`nvml+windows`) or not (`windows`). When NVML
/// was requested but is missing, or an NVIDIA adapter cannot be matched to an NVML
/// device, every `collect` explains why in a note.
#[derive(Default)]
pub struct GpuCollector {
    /// Whether NVML may be loaded at all.
    use_nvml: bool,
    /// The adapters found by the last successful [`discover`](Collector::discover).
    adapters: Vec<Adapter>,
    /// Loaded once and kept across rediscoveries; `None` until an NVIDIA adapter
    /// shows up, or while NVML cannot be loaded.
    nvml: Option<Box<NvidiaGpus>>,
    /// Every adapter DXGI listed at the last (re)open, including those that failed to
    /// open, so rediscovery can tell whether the set changed.
    luids: Vec<LuidKey>,
    /// Why an adapter or NVML data is missing, reported on every `collect`.
    notes: Vec<String>,
}

/// Keeps the adapters that opened, each with its enumeration index, and turns each
/// failure into a note prefixed by the group id the adapter would have had.
fn split_opened<T>(
    attempts: impl IntoIterator<Item = Result<T, String>>,
    notes: &mut Vec<String>,
) -> Vec<(usize, T)> {
    attempts
        .into_iter()
        .enumerate()
        .filter_map(|(index, attempt)| {
            attempt
                .map(|opened| (index, opened))
                .map_err(|reason| notes.push(format!("{}: {reason}", group_id(index))))
                .ok()
        })
        .collect()
}

/// The group id of the adapter at `index` in the DXGI hardware adapter enumeration.
fn group_id(index: usize) -> String {
    format!("gpu{index}")
}

/// Load per engine type, with every type this adapter has reported since it was
/// opened: `seen` remembers them, and a remembered type missing from `current` (its
/// counter instances come and go with the processes using it) reads 0 % instead of
/// disappearing. Sorted by type name.
fn stable_engine_loads(
    seen: &mut BTreeSet<String>,
    current: &[(String, f32)],
) -> Vec<(String, f32)> {
    seen.extend(current.iter().map(|(kind, _)| kind.clone()));
    seen.iter()
        .map(|kind| {
            let load = current
                .iter()
                .find_map(|(k, load)| (k == kind).then_some(*load))
                .unwrap_or(0.0);
            (kind.clone(), load)
        })
        .collect()
}

impl fmt::Debug for GpuCollector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GpuCollector")
            .field(
                "adapters",
                &self.adapters.iter().map(|a| &a.id).collect::<Vec<_>>(),
            )
            .field("nvml", &self.nvml.is_some())
            .finish_non_exhaustive()
    }
}

impl GpuCollector {
    /// Creates the collector; adapters are opened by [`discover`](Collector::discover).
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Lets the collector load NVML to read the power draw in watts from NVIDIA GPUs.
    /// Off by default, because NVML costs about 20 MB of memory.
    #[must_use]
    pub fn with_power_watts(mut self, enabled: bool) -> Self {
        self.use_nvml = enabled;
        self
    }

    /// Opens every adapter and matches the NVIDIA ones to NVML devices. An adapter that
    /// fails to open is left out with a note; discovery fails only when none opens.
    fn open_adapters(&mut self) -> Result<(), CollectorError> {
        let attempts = WindowsGpu::all_adapters()
            .map_err(|err| CollectorError::with_source("cannot list the GPU adapters", err))?;
        let luids: Vec<LuidKey> = attempts.iter().map(|(luid, _)| *luid).collect();

        self.notes.clear();
        self.adapters.clear();
        self.luids.clear();
        let gpus = split_opened(attempts.into_iter().map(|(_, gpu)| gpu), &mut self.notes);
        let gpus: Vec<(String, WindowsGpu)> = gpus
            .into_iter()
            .map(|(index, gpu)| (group_id(index), gpu))
            .collect();
        if gpus.is_empty() {
            // Not remembering the LUIDs makes the next rediscovery try again.
            return Err(CollectorError::new(if luids.is_empty() {
                "no hardware GPU found".to_owned()
            } else {
                format!("no GPU adapter could be opened: {}", self.notes.join("; "))
            }));
        }
        // Remember every listed adapter, failed ones included, so an unchanged set does
        // not reopen the working adapters; a failed one is retried when the set changes.
        self.luids = luids;

        if self.use_nvml && self.nvml.is_none() && gpus.iter().any(|(_, gpu)| gpu.is_nvidia()) {
            match NvidiaGpus::open() {
                // Boxed: `Nvml` holds a large table of function pointers.
                Ok(nvml) => self.nvml = Some(Box::new(nvml)),
                Err(err) => self
                    .notes
                    .push(format!("NVML unavailable: {err}; using Windows data only")),
            }
        }

        let mut adapters = Vec::with_capacity(gpus.len());
        for (id, gpu) in gpus {
            let nvml_index = match &self.nvml {
                Some(nvml) if gpu.is_nvidia() => {
                    let index = gpu
                        .pci_location()
                        .and_then(|(bus, device)| nvml.find(bus, device));
                    if index.is_none() {
                        self.notes.push(format!(
                            "{id}: NVML data unavailable: no NVML device at its PCI address; \
                             using Windows data only"
                        ));
                    }
                    index
                }
                _ => None,
            };
            adapters.push(Adapter {
                id,
                gpu,
                nvml_index,
                engine_types: BTreeSet::new(),
            });
        }
        self.adapters = adapters;
        Ok(())
    }
}

/// One hardware adapter and, for an NVIDIA card, its NVML device index.
struct Adapter {
    /// `gpu{N}`, from the adapter's DXGI enumeration index.
    id: String,
    gpu: WindowsGpu,
    nvml_index: Option<u32>,
    /// Every engine type reported since the adapter was opened, so their sensors stay.
    engine_types: BTreeSet<String>,
}

/// Finds the NVML device at the adapter's PCI `(bus, device)` location.
///
/// D3DKMT does not report the PCI domain, so bus and device are compared alone;
/// consumer machines have a single domain.
pub(crate) fn match_nvml(adapter: Option<(u32, u32)>, nvml: &[(u32, u32)]) -> Option<usize> {
    let adapter = adapter?;
    nvml.iter().position(|&location| location == adapter)
}

/// Turns an engine type from a counter instance name (`3D`, `VideoDecode`) into a
/// sensor id segment: lowercase, with every character outside `[a-z0-9_.:-]` as `_`.
fn engine_id(kind: &str) -> String {
    kind.chars()
        .map(|c| c.to_ascii_lowercase())
        .map(|c| match c {
            'a'..='z' | '0'..='9' | '_' | '.' | ':' | '-' => c,
            _ => '_',
        })
        .collect()
}

impl Collector for GpuCollector {
    fn name(&self) -> &'static str {
        "gpu"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        // Listing LUIDs is cheap; reopening D3DKMT, the counters and NVML is not, and
        // would also reset the load counters. Keep everything while nothing changed.
        let luids = adapter::adapter_luids()
            .map_err(|err| CollectorError::with_source("cannot list the GPU adapters", err))?;
        if luids.is_empty() {
            self.adapters.clear();
            self.luids.clear();
            self.notes.clear();
            return Err(CollectorError::new("no hardware GPU found"));
        }
        if luids == self.luids {
            return Ok(());
        }
        self.open_adapters()
    }

    fn collect(&mut self, out: &mut Output) {
        for note in &self.notes {
            out.note(note.clone());
        }
        for adapter in &mut self.adapters {
            let id = &adapter.id;
            adapter.gpu.refresh();

            // A failing source contributes nothing this sample; the other one, and
            // the other adapters, are unaffected.
            let windows = adapter.gpu.read().unwrap_or_else(|err| {
                out.note(format!("{id}: Windows GPU telemetry unavailable: {err}"));
                GpuValues::default()
            });
            let nvml = match (&self.nvml, adapter.nvml_index) {
                (Some(nvml), Some(nvml_index)) => match nvml.read(nvml_index) {
                    Ok(values) => Some(values),
                    Err(err) => {
                        out.note(format!("{id}: NVML data unavailable: {err}"));
                        None
                    }
                },
                _ => None,
            };
            let values = merge(windows, nvml);
            // An index is only ever assigned while NVML is loaded, and NVML stays loaded.
            let has_nvml = adapter.nvml_index.is_some();
            let engines =
                stable_engine_loads(&mut adapter.engine_types, &adapter.gpu.engine_loads());

            let group = out.group(id.clone(), GroupKind::Gpu, adapter.gpu.name());
            write_group(group, &adapter.gpu, has_nvml, &values, &engines);
        }
    }
}

/// Publishes one adapter's readings. A sensor the backends can never report (no NVML
/// for power, a driver without temperature or fan support) is left out; one that is
/// only missing this sample stays with a `None` value.
fn write_group(
    group: &mut Group,
    gpu: &WindowsGpu,
    has_nvml: bool,
    values: &GpuValues,
    engines: &[(String, f32)],
) {
    let backend = if has_nvml { "nvml+windows" } else { "windows" };
    group.text("backend", "Backend", Some(backend.to_owned()));
    group.number(
        "load/total",
        "Total load",
        Kind::Load,
        values.load_percent.map(f64::from),
    );
    for (kind, load) in engines {
        let id = format!("load/engine/{}", engine_id(kind));
        // Two engine types that differ only in case or punctuation would collide.
        if group.sensor(&id).is_none() {
            group.number(
                &id,
                &format!("{kind} load"),
                Kind::Load,
                Some(f64::from(*load)),
            );
        }
    }
    if has_nvml || gpu.has_temperature() {
        group.number(
            "temp/core",
            "GPU core temperature",
            Kind::Temperature,
            values.temperature_c.map(f64::from),
        );
    }
    if gpu.has_fan() {
        group.number("fan", "Fan", Kind::Fan, values.fan_rpm.map(f64::from));
    }
    if has_nvml {
        group.number(
            "power/draw",
            "Power draw",
            Kind::Power,
            values.power_watts.map(f64::from),
        );
    }
    group.number(
        "power/limit_percent",
        "Power draw (of limit)",
        Kind::Ratio,
        values.power_percent.map(f64::from),
    );
    group.number(
        "clock/core",
        "Core clock",
        Kind::Clock,
        values.core_clock_mhz.map(f64::from),
    );
    group.number(
        "clock/memory",
        "Memory clock",
        Kind::Clock,
        values.memory_clock_mhz.map(f64::from),
    );
    let bytes = |value: Option<u64>| value.map(|b| b as f64);
    group.number(
        "memory/dedicated_used",
        "Dedicated memory used",
        Kind::Data,
        bytes(values.vram_used_bytes),
    );
    group.number(
        "memory/dedicated_total",
        "Dedicated memory",
        Kind::Data,
        bytes(values.vram_total_bytes),
    );
    group.number(
        "memory/shared_used",
        "Shared memory used",
        Kind::Data,
        bytes(values.shared_used_bytes),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_nvml_by_bus_and_device() {
        assert_eq!(match_nvml(Some((1, 0)), &[(3, 0), (1, 0)]), Some(1));
        assert_eq!(match_nvml(Some((2, 0)), &[(1, 0)]), None);
        assert_eq!(match_nvml(None, &[(1, 0)]), None);
    }

    #[test]
    fn an_adapter_that_fails_to_open_is_skipped_with_a_note() {
        let mut notes = Vec::new();
        let opened = split_opened(
            [
                Err("Radeon unavailable: cannot open the adapter: denied".to_owned()),
                Ok("igpu"),
                Ok("dgpu"),
            ],
            &mut notes,
        );
        // The survivors keep their enumeration index, so their group ids do not shift.
        assert_eq!(opened, [(1, "igpu"), (2, "dgpu")]);
        assert_eq!(
            notes,
            ["gpu0: Radeon unavailable: cannot open the adapter: denied"]
        );

        let mut notes = Vec::new();
        let none: Vec<(usize, &str)> =
            split_opened([Err("A unavailable: gone".to_owned())], &mut notes);
        assert!(none.is_empty());
        assert_eq!(notes, ["gpu0: A unavailable: gone"]);
    }

    #[test]
    fn engine_types_seen_once_stay_with_zero_load() {
        let mut seen = BTreeSet::new();
        let first = stable_engine_loads(
            &mut seen,
            &[("3D".to_owned(), 40.0), ("VideoDecode".to_owned(), 10.0)],
        );
        assert_eq!(
            first,
            [("3D".to_owned(), 40.0), ("VideoDecode".to_owned(), 10.0)]
        );

        // VideoDecode's counter instances vanished with the process that used it.
        let second = stable_engine_loads(&mut seen, &[("3D".to_owned(), 35.0)]);
        assert_eq!(
            second,
            [("3D".to_owned(), 35.0), ("VideoDecode".to_owned(), 0.0)]
        );

        // A newly seen type joins the set, in name order.
        let third = stable_engine_loads(&mut seen, &[("Copy".to_owned(), 5.0)]);
        assert_eq!(
            third,
            [
                ("3D".to_owned(), 0.0),
                ("Copy".to_owned(), 5.0),
                ("VideoDecode".to_owned(), 0.0)
            ]
        );
    }

    #[test]
    fn engine_ids_are_valid_sensor_ids() {
        assert_eq!(engine_id("3D"), "3d");
        assert_eq!(engine_id("VideoDecode"), "videodecode");
        assert_eq!(engine_id("Video Codec 1"), "video_codec_1");
    }

    #[test]
    fn every_adapter_gets_a_group() {
        let mut c = GpuCollector::new();
        if let Err(err) = c.discover() {
            assert!(
                err.to_string().contains("no hardware GPU found"),
                "unexpected discovery failure: {err}"
            );
            return;
        }
        let mut out = Output::default();
        c.collect(&mut out);
        let groups = out.groups();
        assert!(!groups.is_empty());
        let indices: Vec<usize> = groups
            .iter()
            .map(|g| {
                g.id.strip_prefix("gpu")
                    .and_then(|n| n.parse().ok())
                    .unwrap_or_else(|| panic!("unexpected group id {:?}", g.id))
            })
            .collect();
        assert!(
            indices.is_sorted_by(|a, b| a < b),
            "ids not in DXGI order: {indices:?}"
        );
        for group in groups {
            assert_eq!(group.kind, GroupKind::Gpu);
            assert!(
                group.sensor("load/total").is_some(),
                "{}: no load",
                group.id
            );
            assert!(group.sensor("load").is_none(), "{}: leaf `load`", group.id);
            assert!(
                group.sensor("power").is_none(),
                "{}: leaf `power`",
                group.id
            );
            assert!(
                group.sensor("backend").is_some(),
                "{}: no backend",
                group.id
            );
            assert!(
                group.sensor("memory/dedicated_total").is_some(),
                "{}: no dedicated memory total",
                group.id
            );
        }
    }

    #[test]
    fn rediscovery_keeps_open_adapters() {
        let mut c = GpuCollector::new();
        if c.discover().is_err() {
            return;
        }
        let before: Vec<*const WindowsGpu> = c.adapters.iter().map(|a| &raw const a.gpu).collect();
        c.discover().expect("adapters did not change");
        let after: Vec<*const WindowsGpu> = c.adapters.iter().map(|a| &raw const a.gpu).collect();
        assert_eq!(before, after, "adapters were reopened");
    }
}
