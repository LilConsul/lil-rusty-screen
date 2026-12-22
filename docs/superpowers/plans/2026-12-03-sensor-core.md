# Sensor System Core Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Replace the typed `Cpu`/`Gpu`/`Memory` API of `lrs-sensors` with the extensible "group → sensors" catalog, collectors behind a trait and a threaded runtime, then port CPU, memory and GPU onto it and rewrite `main` to print whatever the catalog holds.

**Architecture:** `lrs-sensors` exposes a data model (`Group`, `Sensor`, `Kind`, `Value`), a `Collector` trait and a `Sensors` runtime that runs each collector on its own thread and merges their groups into a `Snapshot`. Vendor/API backends stay private inside each collector. `main` only knows the model.

**Tech Stack:** Rust 1.100 (edition 2024), `windows` 0.101, `sysinfo` 0.40.5, `nvml-wrapper` 0.13.0, `serde` 1.0.229 (optional feature), `serde_json` 1.0.154 (binary only).

**Spec:** `docs/superpowers/specs/2026-12-03-sensor-system-design.md`

This is plan 1 of 3. Plan 2: `disk-io`, `volume`, `disk-health`, `network`, `wifi`, `system`, `processes`, `ping` (incl. primary/secondary shared groups and `--ping`). Plan 3: `media`, `audio-spectrum`.

## Global Constraints

- Latest stable Rust: workspace `rust-version = "1.100"`, edition 2024; every dependency at its latest version.
- Windows 10/11 only.
- Code comments and in-code strings in English; every `unsafe` block has a `// SAFETY:` comment.
- No third-party type in the public API of `lrs-sensors` (no `windows::core::Error`, `NvmlError`, `sysinfo` types).
- Admin rights and the PawnIO driver are optional: their absence is a diagnostic, never an error that stops a collector.
- Ids: lowercase ASCII `[a-z0-9_.:-]`, segments separated by `/`; full address `<group.id>/<sensor.id>`.
- Numbers in base units per the spec's `Kind` table (%, °C, MHz, MT/s, W, bytes, bytes/s, RPM, s, ms, count).
- Professional, idiomatic Rust: use the language and std fully where it improves the code; no beginner-style simplification. Comments explain *why* and non-obvious invariants; every public item has rustdoc.
- `cargo test --workspace` and `cargo clippy --workspace --all-targets` stay clean after every task.
- Commit messages carry no attribution lines.

## Review Focus

1. Non-finite numbers (PDH can return NaN/inf) must show as "no value", not "NaN" → `Group::number` maps non-finite to `None` (Task 2 test `non_finite_numbers_become_none`).
2. A collector that panics (e.g. a driver call blowing up) must not take down the others → Task 4 test `panic_is_isolated`.
3. After hours of uptime the 32-bit RAPL energy counter wraps; power must not go negative or huge → Task 7 test `package_watts_survives_counter_wrap`.
4. First-sample sensors without a value (load before the second sample) must print `--`, keeping the layout → Task 6 test `missing_value_prints_dashes`.
5. A machine without PawnIO / admin rights must still get CPU load, clock and model → Task 7 test `discover_succeeds_without_temperature_sensor`.

---

> Before Task 1: the working tree has uncommitted WIP on `denys/feat/initial-structure`. Commit or stash it first so each task's commit holds only that task.

### Task 1: Toolchain floor and `windows` 0.101

**Files:**
- Modify: `Cargo.toml` (workspace `rust-version`, `windows = "0.101"`)
- Modify: `crates/*/Cargo.toml` (`rust-version.workspace = true`)
- Modify: whatever `crates/lrs-sensors/src/**` code breaks on the new `windows` API

**Interfaces:**
- Consumes: nothing.
- Produces: the same public API as today, building on `windows` 0.101.

- [ ] **Step 1:** Add `rust-version = "1.100"` to `[workspace.package]`, `rust-version.workspace = true` to all three crates, bump `windows` to `"0.101"` keeping the same feature list (rename features if 0.101 renamed them).
- [ ] **Step 2:** Run `cargo build --workspace --all-targets`. Expected: compile errors from API changes (or none).
- [ ] **Step 3:** Fix each error in place, keeping behavior identical and every `SAFETY:` comment accurate for the new signatures.
- [ ] **Step 4:** Run `cargo test --workspace` and `cargo clippy --workspace --all-targets`. Expected: all existing tests pass, no new warnings.
- [ ] **Step 5:** Run `cargo run -p lil-rusty-screen` for ~5 s. Expected: the same three lines (CPU/RAM/GPU) as before the upgrade, with values.
- [ ] **Step 6: Commit** `git commit -am "Upgrade windows to 0.101 and pin rust-version 1.100"`

### Task 2: Data model

**Files:**
- Create: `crates/lrs-sensors/src/model.rs` (with `#[cfg(test)] mod tests`)
- Modify: `crates/lrs-sensors/src/lib.rs` (`mod model; pub use model::*;`)
- Modify: `crates/lrs-sensors/Cargo.toml` (`serde = { workspace = true, optional = true }`, `[features] serde = ["dep:serde"]`), root `Cargo.toml` (`serde = { version = "1.0.229", features = ["derive"] }`, `serde_json = "1.0.154"` in workspace deps)

