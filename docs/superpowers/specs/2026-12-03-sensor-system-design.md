# lrs-sensors: extensible sensor system — design

Date: 2026-12-03. Project: lil-rusty-screen (Rust Cargo workspace: `lrs-sensors`, `lrs-lcd`, binary `lil-rusty-screen`).

## Why

lil-rusty-screen shows the state of the computer on an external USB display (Turing Smart Screen and similar). The current goal is to collect everything that can realistically be read from the machine (more than Task Manager shows) and see what we get. For now `main` prints it to the console; later the same data feeds the display through themes.

The key requirement: **adding a new sensor or a new kind of device must be painless.** A new sensor is one line in its collector. A new kind of device is a new collector plus one registration line. Nothing else changes.

When there are several devices of one kind (GPUs, disks, volumes, network adapters), the full set of data is reported for each of them.

## Goals

- One data model, "group (device) → sensors", the same for every kind of device.
- One collector per component. Vendor- and API-specific backends live inside a collector and are invisible outside it.
- Each collector has its own interval and its own thread. Devices are discovered at runtime: USB drives, VPN adapters and the like appear and disappear on their own.
- Anything missing is not a crash: the reason goes to diagnostics and everything else keeps working.
- `main` has three modes: a live console table of all sensors, `--list` (all ids) and `--json`.
- A fake collector for tests and for developing the display without the right hardware.

## Non-goals (this round)

- Motherboard / Super I/O sensors (board fans and voltages).
- In-game FPS.
- Linux and macOS. Windows 10/11 only for now, but the model must not get in the way of other platforms.
- Value history, min/max and graphs. That is the display's and themes' job; sensors report only "now".
- Config files, themes, localized sensor names.
- Automatically restarting a crashed collector.
- Cargo features per collector (added once a heavy dependency shows up).

## Anti-goals (a failure even if everything "works")

- The program crashes because someone lacks a device, a driver or admin rights.
- Third-party library types in the public API of `lrs-sensors`.
- A slow collector (SMART, ping) delays fast ones (CPU load, audio spectrum).
- Adding a sensor requires changing code outside its collector (the model, `main`, formatting).
- Requiring a third-party program to be installed and running (LibreHardwareMonitor and the like).

## Constraints

- Latest stable Rust (currently 1.100.1; workspace sets `rust-version = "1.100"`), edition 2024, Windows. Every dependency at its latest version: `windows` is upgraded from 0.62 to 0.101 as the first step, before the architecture changes; new crates start at their latest versions (`serde` 1.0.229, `serde_json` 1.0.154, `realfft` 3.5.1).
- Professional, idiomatic Rust: use the language and std fully (traits, iterators, generics, `?`, newtypes) where they make the code better, not a simplified subset. Comments explain *why* and non-obvious invariants, not what the code says; public items have rustdoc.
- Code comments and in-code strings in English. Every `unsafe` block has a `SAFETY:` comment (`undocumented_unsafe_blocks` lint).
- License GPL-3.0-or-later. New dependencies must have a compatible license.
- Design specs and plans live in `docs/superpowers/`; the `lrs-sensors` crate-level doc comment summarizes the model, the collector trait and the dependency rule.
- Admin rights are optional: without them some sensors may be unavailable (SMART / NVMe health on some machines), and that is a normal state.

## Approaches considered

1. **Typed structs per component** (`CpuReading`, `Vec<GpuReading>`… and a `Snapshot` aggregating them). The compiler checks every field, but every new reading means changing a struct and `main`. Rejected: it fails the key requirement.
2. **Sensor catalog (a "group → sensors" tree with a generic value)** plus **collectors behind a trait**. Additions stay local, `main` and the display treat every sensor the same way, and themes can later refer to a sensor by id. Cost: values are not statically typed. **Chosen.**
3. **A common trait with typed data exposed outside.** Combines the downsides of both. Rejected.

