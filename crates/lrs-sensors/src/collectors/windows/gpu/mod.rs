mod adapter;
mod counters;
mod d3dkmt;
mod nvidia;
mod values;

use std::collections::BTreeSet;
use std::fmt;
use std::time::Duration;

use crate::collector::{Collector, CollectorError, Offer, Output};
use crate::model::{Group, GroupKind, Kind};
use adapter::{LuidKey, WindowsGpu};
use nvidia::NvidiaGpus;
use values::{GpuValues, merge};

/// The id and name of the power in watts, which only NVML has.
const WATTS: (&str, &str) = ("power/draw", "Power draw");

/// Every hardware adapter, as group `gpu{N}` with N its DXGI enumeration index. An adapter
/// that fails to open leaves a gap, so the others keep their ids.
#[derive(Default)]
pub struct GpuCollector {
    use_nvml: bool,
    adapters: Vec<Adapter>,
    /// Kept across rediscoveries once loaded.
    nvml: Option<Box<NvidiaGpus>>,
    /// Includes adapters that failed to open, to tell whether the set changed.
    luids: Vec<LuidKey>,
    notes: Vec<String>,
}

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

fn group_id(index: usize) -> String {
    format!("gpu{index}")
}

/// A type seen before but absent from `current` reads 0: counter instances come and go
/// with the processes using them.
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
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Loads NVML for the power draw in watts. Off by default: it costs about 20 MB.
    #[must_use]
    pub fn with_power_watts(mut self, enabled: bool) -> Self {
        self.use_nvml = enabled;
        self
    }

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
        // Failed adapters are remembered too; they are retried when the set changes.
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

struct Adapter {
    id: String,
    gpu: WindowsGpu,
    nvml_index: Option<u32>,
    /// Every engine type reported since opening, so their sensors stay.
    engine_types: BTreeSet<String>,
}

/// D3DKMT reports no PCI domain; consumer machines have only one.
pub(crate) fn match_nvml(adapter: Option<(u32, u32)>, nvml: &[(u32, u32)]) -> Option<usize> {
    let adapter = adapter?;
    nvml.iter().position(|&location| location == adapter)
}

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
    fn may_provide(&self, id: &str) -> bool {
        id.strip_prefix("gpu")
            .and_then(|rest| rest.split_once('/'))
            .is_some_and(|(index, _)| {
                !index.is_empty() && index.bytes().all(|b| b.is_ascii_digit())
            })
    }

    fn name(&self) -> &'static str {
        "gpu"
    }

    fn variant(&self) -> &str {
        if self.use_nvml { "watts" } else { "" }
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        // Reopening is expensive and would reset the load counters.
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
            // An index is only assigned while NVML is loaded, and it stays loaded.
            let has_nvml = adapter.nvml_index.is_some();
            let engines =
                stable_engine_loads(&mut adapter.engine_types, &adapter.gpu.engine_loads());

            let group = out.group(id.clone(), GroupKind::Gpu, adapter.gpu.name());
            write_group(group, &adapter.gpu, has_nvml, &values, &engines);
            if let Some(offer) = watts_offer(id, adapter.gpu.is_nvidia(), self.use_nvml) {
                out.offer(offer);
            }
        }
    }
}

/// With NVML on, the sensor is there, or a note says why not.
fn watts_offer(group: &str, is_nvidia: bool, use_nvml: bool) -> Option<Offer> {
    (is_nvidia && !use_nvml).then(|| Offer {
        group: group.to_owned(),
        sensor: WATTS.0.to_owned(),
        name: WATTS.1.to_owned(),
        kind: Kind::Power,
        megabytes: 20,
    })
}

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
        // Engine types differing only in case or punctuation would collide.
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
            WATTS.0,
            WATTS.1,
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

        let second = stable_engine_loads(&mut seen, &[("3D".to_owned(), 35.0)]);
        assert_eq!(
            second,
            [("3D".to_owned(), 35.0), ("VideoDecode".to_owned(), 0.0)]
        );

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

    #[test]
    fn only_nvidia_offers_watts() {
        let offer = watts_offer("gpu1", true, false).unwrap();
        assert_eq!((&*offer.group, offer.kind), ("gpu1", Kind::Power));
        // The theme loads NVML for exactly this id.
        let id = format!("{}/{}", offer.group, offer.sensor);
        assert!(crate::needs_gpu_watts([&*id].into_iter()));
        assert_eq!(watts_offer("gpu1", false, false), None);
        assert_eq!(watts_offer("gpu1", true, true), None);
    }
}