**Interfaces:**
- Produces:
  - `pub struct Group { pub id: String, pub kind: GroupKind, pub name: String, pub sensors: Vec<Sensor> }`
  - `impl Group { pub fn new(id: impl Into<String>, kind: GroupKind, name: impl Into<String>) -> Self; pub fn number(&mut self, id: &str, name: &str, kind: Kind, value: Option<f64>); pub fn text(&mut self, id: &str, name: &str, value: Option<String>); pub fn series(&mut self, id: &str, name: &str, kind: Kind, value: Option<Vec<f32>>); pub fn sensor(&self, id: &str) -> Option<&Sensor> }`
  - `pub struct Sensor { pub id: String, pub name: String, pub kind: Kind, pub value: Option<Value> }`
  - `#[non_exhaustive] pub enum GroupKind { Cpu, Gpu, Memory, Disk, Volume, Network, System, Processes, Media, Audio, Ping }`
  - `#[non_exhaustive] pub enum Kind { Load, Temperature, Clock, TransferRate, Power, Data, Throughput, Fan, Duration, Latency, Count, Ratio, Text, Spectrum }` with `pub fn unit(self) -> &'static str`
  - `pub enum Value { Number(f64), Text(String), Series(Vec<f32>) }`
  - `pub fn is_valid_id(id: &str) -> bool`
  - All of the above: `Debug, Clone, PartialEq`; enums also `Copy, Eq` where possible; `#[cfg_attr(feature = "serde", derive(serde::Serialize))]`.

- [ ] **Step 1: Write the failing tests** in `model.rs`:

```rust
#[test]
fn helpers_append_sensors_in_order() {
    let mut g = Group::new("cpu", GroupKind::Cpu, "Test CPU");
    g.number("load/total", "Total load", Kind::Load, Some(12.5));
    g.text("model", "Model", Some("X".into()));
    g.series("bands", "Spectrum", Kind::Spectrum, Some(vec![0.5]));
    let ids: Vec<_> = g.sensors.iter().map(|s| s.id.as_str()).collect();
    assert_eq!(ids, ["load/total", "model", "bands"]);
    assert_eq!(g.sensor("model").unwrap().kind, Kind::Text);
    assert_eq!(g.sensor("load/total").unwrap().value, Some(Value::Number(12.5)));
}

#[test]
fn non_finite_numbers_become_none() {
    let mut g = Group::new("gpu0", GroupKind::Gpu, "GPU");
    g.number("load", "Load", Kind::Load, Some(f64::NAN));
    g.number("power", "Power", Kind::Power, Some(f64::INFINITY));
    assert!(g.sensors.iter().all(|s| s.value.is_none()));
}

#[test]
fn ids_are_validated() {
    assert!(is_valid_id("temp/core3"));
    assert!(is_valid_id("disk:abc_1.2-x"));
    assert!(!is_valid_id(""));
    assert!(!is_valid_id("Temp"));
    assert!(!is_valid_id("a//b"));
    assert!(!is_valid_id("/a"));
    assert!(!is_valid_id("a b"));
}

#[test]
#[should_panic]
#[cfg(debug_assertions)]
fn duplicate_sensor_id_panics_in_debug() {
    let mut g = Group::new("cpu", GroupKind::Cpu, "CPU");
    g.number("load", "Load", Kind::Load, None);
    g.number("load", "Load", Kind::Load, None);
}

#[test]
fn units_follow_the_spec() {
    assert_eq!(Kind::Temperature.unit(), "°C");
    assert_eq!(Kind::TransferRate.unit(), "MT/s");
    assert_eq!(Kind::Throughput.unit(), "B/s");
    assert_eq!(Kind::Text.unit(), "");
}
```

- [ ] **Step 2:** Run `cargo test -p lrs-sensors model::`. Expected: FAIL (types not defined).
- [ ] **Step 3:** Implement the types in `model.rs`. Helpers `debug_assert!` that the id is valid and not already in the group. Units: Load/Ratio `%`, Temperature `°C`, Clock `MHz`, TransferRate `MT/s`, Power `W`, Data `B`, Throughput `B/s`, Fan `RPM`, Duration `s`, Latency `ms`, Count/Text/Spectrum `""`.
- [ ] **Step 4:** Run `cargo test -p lrs-sensors model::` and `cargo build -p lrs-sensors --features serde`. Expected: PASS, builds.
- [ ] **Step 5: Commit** `git commit -m "Add sensor data model"`

### Task 3: Collector trait, output and errors

**Files:**
- Create: `crates/lrs-sensors/src/collector.rs` (with tests)
- Modify: `crates/lrs-sensors/src/lib.rs` (`mod collector; pub use collector::*;`)