Collectors are trait objects because their list is open and will grow. Backends inside a collector stay `enum`s, as with the GPU today: that set is closed and fully ours.

## Data model (public API)

```rust
pub struct Group {
    pub id: String,        // stable: "cpu", "gpu0", "disk:<serial>", "net:<guid>"
    pub kind: GroupKind,   // Cpu, Gpu, Memory, Disk, Volume, Network, System, Processes, Media, Audio, Ping
    pub name: String,      // human-readable: "NVIDIA GeForce RTX 3060"
    pub sensors: Vec<Sensor>,
}

pub struct Sensor {
    pub id: String,           // unique within the group, segments separated by '/': "temp/package", "load/thread3"
    pub name: String,         // "CPU package temperature"
    pub kind: Kind,
    pub value: Option<Value>, // None = the sensor exists but has no value yet (first sample, transient failure)
}

pub enum Value { Number(f64), Text(String), Series(Vec<f32>) }
```

A sensor's full address is `<group.id>/<sensor.id>`, e.g. `gpu0/temp/core`. Ids use lowercase ASCII `[a-z0-9_.:-]`, with segments separated by `/`.

`Kind` defines the unit. Numbers are always in base units; formatting is the consumer's job:

| Kind | Unit |
|---|---|
| Load | % (0–100) |
| Temperature | °C |
| Clock | MHz |
| TransferRate | MT/s (memory speed: 3200 for DDR4-3200) |
| Power | W |
| Data | bytes |
| Throughput | bytes/s |
| Fan | RPM |
| Duration | seconds (uptime, track position) |
| Latency | milliseconds |
| Count | items |
| Ratio | % for things that are not load (disk wear, battery charge, Wi-Fi signal, volume) |
| Text | none (`Value::Text`) |
| Spectrum | `Value::Series`: band amplitudes 0.0–1.0 |

`Kind` and `GroupKind` are `#[non_exhaustive]` so new variants do not break other code.

Static data (model, core count, IP, memory type) are ordinary `Text` or `Count` sensors. There is no separate mechanism for them.

Helpers let a collector add a sensor in one line:
```rust
g.number("temp/package", "CPU package temperature", Kind::Temperature, Some(54.0));
g.text("ip/v4", "IPv4", Some(addr));
g.series("bands", "Spectrum", Kind::Spectrum, Some(bands));
```

## Collector

```rust
pub trait Collector: Send {
    fn name(&self) -> &'static str;                       // "cpu", "disk-io"
    fn interval(&self) -> Duration;                       // how often collect runs
    fn discover_interval(&self) -> Option<Duration> { Some(Duration::from_secs(5)) } // None = discover once
    fn discover(&mut self) -> Result<(), CollectorError>; // find devices / open APIs
    fn collect(&mut self, out: &mut Output);              // read and publish groups + notes
}
```

- `Output` holds this collector's groups and diagnostic notes (e.g. "Samsung SSD 990 PRO: SMART data needs admin rights"). The runtime attributes them to the collector, so the text does not repeat its name.
- `CollectorError` is our own type: a message string and an optional source (`Box<dyn Error + Send + Sync>`). Third-party errors are converted into it inside the collector.
- If `discover` fails, the collector is inactive and the error shows in diagnostics. It is retried after `discover_interval` (e.g. the driver got installed or restarted).
- The interval is per collector. A device with fast and slow data gets two collectors (`disk-io` every 1 s, `disk-health` every 60 s).
- The trait is public: outside code can add its own collectors (such as the fake one).

## Runtime

```rust
let sensors = Sensors::start(lrs_sensors::default_collectors(&options)); // or any Vec<Box<dyn Collector>>
let snap: Snapshot = sensors.snapshot(); // groups: Vec<Group>, diagnostics: Vec<Diagnostic>
```

- Each collector runs in its own thread: `discover` when due → `collect` → publish its groups → sleep until the next tick.
- Each collector replaces only its own groups in the shared store. `snapshot()` returns a copy: groups in collector registration order, and within a collector in its own order.
- `discover` and `collect` are wrapped in `catch_unwind`. After a panic the collector is marked failed with the panic message in diagnostics and is not called again.
- `Diagnostic { collector: &'static str, message: String }` covers `discover` failures, notes from `collect`, and panics.
- Dropping `Sensors` stops the threads (stop flag + `join`).
- `Options` for the built-in collectors: `ping_target: Option<String>` (the ping collector is registered only when a target is set) and `gpu_power_watts: bool` (loads NVML for the GPU power in watts; off by default because it costs about 20 MB of memory).

## Dependency policy

1. **Rust crates** are compiled in. Their types never leave their collector; their licenses must be compatible with the GPL.
2. **Components on the user's system** (such as `nvml.dll`, shipped with the NVIDIA driver) are loaded at runtime. If missing, a clear reason goes to diagnostics, and a fallback path is used where one exists (NVML → D3DKMT).
3. **Windows APIs** (PDH, D3DKMT, DXGI, IP Helper, WLAN, WASAPI, SMTC, storage IOCTLs) are the primary path and preferred first.
4. Third-party programs are never used as a data source.

## Built-in collectors

Intervals are indicative. Sources are suggestions; the builder may pick another Windows API if it is more reliable.

| Collector | Interval | Groups | Sensors | Source |
|---|---|---|---|---|
| `cpu` | 1 s | `cpu` | model (Text), cores/threads (Count), total and per-logical-core load, effective clock. No temperature or power: Windows offers them only through a kernel driver | Registry (model), `GetLogicalProcessorInformationEx` (cores), PDH `Processor Information` (load, clock) |
| `memory` | 1 s | `memory` | used / available / total, commit and commit limit, cache, paged/non-paged pool, page file; speed, DDR type, module count | `GetPerformanceInfo`, `GlobalMemoryStatusEx`, existing SMBIOS parser |
| `gpu` | 1 s | `gpu0`, `gpu1`… (all hardware adapters, integrated included) | everything in today's `GpuReading` + per-engine load (3D, Copy, VideoDecode, VideoEncode…), shared memory | The Windows path (D3DKMT + PDH: engines, shared memory, VRAM) for every adapter. For NVIDIA, with `gpu_power_watts` set, NVML on top: its values win where both sources report the same thing (power, clocks, temperature). NVML ↔ DXGI matched by PCI address (D3DKMT `KMTQAITYPE_ADAPTERADDRESS` ↔ NVML `pci_info`); if matching fails, Windows path only plus a diagnostic note |
| `disk-io` | 1 s | `disk:<id>` per physical disk | model, active time %, read/write bytes/s, average response time | PDH `PhysicalDisk(*)` |
| `volume` | 10 s | `vol:<letter>` | label, file system, used/total, free | `GetDiskFreeSpaceExW`, `GetVolumeInformationW` |
| `disk-health` | 60 s | the same `disk:<id>` as `disk-io` | temperature, wear % (NVMe), bytes written, overall status | `IOCTL_STORAGE_QUERY_PROPERTY` (temperature, NVMe health log) |
| `network` | 1 s | `net:<guid>` per active adapter (loopback excluded) | name, receive/send bytes/s, total received/sent, link speed, IPv4/IPv6 | `GetIfTable2`, `GetAdaptersAddresses` |
| `wifi` | 5 s | the same `net:<guid>` for Wi-Fi adapters | SSID, signal % | WLAN API (`wlanapi`) |
| `system` | 5 s | `system` | computer name, OS version, uptime, processes/threads/handles, battery % and state (if present) | Win32, PDH `System`, `GetSystemPowerStatus` |
| `processes` | 2 s | `processes` | top 5 by CPU and top 5 by RAM: `top_cpu/1/name`, `top_cpu/1/load`, `top_ram/1/name`, `top_ram/1/used` … RAM is the private working set, without the "Memory Compression" system process | `NtQuerySystemInformation` (`SystemProcessInformation`) |
| `ping` | 5 s | `ping` | target (Text), latency, loss over the last N attempts | `IcmpSendEcho` (no admin needed) |
| `media` | 1 s | `media` | app, artist, title, playback state, position/duration, system volume | SMTC (`GlobalSystemMediaTransportControlsSessionManager`), `IAudioEndpointVolume` |
| `audio-spectrum` | ~33 ms | `audio` | `bands` (Spectrum, 32 log-spaced bands), level (Ratio) | WASAPI loopback on the default output device + FFT (`realfft` or similar) |