**Interfaces:**
- Consumes: `Group`, `GroupKind` (Task 2).
- Produces:
  - `pub trait Collector: Send { fn name(&self) -> &'static str; fn interval(&self) -> Duration; fn discover_interval(&self) -> Option<Duration> { Some(Duration::from_secs(5)) } fn discover(&mut self) -> Result<(), CollectorError>; fn collect(&mut self, out: &mut Output); }`
  - `#[derive(Default)] pub struct Output { groups: Vec<Group>, notes: Vec<String> }` with `pub fn group(&mut self, id: impl Into<String>, kind: GroupKind, name: impl Into<String>) -> &mut Group`, `pub fn note(&mut self, message: impl Into<String>)`, `pub fn groups(&self) -> &[Group]`, `pub fn notes(&self) -> &[String]`, `pub(crate) fn into_parts(self) -> (Vec<Group>, Vec<String>)`.
  - `#[derive(Debug)] pub struct CollectorError` with `pub fn new(message: impl Into<String>) -> Self`, `pub fn with_source(message: impl Into<String>, source: impl std::error::Error + Send + Sync + 'static) -> Self`; `impl Display` prints `"{message}: {source}"` (or just the message); `impl Error` with `source()`.

- [ ] **Step 1: Write the failing tests:**

```rust
#[test]
fn output_collects_groups_and_notes() {
    let mut out = Output::default();
    out.group("gpu0", GroupKind::Gpu, "A").number("load", "Load", Kind::Load, Some(1.0));
    out.group("gpu1", GroupKind::Gpu, "B");
    out.note("fan unavailable");
    assert_eq!(out.groups().len(), 2);
    assert_eq!(out.groups()[0].sensors.len(), 1);
    assert_eq!(out.notes(), ["fan unavailable"]);
}

#[test]
fn error_display_includes_the_source() {
    let io = std::io::Error::other("driver missing");
    let err = CollectorError::with_source("cannot open PawnIO", io);
    assert_eq!(err.to_string(), "cannot open PawnIO: driver missing");
    assert!(std::error::Error::source(&err).is_some());
    assert_eq!(CollectorError::new("no GPU").to_string(), "no GPU");
}
```

- [ ] **Step 2:** Run `cargo test -p lrs-sensors collector::`. Expected: FAIL.
- [ ] **Step 3:** Implement `collector.rs` per the Interfaces block, with rustdoc on each trait method stating its contract (when the runtime calls it, what an `Err` from `discover` means).
- [ ] **Step 4:** Run `cargo test -p lrs-sensors collector::`. Expected: PASS.
- [ ] **Step 5: Commit** `git commit -m "Add Collector trait, Output and CollectorError"`

### Task 4: Runtime (`Sensors`, `Snapshot`, diagnostics)

**Files:**
- Create: `crates/lrs-sensors/src/runtime.rs` (with tests)
- Modify: `crates/lrs-sensors/src/lib.rs` (`mod runtime; pub use runtime::{Sensors, Snapshot, Diagnostic};`)

**Interfaces:**
- Consumes: `Collector`, `Output`, `CollectorError` (Task 3); `Group` (Task 2).
- Produces:
  - `pub struct Sensors` with `pub fn start(collectors: Vec<Box<dyn Collector>>) -> Self` and `pub fn snapshot(&self) -> Snapshot`; `impl Drop` stops and joins all threads.
  - `#[derive(Debug, Clone, Default, PartialEq)] pub struct Snapshot { pub groups: Vec<Group>, pub diagnostics: Vec<Diagnostic> }` (serde-derivable like the model).
  - `#[derive(Debug, Clone, PartialEq)] pub struct Diagnostic { pub collector: &'static str, pub message: String }`.

Behavior:
- One slot per collector (`Arc<Mutex<Slot>>`) holding its last groups, last notes and status `Pending | Active | Inactive(String) | Panicked(String)`; `snapshot()` walks slots in registration order.
- Thread loop: run `discover` first and then again every `discover_interval()` (never again if `None`); an `Err` sets `Inactive(err.to_string())` and skips `collect` until a later `discover` succeeds (which clears groups from before). While active, `collect` runs every `interval()`; the next tick is scheduled from the previous one, or from now if behind.
- Stop signal: a `std::sync::mpsc` channel per thread; the thread waits with `recv_timeout(until_next_tick)` and exits on `Disconnected`. `Drop` drops the senders and joins.
- `discover` and `collect` run inside `std::panic::catch_unwind(AssertUnwindSafe(..))`; on panic set `Panicked(message)` (downcast payload to `&str`/`String`, else `"unknown panic"`), clear its groups, and end the thread.
- Diagnostics: `Inactive(m)` → `m`; `Panicked(m)` → `"panicked: {m}"`; each note of the last `collect` → the note. `Pending`/`Active` add nothing.

- [ ] **Step 1: Write the failing tests** using a test-only `struct Scripted { name, interval, discover_interval, discover: Box<dyn FnMut() -> Result<(), CollectorError> + Send>, collect: Box<dyn FnMut(&mut Output) + Send> }` that implements `Collector`, plus a helper `wait_until(timeout, || cond)` polling `snapshot()` every 5 ms:
  - `groups_follow_registration_order`: collectors "a" (emits group `a`) and "b" (emits `b1`, `b2`), interval 10 ms → eventually `groups` ids == `["a", "b1", "b2"]`.
  - `discover_error_is_a_diagnostic_and_is_retried`: first `discover` returns `Err(CollectorError::new("no driver"))`, later ones `Ok`; `discover_interval` 20 ms → first `diagnostics == [Diagnostic { collector: "s", message: "no driver" }]` and no groups; eventually its group appears and diagnostics are empty.
  - `notes_become_diagnostics`: `collect` calls `out.note("temp unavailable")` → diagnostic `{ collector, "temp unavailable" }`.
  - `panic_is_isolated`: collector "bad" panics in `collect` with `"boom"`, collector "good" increments a counter in its group every 10 ms → eventually diagnostics contain `"panicked: boom"` for "bad", and "good"'s value keeps rising afterwards (read twice 100 ms apart, second > first).
  - `slow_collector_does_not_block_fast_one`: "slow" sleeps 500 ms in `collect`; "fast" counts every 10 ms → within 300 ms of start, "fast" count ≥ 5.
  - `drop_stops_threads_promptly`: a collector with `interval` 10 s → `drop(sensors)` returns in < 200 ms.
- [ ] **Step 2:** Run `cargo test -p lrs-sensors runtime::`. Expected: FAIL.
- [ ] **Step 3:** Implement `runtime.rs` per the behavior above.
- [ ] **Step 4:** Run `cargo test -p lrs-sensors runtime::` three times in a row. Expected: PASS every time (no flaky timing).
- [ ] **Step 5: Commit** `git commit -m "Add threaded Sensors runtime with diagnostics"`

### Task 5: Fake collector, `Options`, `default_collectors` and crate docs

**Files:**
- Create: `crates/lrs-sensors/src/collectors/mod.rs`, `crates/lrs-sensors/src/collectors/fake.rs` (with tests)
- Modify: `crates/lrs-sensors/src/lib.rs` (crate doc rewrite, `pub mod collectors;`, `Options`, `default_collectors`)
- Modify: `crates/lrs-sensors/Cargo.toml` `description` (drop the "CPU, RAM, GPU and Intel CPU temperature" list; say "extensible hardware sensor catalog")

**Interfaces:**
- Consumes: Tasks 2–4.
- Produces:
  - `pub struct collectors::fake::Fake` with `pub fn new() -> Self` (implements `Collector`, name `"fake"`, interval 1 s, `discover_interval` `None`).
  - `#[derive(Debug, Clone, Default)] pub struct Options {}` (fields arrive in plan 2: `ping_target`).
  - `pub fn default_collectors(options: &Options) -> Vec<Box<dyn Collector>>` — empty for now; Tasks 7–9 each push their collector.
  - `pub(crate) const ALL_KINDS: [Kind; 14]` in `model.rs` (used by fake tests).

- [ ] **Step 1: Write the failing tests** in `fake.rs`:
  - `fake_covers_every_kind`: after `discover` + 3× `collect`, the union of sensor kinds across groups ⊇ `ALL_KINDS`.
  - `fake_values_stay_in_range`: over 100 `collect` calls, every `Load`/`Ratio` number is within 0..=100, every `Spectrum` value within 0.0..=1.0, and at least one sensor has `value: None`.
  - `fake_groups_are_stable`: group ids are identical across calls (`fake-cpu`, `fake-gpu0`, `fake-gpu1`, `fake-audio`).
- [ ] **Step 2:** Run `cargo test -p lrs-sensors fake::`. Expected: FAIL.
- [ ] **Step 3:** Implement `Fake` with a tick counter and `sin`-based smooth values; two GPU groups show multi-instance; a 32-band `Series`; a `Text` sensor; one sensor always `None`.
- [ ] **Step 4:** Rewrite the `lib.rs` crate doc: the model (group → sensors, ids, kinds/units), the `Collector` trait, the runtime, the dependency rule (third-party types stay inside their collector; runtime-loaded system components become diagnostics), and a link to the spec path. Add `#![warn(missing_docs)]` to `lrs-sensors` and document every public item it flags. Run `cargo test -p lrs-sensors` and `cargo doc -p lrs-sensors --no-deps`. Expected: PASS, no doc warnings.
- [ ] **Step 5: Commit** `git commit -m "Add fake collector, Options and default_collectors"`

### Task 6: New `main`: live table, `--list`, `--json`, `--fake`

**Files:**
- Modify: `crates/lil-rusty-screen/src/main.rs` (replace contents)
- Create: `crates/lil-rusty-screen/src/format.rs` (value formatting + rendering, with tests)
- Create: `crates/lil-rusty-screen/src/args.rs` (with tests)
- Modify: `crates/lil-rusty-screen/Cargo.toml` (`lrs-sensors = { workspace = true, features = ["serde"] }`, `serde_json.workspace = true`)
- Modify: `README.md` (usage: modes and flags)