Notes:
- When collectors share a group (`disk-io`/`disk-health`, `network`/`wifi`), the group has a **primary** collector (`disk-io`, `network`). Only the primary creates the group, sets its name and kind, and decides whether it is alive. The secondary collector only adds sensors to groups the primary currently has. Its sensors for a group the primary does not have (disk unplugged, primary failed) are left out of the snapshot.
- Group ids must be stable across rescans: use a hardware identity (disk serial, interface GUID, GPU LUID or PCI address). Use an ordinal only when nothing else exists (`gpu0..` in DXGI order is acceptable for GPUs).
- Audio capture runs continuously in its own thread; `collect` takes the latest spectrum. When nothing is playing, bands are zero, not `None`.

## `main`

- Default: a live table refreshed once per second — groups as headings, sensors below as `name  value unit`, and an "Unavailable" block with diagnostics at the bottom. Redraw the whole screen (clear + cursor home), since the number of lines can change. The spectrum is shown as a row of `▁▂▃▄▅▆▇█`.
- `--list`: after 3 s of warm-up (two samples of every rate, `processes` included), prints every full id with its kind and current value once, then exits.
- `--json`: prints one snapshot as JSON and exits. Debug only for now: serde's default layout, not a contract; a stable versioned format comes with themes. The model derives `serde::Serialize` behind a `serde` feature of `lrs-sensors`; `serde_json` is a dependency of `main` only.
- `--ping <host>` enables the ping collector; `--gpu-power` sets `gpu_power_watts`.
- Arguments are parsed by hand, no clap.
- Value formatting by `Kind` (bytes → GB, bytes/s → MB/s, MHz → GHz) is a function in `main` with unit tests, like today's `format_status`.

## Migration from the current code

- `Cpu`, `Gpu`, `Memory` and their `*Reading` structs become the `cpu`, `gpu`, `memory` collectors. The public typed structs are removed.
- Internal modules are reused as they are: `pdh`, `cpu/clock`, `gpu/nvidia`, `gpu/{d3dkmt,counters}`, `memory/smbios`.
- Layout: the collectors that use Windows, with their shared helpers (`pdh`, `registry`, `storage`), are under `collectors/windows/`; the model, the collector trait, the runtime and `collectors::fake` are platform-independent.
- `GpuError` and other errors carrying third-party types leave the public API.
- `examples/gpu_backends.rs` is rewritten (comparing GPU backends through the collector) or removed.
- The `lib.rs` doc comment describes the model, the collector trait and the dependency rule.
- A public fake collector `collectors::fake` reports made-up, smoothly changing values of every kind, `Series` included.

## Left to the builder

- Exact PDH counter names.
- How to match an NVML device to a DXGI adapter (PCI bus id, or name/order as a fallback).
- Store layout (one shared `RwLock` or a slot per collector), the shape of `Output`, exact sensor ids and labels.
- FFT crate, window size, smoothing and band normalization.
- Whether the storage temperature / SMART IOCTLs need admin rights. Without them: a diagnostic note.
- Implementation order. A sensible one: `windows` upgrade, then the model and runtime, then porting `cpu`/`memory`/`gpu` and `main`, then the remaining collectors one at a time.