**Interfaces:**
- Consumes: `Sensors`, `Snapshot`, `Diagnostic`, `Group`, `Sensor`, `Kind`, `Value`, `Options`, `default_collectors`, `collectors::fake::Fake`.
- Produces (binary-internal):
  - `args::parse(args: impl IntoIterator<Item = String>) -> Result<Args, String>`; `pub struct Args { pub mode: Mode, pub fake: bool }`; `pub enum Mode { Live, List, Json }`.
  - `format::value(kind: Kind, value: Option<&Value>) -> String`, `format::table(snapshot: &Snapshot) -> Vec<String>`, `format::list(snapshot: &Snapshot) -> Vec<String>`.

Decision (not in spec, my call): `--fake` runs the fake collector instead of the real ones, for working on output without hardware.

- [ ] **Step 1: Write the failing tests:**

```rust
// args.rs
#[test] fn no_args_is_live() { assert_eq!(parse(Vec::<String>::new()).unwrap(), Args { mode: Mode::Live, fake: false }); }
#[test] fn list_and_fake() { assert_eq!(parse(["--list".into(), "--fake".into()]).unwrap(), Args { mode: Mode::List, fake: true }); }
#[test] fn json() { assert_eq!(parse(["--json".into()]).unwrap().mode, Mode::Json); }
#[test] fn unknown_flag_is_an_error() { assert!(parse(["--nope".into()]).unwrap_err().contains("--nope")); }
#[test] fn two_modes_is_an_error() { assert!(parse(["--list".into(), "--json".into()]).is_err()); }

// format.rs
const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
#[test] fn formats_by_kind() {
    let n = |x: f64| Value::Number(x);
    assert_eq!(value(Kind::Load, Some(&n(23.44))), "23.4 %");
    assert_eq!(value(Kind::Temperature, Some(&n(54.0))), "54 °C");
    assert_eq!(value(Kind::Clock, Some(&n(4450.0))), "4.45 GHz");
    assert_eq!(value(Kind::Clock, Some(&n(810.0))), "810 MHz");
    assert_eq!(value(Kind::TransferRate, Some(&n(3200.0))), "3200 MT/s");
    assert_eq!(value(Kind::Power, Some(&n(38.25))), "38.3 W");
    assert_eq!(value(Kind::Data, Some(&n(8.0 * GIB))), "8.0 GB");
    assert_eq!(value(Kind::Data, Some(&n(512.0 * 1024.0 * 1024.0))), "512 MB");
    assert_eq!(value(Kind::Throughput, Some(&n(1.5 * 1024.0 * 1024.0))), "1.5 MB/s");
    assert_eq!(value(Kind::Fan, Some(&n(1146.0))), "1146 RPM");
    assert_eq!(value(Kind::Duration, Some(&n(93784.0))), "1d 02:03:04");
    assert_eq!(value(Kind::Latency, Some(&n(12.34))), "12.3 ms");
    assert_eq!(value(Kind::Count, Some(&n(8.0))), "8");
    assert_eq!(value(Kind::Text, Some(&Value::Text("DDR4".into()))), "DDR4");
    assert_eq!(value(Kind::Spectrum, Some(&Value::Series(vec![0.0, 0.5, 1.0]))), "▁▅█");
}
#[test] fn missing_value_prints_dashes() { assert_eq!(value(Kind::Load, None), "--"); }
#[test] fn table_has_headings_sensors_and_diagnostics() {
    let mut g = Group::new("cpu", GroupKind::Cpu, "Test CPU");
    g.number("load/total", "Total load", Kind::Load, Some(5.0));
    let snap = Snapshot { groups: vec![g], diagnostics: vec![Diagnostic { collector: "gpu", message: "no GPU".into() }] };
    assert_eq!(table(&snap), [
        "Test CPU [cpu]",
        "  Total load               5.0 %",
        "",
        "Unavailable:",
        "  gpu: no GPU",
    ]);
}
#[test] fn list_prints_full_ids() {
    let mut g = Group::new("gpu0", GroupKind::Gpu, "GPU");
    g.number("temp/core", "Core temperature", Kind::Temperature, Some(50.0));
    let snap = Snapshot { groups: vec![g], diagnostics: vec![] };
    assert_eq!(list(&snap), ["gpu0/temp/core  Temperature  50 °C"]);
}
```

(Sensor name column is left-aligned to 24 characters followed by a space; byte formatting uses 1024-based units, one decimal below 100, none from 100 up; Clock switches to GHz from 1000 MHz with two decimals; Spectrum maps each value to `▁▂▃▄▅▆▇█`[round(v × 7)]; Duration shows `Nd HH:MM:SS` with the day part only when ≥ 1 day; an unknown future `Kind` prints the raw number.)

- [ ] **Step 2:** Run `cargo test -p lil-rusty-screen`. Expected: FAIL.
- [ ] **Step 3:** Implement `args.rs` and `format.rs`; rewrite `main.rs`: parse args (print the error and usage, exit code 2 on failure); build collectors (`vec![Box::new(Fake::new())]` with `--fake`, else `default_collectors(&Options::default())`); `Sensors::start`; Live → every 1 s print `\x1b[2J\x1b[H` + `table()` lines; List → sleep 2 s, print `list()`, exit; Json → sleep 2 s, `serde_json::to_writer_pretty(stdout, &snapshot)`, exit.
- [ ] **Step 4:** Run `cargo test -p lil-rusty-screen`, then `cargo run -p lil-rusty-screen -- --fake --list` and `-- --fake --json`. Expected: PASS; list shows `fake-gpu0/...` and `fake-gpu1/...` lines; JSON parses (pipe into `python -m json.tool`).
- [ ] **Step 5:** Update `README.md` usage with the four invocations. **Commit** `git commit -m "Rewrite main around the sensor catalog"`

### Task 7: CPU collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/cpu/mod.rs` (`CpuCollector`), move `src/cpu/clock.rs` → `src/collectors/cpu/clock.rs`, `src/cpu/intel_temp.rs` → `src/collectors/cpu/intel_msr.rs` (extended), create `src/collectors/cpu/topology.rs`
- Delete: `crates/lrs-sensors/src/cpu/` (old public `Cpu`, `CpuReading`)
- Modify: `crates/lrs-sensors/src/lib.rs` (drop `pub mod cpu`; `default_collectors` pushes `CpuCollector`), root `Cargo.toml` `windows` features if needed (`Win32_System_Threading` for affinity)

**Interfaces:**
- Consumes: `Collector`, `Output`, `Group`, `Kind`; crate-private `pawnio::PawnIo`, `pdh::Query`.
- Produces: `pub struct collectors::cpu::CpuCollector` with `pub fn new() -> Self`; name `"cpu"`, interval 1 s, `discover_interval` `None`; one group `cpu` (`GroupKind::Cpu`, name = CPU brand).

Sensors (ids → kind): `model` Text, `cores` Count (physical), `threads` Count, `load/total` Load, `load/thread{N}` Load (logical index), `clock/effective` Clock, `temp/package` Temperature, `temp/core{N}` Temperature (physical core index), `tj_max` Temperature, `power/package` Power.

- `discover` fails only if sysinfo cannot initialize. PawnIO/MSR failure is kept and reported each `collect` as the note `"temperature and power unavailable: {err} (needs the PawnIO driver and admin rights)"`; those sensors are then absent.
- Per-core temperature: `topology::physical_cores() -> windows::core::Result<Vec<GROUP_AFFINITY>>` via `GetLogicalProcessorInformationEx(RelationProcessorCore)`; for each core pin the collector thread with `SetThreadGroupAffinity`, read MSR 0x19C, restore the original affinity afterwards.
- Package power: read MSR 0x606 once (energy unit), MSR 0x611 every `collect`, watts from the delta over elapsed time; `None` on the first sample. If the IntelMSR module refuses 0x606/0x611/0x19C, those sensors are absent and one note says which.

- [ ] **Step 1: Write the failing tests** (pure functions in `intel_msr.rs`, smoke test in `mod.rs`):

```rust
#[test] fn energy_unit_from_power_unit_msr() {
    // bits 12:8 = 14 → 1 / 2^14 J
    assert_eq!(energy_unit_joules(0x000A_0E03), 1.0 / 16384.0);
}
#[test] fn package_watts_from_energy_delta() {
    let unit = 1.0 / 16384.0;
    let w = package_watts(1000, 1000 + 16384 * 30, unit, Duration::from_secs(1));
    assert!((w - 30.0).abs() < 1e-9);
}
#[test] fn package_watts_survives_counter_wrap() {
    let unit = 1.0 / 16384.0;
    let w = package_watts(u32::MAX - 16383, 16384, unit, Duration::from_secs(2));
    assert!((w - 1.0).abs() < 1e-9);
}
#[test] fn core_temperature_from_therm_status() {
    // readout (bits 22:16) = 40, valid bit 31 set → TjMax 100 − 40
    assert_eq!(core_celsius(100, 0x8028_0000), Some(60));
    assert_eq!(core_celsius(100, 0x0028_0000), None); // reading not valid
}
// mod.rs
#[test] fn discover_succeeds_without_temperature_sensor() {
    let mut c = CpuCollector::new();
    c.discover().expect("CPU discovery must not depend on PawnIO");
    let mut out = Output::default();
    c.collect(&mut out);
    let g = &out.groups()[0];
    assert_eq!(g.id, "cpu");
    assert!(matches!(g.sensor("model").unwrap().value, Some(Value::Text(ref s)) if !s.is_empty()));
    assert!(g.sensor("load/total").is_some());
    assert!(g.sensor("threads").is_some());
    let has_temp = g.sensor("temp/package").is_some();
    let has_note = out.notes().iter().any(|n| n.contains("PawnIO"));
    assert!(has_temp || has_note, "temperature must be either present or explained");
}
```

- [ ] **Step 2:** Run `cargo test -p lrs-sensors collectors::cpu`. Expected: FAIL.
- [ ] **Step 3:** Implement `energy_unit_joules(raw: u64) -> f64`, `package_watts(prev: u32, now: u32, unit_j: f64, elapsed: Duration) -> f64` (`now.wrapping_sub(prev)`), `core_celsius(tj_max: u64, therm_status: u64) -> Option<u64>`, an `IntelMsr` struct wrapping PawnIO (`open`, `tj_max`, `package_celsius`, `core_celsius_all`, `package_energy_raw`), `topology::physical_cores`, and `CpuCollector`. Move the old `temperature_from_therm_status` tests along with it.
- [ ] **Step 4:** Run `cargo test -p lrs-sensors`, then `cargo run -p lil-rusty-screen -- --list` once normally and once from an elevated terminal. Expected: PASS; normal run shows `cpu/...` load/clock/model + an "Unavailable" note; elevated run with PawnIO shows `cpu/temp/package`, `cpu/temp/core0..`, `cpu/power/package` (the latter after the 2 s warm-up).
- [ ] **Step 5: Commit** `git commit -m "Port CPU to a collector with per-core temperature and package power"`

### Task 8: Memory collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/memory/mod.rs` (`MemoryCollector`), move `src/memory/smbios.rs` → `src/collectors/memory/smbios.rs` (extended)
- Delete: `crates/lrs-sensors/src/memory/` (old public `Memory`, `MemoryReading`)
- Modify: `crates/lrs-sensors/src/lib.rs` (drop `pub mod memory`; push `MemoryCollector`), root `Cargo.toml` `windows` features if needed (`Win32_System_ProcessStatus`)

**Interfaces:**
- Produces: `pub struct collectors::memory::MemoryCollector` with `pub fn new() -> Self`; name `"memory"`, interval 1 s, `discover_interval` `None`; group `memory` (`GroupKind::Memory`, name `"Memory"`).
- Internal: `pub(super) struct SmbiosMemory { pub speed_mts: Option<u32>, pub kind: Option<&'static str>, pub modules: u32 }`, `pub(super) fn read() -> Option<SmbiosMemory>`, pure `fn parse(raw: &[u8]) -> SmbiosMemory`.

Sensors: `used`, `available`, `total`, `commit/used`, `commit/limit`, `cache`, `pool/paged`, `pool/nonpaged` (all Data, from `GetPerformanceInfo` pages × page size and `GlobalMemoryStatusEx`); `pagefile/usage` Ratio (PDH `\Paging File(_Total)\% Usage`); `speed` TransferRate, `type` Text, `modules` Count (SMBIOS, read once in `discover`).

SMBIOS memory type (type 17, byte 0x12): 0x18 DDR3, 0x1A DDR4, 0x1B LPDDR, 0x1C LPDDR2, 0x1D LPDDR3, 0x1E LPDDR4, 0x22 DDR5, 0x23 LPDDR5; other codes → `None`.

- [ ] **Step 1: Write the failing tests** in `smbios.rs`, extending the existing `memory_device` test helper with a memory-type byte:
  - `ddr4_type_is_recognised`: two populated DDR4 (0x1A) devices → `parse(..).kind == Some("DDR4")`, `modules == 2`.
  - `ddr5_type_is_recognised`: 0x22 → `Some("DDR5")`.
  - `unknown_type_is_none`: 0x02 → `kind == None`, `modules == 1`.
  - `empty_slots_do_not_count_as_modules`: one populated + one empty (size 0) → `modules == 1`.
  - Existing speed tests keep passing through `parse(..).speed_mts`.
  - Smoke test `memory_collector_reports_totals` in `mod.rs`: after `collect`, `total` > 0, `used` ≤ `total`, `commit/limit` ≥ `total`.
- [ ] **Step 2:** Run `cargo test -p lrs-sensors collectors::memory`. Expected: FAIL.
- [ ] **Step 3:** Implement `parse`/`read` and `MemoryCollector`.
- [ ] **Step 4:** Run `cargo test -p lrs-sensors` and `cargo run -p lil-rusty-screen -- --list`. Expected: PASS; `memory/...` lines including `memory/type` and `memory/speed`.
- [ ] **Step 5: Commit** `git commit -m "Port memory to a collector with commit, pools and DDR type"`

### Task 9: GPU collector (all adapters, Windows path + NVML on top)

**Files:**
- Create: `crates/lrs-sensors/src/collectors/gpu/mod.rs` (`GpuCollector`), `collectors/gpu/values.rs` (`GpuValues` + `merge`), move `src/gpu/nvidia.rs` → `collectors/gpu/nvidia.rs`, `src/gpu/windows/{mod,d3dkmt,pdh}.rs` → `collectors/gpu/windows/`
- Delete: `crates/lrs-sensors/src/gpu/`, `crates/lrs-sensors/examples/gpu_backends.rs`
- Modify: `crates/lrs-sensors/src/lib.rs` (drop `pub mod gpu`; push `GpuCollector`)

**Interfaces:**
- Produces: `pub struct collectors::gpu::GpuCollector` with `pub fn new() -> Self`; name `"gpu"`, interval 1 s, default `discover_interval` (5 s); groups `gpu0`, `gpu1`, … in DXGI order (`GroupKind::Gpu`, name = adapter description).
- Internal:
  - `pub(crate) struct GpuValues` = today's `GpuReading` fields (`load_percent`, `temperature_c`, `fan_rpm`, `power_watts`, `power_percent`, `core_clock_mhz`, `memory_clock_mhz`, `vram_used_bytes`, `vram_total_bytes`) + `shared_used_bytes: Option<u64>`, all `Option`, `Default`.
  - `pub(crate) fn merge(windows: GpuValues, nvml: Option<GpuValues>) -> GpuValues` — per field `nvml.or(windows)`.
  - `windows::WindowsGpu::all_adapters() -> windows::core::Result<Vec<WindowsGpu>>` (replaces `main_adapter`), `WindowsGpu::pci_location(&self) -> Option<(u32, u32)>` via D3DKMT `KMTQAITYPE_ADAPTERADDRESS` (bus, device), `WindowsGpu::engine_loads(&self) -> Vec<(String, f32)>`.
  - `windows::pdh::engine_type_loads(values: &[(String, f64)], luid: LuidKey) -> Vec<(String, f32)>`: for each `engtype_<X>`, sum per engine instance over processes, take the busiest engine of that type, clamp to 100; sorted by type name.
  - `nvidia::NvidiaGpus::open() -> Result<Self, NvmlError>` (all devices), `fn find(&self, bus: u32, device: u32) -> Option<u32>` (NVML index), `fn read(&self, index: u32) -> Result<GpuValues, NvmlError>`.
  - `pub(crate) fn match_nvml(adapter: Option<(u32, u32)>, nvml: &[(u32, u32)]) -> Option<usize>`.

Sensors: `backend` Text (`"nvml+windows"` or `"windows"`), `load/total` Load, `load/engine/<type>` Load (type lowercased, non-id chars → `_`, e.g. `3d`, `videodecode`, `copy`), `temp/core` Temperature, `fan` Fan, `power/draw` Power, `power/limit_percent` Ratio, `clock/core` Clock, `clock/memory` Clock, `memory/dedicated_used`, `memory/dedicated_total`, `memory/shared_used` Data. A value the backend lacks → sensor omitted when the backend can never report it (caps say 0), `None` when it is just missing this sample.

- `discover`: enumerate adapters; `Err(CollectorError::new("no hardware GPU found"))` if none. Keep existing per-adapter state when the LUID set is unchanged. NVML open failure → note `"NVML unavailable: {err}; using Windows data only"` (only if an NVIDIA adapter exists, vendor id 0x10DE); an NVIDIA adapter with no PCI match → note naming it.
- A failing D3DKMT/NVML read for one adapter → that group's values `None` for this sample, other adapters unaffected.

- [ ] **Step 1: Write the failing tests:**
  - `values.rs` `nvml_wins_and_windows_fills_gaps`: windows `{temperature_c: 49.0, fan_rpm: 1100, shared_used_bytes: 1}`, nvml `{temperature_c: 50.0, power_watts: 24.0}` → merged temp 50.0, fan 1100, power 24.0, shared 1.
  - `values.rs` `no_nvml_means_windows_only`: `merge(w.clone(), None) == w`.
  - `mod.rs` `matches_nvml_by_bus_and_device`: `match_nvml(Some((1, 0)), &[(3, 0), (1, 0)]) == Some(1)`; `match_nvml(Some((2, 0)), &[(1, 0)]) == None`; `match_nvml(None, &[(1, 0)]) == None`.
  - `windows/pdh.rs` `engine_type_loads_take_busiest_engine_per_type`: two processes on `eng_0 engtype_3D` (30 + 20) and one on `eng_1 engtype_3D` (40), one on `eng_2 engtype_VideoDecode` (15), another LUID ignored → `[("3D", 50.0), ("VideoDecode", 15.0)]`; reuse the existing `engine(..)` test helper.
  - `windows/pdh.rs` `engine_type_load_is_clamped`: 70 + 60 on one engine → 100.0.
  - `mod.rs` smoke `every_adapter_gets_a_group`: after `discover` + `collect` on a machine with a GPU, group ids are `gpu0..` contiguous, each has `backend` and `memory/dedicated_total`.
- [ ] **Step 2:** Run `cargo test -p lrs-sensors collectors::gpu`. Expected: FAIL.
- [ ] **Step 3:** Implement per the Interfaces block; add the `\GPU Adapter Memory(*)\Shared Usage` counter next to the existing dedicated one.
- [ ] **Step 4:** Run `cargo test --workspace`, `cargo clippy --workspace --all-targets`, then `cargo run -p lil-rusty-screen` for ~10 s and `-- --list`. Expected: PASS, clean; on the RTX 3060 machine `gpu0/backend` = `nvml+windows` with engine loads and power in watts; an integrated GPU, if enabled, appears as another group with `backend` = `windows`.
- [ ] **Step 5: Commit** `git commit -m "Port GPU to a collector covering all adapters with NVML on top"`
