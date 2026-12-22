# Device Collectors Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Add the disk, volume, network, Wi-Fi, system, process and ping collectors to `lrs-sensors`, including groups shared by a primary and a secondary collector, and the `--ping <host>` flag.

**Architecture:** Each collector is one module under `crates/lrs-sensors/src/collectors/` implementing the existing `Collector` trait and registered in `default_collectors`. Pure parsing and arithmetic (instance names, NVMe health log, rates, top-N, loss window) live in free functions with unit tests; Win32 calls stay thin around them. Shared groups (`disk:<id>`, `net:<guid>`) are built by a primary collector; a secondary one publishes *extensions* through `Output::extend`, which the runtime merges into the primary's group at snapshot time.

**Tech Stack:** Rust 1.100 (edition 2024), `windows` 0.101 (PDH, Ioctl, IpHelper, WiFi, Power), `sysinfo` 0.40.5 (processes, host/OS info).

**Spec:** `docs/superpowers/specs/2026-12-03-sensor-system-design.md` (section "Built-in collectors" and its notes).

This is plan 2 of 3. Plan 1 (`2026-12-03-sensor-core.md`) is implemented: model, `Collector`/`Output`, runtime, `cpu`/`memory`/`gpu`, `main` with live/`--list`/`--json`. Plan 3: `media`, `audio-spectrum`.

## Global Constraints

- Latest stable Rust: workspace `rust-version = "1.100"`, edition 2024; every dependency at its latest version. New `windows` features are added to the root `Cargo.toml` list in the task that needs them.
- Windows 10/11 only.
- Code comments and in-code strings in English; every `unsafe` block has a `// SAFETY:` comment.
- No third-party type in the public API of `lrs-sensors`.
- Admin rights are optional: their absence is a diagnostic note, never a failed `discover`.
- Ids: lowercase ASCII `[a-z0-9_.:-]`, segments separated by `/`; group ids are a single segment (`is_valid_group_id`). Full address `<group.id>/<sensor.id>`.
- Numbers in base units per the spec's `Kind` table (%, °C, W, bytes, bytes/s, s, ms, count). Link speed is `Throughput` in bytes/s.
- Stable shape: a sensor the device can never provide is absent (with a note when the reason is useful); a sensor without a value this sample is present with `None`.
- Professional, idiomatic Rust; comments explain *why*; every public item has rustdoc.
- `cargo test --workspace`, `cargo clippy --workspace --all-targets --all-features -- -D warnings` and `cargo fmt --all --check` stay clean after every task.
- Each collector is registered in `default_collectors` by the task that adds it, so `cargo run -p lil-rusty-screen -- --list` shows it. Final order: `cpu, memory, gpu, disk-io, disk-health, volume, network, wifi, system, processes, ping`.
- Every Win32-facing collector gets a smoke test `collects_on_this_machine`: run `discover`, and if it succeeds run `collect` twice; assert every group id passes `is_valid_group_id` and every sensor id passes `is_valid_id`. It must pass on any Windows machine, with or without the hardware.
- Commits: plain separate `git add` / `git commit` commands; verify the commit with `git log --oneline -1`. No attribution lines.

## Review Focus

1. A secondary collector reporting for a disk/adapter the primary no longer has (USB drive pulled) must not resurrect the group → Task 1 test `extension_without_primary_group_is_dropped`.
2. A network counter that goes backwards (adapter reset, driver reload) must give "no value", not a huge or negative rate → Task 5 test `rate_is_none_when_counter_goes_backwards`.
3. Disk serials with spaces, mixed case or punctuation (common on SATA/USB) must still give a valid, stable group id → Task 2 test `disk_id_is_sanitized_serial_or_index`.
4. A desktop without Wi-Fi (WLAN service absent) must show nothing for Wi-Fi rather than a permanent "Unavailable" line → Task 6 test `missing_wlan_service_is_not_an_error`.
5. A ping target that never answers must show 100 % loss and `--` latency, not stall the other collectors → Task 9 test `loss_window_counts_timeouts`.

---

### Task 1: Shared groups (`Output::extend`)

**Files:**
- Modify: `crates/lrs-sensors/src/collector.rs` (`Output`)
- Modify: `crates/lrs-sensors/src/runtime.rs` (`Slot`, `run`, `snapshot`, tests)
- Modify: `crates/lrs-sensors/src/lib.rs` (crate doc: a paragraph on primary/secondary collectors)

**Interfaces:**
- Produces: `impl Output { pub fn extend(&mut self, id: impl Into<String>, kind: GroupKind) -> &mut Group; pub fn extensions(&self) -> &[Group] }`. The returned `Group` has an empty name; only its `id`, `kind` and `sensors` matter. `into_parts` returns `(groups, extensions, notes)`.
- Merge rule in `Sensors::snapshot`: after all collectors' own groups are copied in registration order, each extension (in registration order) appends its sensors to the snapshot group with the same `id` **and** `kind`. No such group → the extension is dropped. An extension sensor whose id already exists in the target group is dropped (the primary wins).

- [ ] **Step 1: Write the failing tests** in `runtime.rs` tests, using the existing `Scripted`/`wait_until` helpers or a small new test collector that calls `out.extend`:
  - `extension_appends_to_primary_group`: primary publishes `disk:a` (Disk) with sensor `read`; secondary extends `disk:a` (Disk) with `temp`. Snapshot group `disk:a` sensors are `["read", "temp"]` and there is exactly one `disk:a` group.
  - `extension_without_primary_group_is_dropped`: secondary extends `disk:b`; primary has only `disk:a`. No `disk:b` in the snapshot.
  - `extension_of_other_kind_is_dropped`: extend `disk:a` with `GroupKind::Network` → not merged.
  - `extension_does_not_override_primary_sensor`: both publish sensor `temp` for `disk:a`; the snapshot has one `temp`, with the primary's value.
  - In `collector.rs`: `extend_is_kept_apart_from_groups`: after `out.group(..)` and `out.extend("disk:a", GroupKind::Disk).number(..)`, `groups().len() == 1` and `extensions().len() == 1`.
- [ ] **Step 2:** Run `cargo test -p lrs-sensors extension` — Expected: compile failure (`extend` missing).
- [ ] **Step 3:** Implement `Output::extend`/`extensions`, store extensions in `Slot` next to `groups` (withdrawn by `Slot::reset` like groups), merge in `snapshot` per the rule above.
- [ ] **Step 4:** Run `cargo test --workspace` — Expected: PASS.
- [ ] **Step 5: Commit** `Let a secondary collector add sensors to another collector's groups`

### Task 2: Physical disks and the `disk-io` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/storage.rs` (physical disk enumeration, shared by `disk-io` and `disk-health`; `pub(crate)`)
- Create: `crates/lrs-sensors/src/collectors/disk_io.rs`
- Modify: `crates/lrs-sensors/src/collectors/mod.rs`, `crates/lrs-sensors/src/lib.rs` (`default_collectors`), root `Cargo.toml` (feature `Win32_System_Ioctl`)

**Interfaces:**
- Produces (in `storage`):
  - `pub(crate) struct PhysicalDisk { pub index: u32, pub id: String, pub model: String, pub serial: Option<String> }`
  - `pub(crate) fn physical_disks() -> Vec<PhysicalDisk>`: probes `\\.\PhysicalDrive0` ..= `\\.\PhysicalDrive31`, opened with **zero** desired access (no admin needed), reads `STORAGE_DEVICE_DESCRIPTOR` via `IOCTL_STORAGE_QUERY_PROPERTY`/`StorageDeviceProperty`. Model = vendor + product id, trimmed, joined by a space when both are non-empty.
  - `pub(crate) fn open(index: u32) -> windows::core::Result<OwnedHandle-like>`: the same zero-access open, for `disk-health`. Close handles on drop.
  - `pub(crate) fn disk_id(serial: Option<&str>, index: u32) -> String`: `disk:` + serial lowercased, every char outside `[a-z0-9]` replaced by `-`, runs of `-` collapsed and trimmed; empty/absent serial → `disk:<index>`.
- Produces: `pub struct DiskIoCollector` (`collectors::disk_io`), `name() = "disk-io"`, `interval = 1 s`, default `discover_interval` (5 s). `Default` + `new()` doing no I/O.
- Group per disk: id `disk_id(..)`, kind `GroupKind::Disk`, name = model. Sensors, in order:
  - `model` Text
  - `active` Load — `100 − \PhysicalDisk(*)\% Idle Time`, clamped to 0..=100 (Task Manager's "active time")
  - `read` Throughput — `Disk Read Bytes/sec`
  - `write` Throughput — `Disk Write Bytes/sec`
  - `response` Latency — `Avg. Disk sec/Transfer` × 1000
- A disk is published only if it is both in `physical_disks()` and a PDH instance (this hides empty card-reader slots). PDH instances look like `"0 C: D:"`; `_Total` is skipped.

- [ ] **Step 1: Write the failing tests**:
  - `storage::disk_id_is_sanitized_serial_or_index`: `disk_id(Some("  S4EWNX0R 123456_ "), 0) == "disk:s4ewnx0r-123456"`, `disk_id(Some("WD-WX41A"), 1) == "disk:wd-wx41a"`, `disk_id(Some("  "), 2) == "disk:2"`, `disk_id(None, 3) == "disk:3"`; every result passes `is_valid_group_id`.
  - `disk_io::instance_index_parses_leading_number`: `instance_index("0 C: D:") == Some(0)`, `instance_index("12") == Some(12)`, `instance_index("_Total") == None`, `instance_index("") == None`.
  - `disk_io::active_time_is_inverse_of_idle`: `active(Some(25.0)) == Some(75.0)`, `active(Some(103.0)) == Some(0.0)` (PDH overshoots), `active(None) == None`.
  - `disk_io::collects_on_this_machine` (smoke test per Global Constraints).
- [ ] **Step 2:** Run `cargo test -p lrs-sensors disk` — Expected: compile failure.
- [ ] **Step 3:** Implement `storage` and `DiskIoCollector`. `discover` re-enumerates disks and (re)opens the PDH query with wildcard counters on the first call; it fails only if PDH cannot be opened.
- [ ] **Step 4:** Run `cargo test --workspace`, clippy, then `cargo run -p lil-rusty-screen -- --list` — Expected: one `disk:*` group per physical disk with all five sensors.
- [ ] **Step 5: Commit** `Add the disk-io collector`

### Task 3: The `disk-health` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/disk_health.rs` (+ `nvme` parsing inside or as `disk_health/nvme.rs`)
- Modify: `collectors/mod.rs`, `lib.rs` (`default_collectors`, right after `disk-io`)

**Interfaces:**
- Consumes: `storage::{physical_disks, open, disk_id}` (Task 2), `Output::extend` (Task 1).
- Produces: `pub struct DiskHealthCollector`, `name() = "disk-health"`, `interval = 60 s`, `discover_interval = Some(60 s)`.
- For every physical disk it calls `out.extend(disk_id, GroupKind::Disk)` and adds, each only if that disk supports it:
  - `temp` Temperature — `StorageDeviceTemperatureProperty` (`STORAGE_TEMPERATURE_DATA_DESCRIPTOR`, first entry's `Temperature`, already °C); for NVMe the health log's composite temperature is used if the property fails.
  - NVMe only, from the SMART / Health Information log page (log id `0x02`, 512 bytes) via `IOCTL_STORAGE_QUERY_PROPERTY` with `StorageDeviceProtocolSpecificProperty`, `ProtocolTypeNvme`, `NVMeDataTypeLogPage`:
    - `wear` Ratio — Percentage Used (byte 5, may exceed 100; keep it)
    - `spare` Ratio — Available Spare (byte 3)
    - `written` Data — Data Units Written (bytes 48..64, u128 LE) × 512 000
    - `read_total` Data — Data Units Read (bytes 32..48) × 512 000
    - `power_on` Duration — Power On Hours (bytes 128..144) × 3600
    - `health` Text — `"ok"` when Critical Warning (byte 0) is 0, else `"warning"`
  - Log offsets (NVMe 1.4 §5.14.1.2): 0 critical warning, 1–2 composite temperature (Kelvin, u16 LE), 3 available spare, 5 percentage used, 32 data units read, 48 data units written, 112 power cycles, 128 power-on hours, 144 unsafe shutdowns. All 16-byte counters are u128 LE.
- When a query fails with access denied, the collector notes once per collect: `"disk-health: <model>: SMART data needs admin rights"`. Non-NVMe disks that only lack the NVMe log get no note.

- [ ] **Step 1: Write the failing tests**:
  - `nvme_health_log_is_parsed`: build a `[u8; 512]` with byte 0 = 0, temp bytes = 318 K (→ 45 °C), spare = 100, used = 3, data units written = 1_000_000, power-on hours = 1234; assert `HealthLog::parse(&buf)` gives `temperature == 45.0`, `spare == 100.0`, `wear == 3.0`, `written == 512_000_000_000.0`, `power_on == 1234.0 * 3600.0`, `healthy == true`.
  - `short_buffer_is_rejected`: `HealthLog::parse(&[0; 100]).is_none()`.
  - `zero_kelvin_is_no_temperature`: temp bytes 0 → `temperature == None`.
  - `collects_on_this_machine` smoke test.
- [ ] **Step 2:** Run `cargo test -p lrs-sensors disk_health` — Expected: compile failure.
- [ ] **Step 3:** Implement. Buffers for the protocol query follow the documented layout: `STORAGE_PROPERTY_QUERY` whose `AdditionalParameters` holds a `STORAGE_PROTOCOL_SPECIFIC_DATA` (`ProtocolDataOffset = size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>()`, `ProtocolDataLength = 512`); read the log from the returned `STORAGE_PROTOCOL_DATA_DESCRIPTOR` at `ProtocolDataOffset` relative to its `ProtocolSpecificData` field. Use an aligned buffer and bounds-checked slicing, as `cpu/topology.rs` does.
- [ ] **Step 4:** `cargo test --workspace`, clippy; `cargo run -p lil-rusty-screen -- --list` normal and from an admin terminal — Expected: NVMe disks show `temp`, `wear`, `written` … under the same `disk:*` group as `disk-io`; no duplicate groups.
- [ ] **Step 5: Commit** `Add the disk-health collector`

### Task 4: The `volume` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/volume.rs`
- Modify: `collectors/mod.rs`, `lib.rs`

**Interfaces:**
- Produces: `pub struct VolumeCollector`, `name() = "volume"`, `interval = 10 s`, `discover_interval = None`, `discover` always `Ok` (volumes are enumerated in every `collect`, so plugged drives appear by themselves).
- One group per mounted drive letter with type `DRIVE_FIXED` or `DRIVE_REMOVABLE` whose `GetDiskFreeSpaceExW` succeeds (not-ready drives are skipped silently). Id `vol:<letter>` (lowercase), kind `GroupKind::Volume`, name `"<label> (C:)"` or `"Local disk (C:)"` when unlabeled.
- Sensors: `label` Text, `fs` Text (file system name), `used` Data, `free` Data (free to the caller), `total` Data, `usage` Ratio (`used / total × 100`; `None` when total is 0).

- [ ] **Step 1: Write the failing tests**: `usage_ratio`: `usage(25, 100) == Some(25.0)`, `usage(0, 0) == None`; `volume_name`: `volume_name("Data", 'D') == "Data (D:)"`, `volume_name("", 'C') == "Local disk (C:)"`; `collects_on_this_machine` additionally asserts a `vol:c` group exists.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement with `GetLogicalDrives`, `GetDriveTypeW`, `GetVolumeInformationW`, `GetDiskFreeSpaceExW`.
- [ ] **Step 4:** Tests, clippy, `--list` — Expected: `vol:c/...` sensors with values.
- [ ] **Step 5: Commit** `Add the volume collector`

### Task 5: The `network` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/network.rs`
- Modify: `collectors/mod.rs`, `lib.rs`, root `Cargo.toml` (`Win32_NetworkManagement_IpHelper`, `Win32_NetworkManagement_Ndis`, `Win32_Networking_WinSock`)

**Interfaces:**
- Produces:
  - `pub(crate) fn group_id(guid: &windows::core::GUID) -> String`: `net:` + the GUID as lowercase hyphenated hex without braces (`net:4d36e972-e325-11ce-bfc1-08002be10318`). Shared with `wifi` (Task 6).
  - `pub struct NetworkCollector`, `name() = "network"`, `interval = 1 s`, `discover_interval = None`; adapters are re-listed by `GetIfTable2` on every `collect`.
- Adapters published: `OperStatus == IfOperStatusUp`, `Type != IF_TYPE_SOFTWARE_LOOPBACK`, not a filter interface (`InterfaceAndOperStatusFlags.FilterInterface`), `Type != IF_TYPE_TUNNEL` (Teredo, 6to4, IP-HTTPS). VPN adapters stay. Duplicate GUIDs keep the first row.
- Group: id `group_id(&row.InterfaceGuid)`, kind `GroupKind::Network`, name = `Alias` (`"Ethernet"`). Sensors, in order:
  - `adapter` Text — `Description`
  - `down` Throughput, `up` Throughput — rate of `InOctets`/`OutOctets` since the previous collect (`None` on the first sample)
  - `received` Data, `sent` Data — the raw counters
  - `link` Throughput — `ReceiveLinkSpeed / 8` (bits/s → bytes/s); `None` for the "unknown" value `u64::MAX`
  - `ip/v4` Text, `ip/v6` Text — from `GetAdaptersAddresses` matched by GUID (its `AdapterName` is `"{GUID}"`): the first unicast IPv4; the first unicast IPv6 that is not link-local (`fe80::/10`), else the link-local one. `None` when the adapter has none.
  - `mac` Text — `PhysicalAddress` as `aa:bb:cc:dd:ee:ff`; absent when the length is 0.
- Previous counters are kept per GUID with the `Instant` of the sample.

- [ ] **Step 1: Write the failing tests**:
  - `group_id_is_lowercase_guid`: for `GUID::from_u128(0x4d36e972_e325_11ce_bfc1_08002be10318)` → `"net:4d36e972-e325-11ce-bfc1-08002be10318"`, valid per `is_valid_group_id`.
  - `rate_is_bytes_per_second`: `rate(1_000, 3_000, Duration::from_secs(2)) == Some(1_000.0)`.
  - `rate_is_none_when_counter_goes_backwards`: `rate(5_000, 10, 1 s) == None`; `rate(0, 10, Duration::ZERO) == None`.
  - `mac_is_colon_hex`: `mac(&[0xAA, 0x0B, 0, 1, 2, 0xFF]) == Some("aa:0b:00:01:02:ff")`, `mac(&[]) == None`.
  - `link_local_v6_is_last_resort`: given `["fe80::1", "2001:db8::5"]` as `Ipv6Addr`s, `pick_v6` returns `2001:db8::5`; given only `["fe80::1"]` returns it.
  - `collects_on_this_machine` smoke test.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement. Free tables with `FreeMibTable`; walk `IP_ADAPTER_ADDRESSES_LH` with the size-then-fill pattern (`ERROR_BUFFER_OVERFLOW`), flags `GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER`; convert `SOCKADDR` to `std::net::IpAddr` in a small helper.
- [ ] **Step 4:** Tests, clippy, live run — Expected: the active adapter shows non-zero `down`/`up` while downloading.
- [ ] **Step 5: Commit** `Add the network collector`

### Task 6: The `wifi` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/wifi.rs`
- Modify: `collectors/mod.rs`, `lib.rs` (after `network`), root `Cargo.toml` (`Win32_NetworkManagement_WiFi`)

**Interfaces:**
- Consumes: `network::group_id` (Task 5), `Output::extend` (Task 1).
- Produces: `pub struct WifiCollector`, `name() = "wifi"`, `interval = 5 s`, default `discover_interval`.
- `discover` opens a WLAN client handle (`WlanOpenHandle`, version 2), closed on drop with `WlanCloseHandle`. `ERROR_SERVICE_NOT_ACTIVE` (1062) or `ERROR_SERVICE_DOES_NOT_EXIST` (1060) mean "this machine has no Wi-Fi": `discover` returns `Ok` and `collect` publishes nothing and no note. Other errors → `Err`.
- For each interface from `WlanEnumInterfaces` that is connected (`wlan_interface_state_connected`), `WlanQueryInterface(wlan_intf_opcode_current_connection)` → `out.extend(network::group_id(&guid), GroupKind::Network)` with:
  - `wifi/ssid` Text — `dot11Ssid` (`uSSIDLength` bytes, lossy UTF-8)
  - `wifi/signal` Ratio — `wlanSignalQuality` (0–100)
  - `wifi/rx_rate` Throughput, `wifi/tx_rate` Throughput — `ulRxRate`/`ulTxRate` (kbit/s) × 1000 / 8
- Every `Wlan*` allocation is freed with `WlanFreeMemory`.

- [ ] **Step 1: Write the failing tests**:
  - `missing_wlan_service_is_not_an_error`: `classify_open_error(1062)` and `classify_open_error(1060)` → `OpenError::NoWifi`; `classify_open_error(5)` → `OpenError::Failed(5)`.
  - `ssid_uses_declared_length`: `ssid(&[b'h', b'o', b'm', b'e', 0, 0], 4) == "home"`; length larger than the buffer is clamped.
  - `kbit_rate_to_bytes`: `kbit_to_bytes(866_700) == 108_337_500.0`.
  - `collects_on_this_machine` smoke test.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Tests, clippy, `--list` — Expected: on a Wi-Fi machine `net:*/wifi/ssid` appears under the adapter's group; on a desktop without Wi-Fi no Wi-Fi line and no `wifi:` diagnostic.
- [ ] **Step 5: Commit** `Add the wifi collector`

### Task 7: The `system` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/system.rs`
- Modify: `collectors/mod.rs`, `lib.rs`, root `Cargo.toml` (`Win32_System_Power`)

**Interfaces:**
- Produces: `pub struct SystemCollector`, `name() = "system"`, `interval = 5 s`, `discover_interval = None`, `discover` always `Ok`.
- One group: id `system`, kind `GroupKind::System`, name = computer name. Sensors, in order:
  - `hostname` Text — `sysinfo::System::host_name()`
  - `os` Text — `System::long_os_version()` plus `" (build <kernel_version>)"` when known
  - `uptime` Duration — `System::uptime()`
  - `processes`, `threads`, `handles` Count — `GetPerformanceInfo` (`ProcessCount`, `ThreadCount`, `HandleCount`)
  - Only when `GetSystemPowerStatus` reports a battery (`BatteryFlag` ≠ 128 and ≠ 255):
    - `battery/charge` Ratio — `BatteryLifePercent`, `None` for 255
    - `battery/state` Text — see `battery_state`
    - `battery/remaining` Duration — `BatteryLifeTime`, `None` for `u32::MAX`
- Helper `fn battery_state(ac_line: u8, flag: u8) -> &'static str`: flag bit 8 (charging) → `"charging"`; else `ac_line == 1` → `"plugged in"`; else `ac_line == 0` → `"on battery"`; else `"unknown"`.

- [ ] **Step 1: Write the failing tests**: `battery_state_cases` (`(1, 8)` → charging, `(1, 1)` → plugged in, `(0, 2)` → on battery, `(255, 0)` → unknown); `has_battery` (`128` and `255` → false, `0`/`1`/`8` → true); `collects_on_this_machine` additionally asserts `system/uptime` has a value.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Tests, clippy, `--list`.
- [ ] **Step 5: Commit** `Add the system collector`

### Task 8: The `processes` collector

**Files:**
- Create: `crates/lrs-sensors/src/collectors/processes.rs`
- Modify: `collectors/mod.rs`, `lib.rs`

**Interfaces:**
- Produces: `pub struct ProcessesCollector`, `name() = "processes"`, `interval = 2 s`, `discover_interval = None`, `discover` creates the `sysinfo::System` and does the first process refresh.
- Each `collect` refreshes processes with CPU and memory only (`ProcessRefreshKind::nothing().with_cpu().with_memory()`, removing dead ones), then **aggregates by process name** (all `chrome.exe` instances add up, as Task Manager groups apps). PID 0 (System Idle Process) is excluded.
- CPU is normalized to the whole machine: `process.cpu_usage() / logical CPU count` (sysinfo reports per-core %), so the total stays within 0–100.
- One group: id `processes`, kind `GroupKind::Processes`, name `"Processes"`. Always exactly `TOP = 5` slots per list, in rank order:
  - `top_cpu/{1..=5}/name` Text, `top_cpu/{1..=5}/load` Load
  - `top_ram/{1..=5}/name` Text, `top_ram/{1..=5}/used` Data
  - Empty slots (fewer than 5 processes) have `None` values. Loads are `None` on the first collect (sysinfo needs two samples).
- Helper `fn top(totals: &[(String, f64)], n: usize) -> Vec<(String, f64)>`: highest first; ties by name ascending, so the order is stable between refreshes.

- [ ] **Step 1: Write the failing tests**: `aggregate_sums_by_name` (`[("a",1),("b",5),("a",2)]` → `{"a":3,"b":5}`); `top_orders_and_truncates` (`top(&[("a",3),("b",5),("c",5),("d",1)], 2) == [("b",5),("c",5)]`); `group_always_has_five_slots` (building the group from 2 processes gives 20 sensors and slots 3–5 are `None`); `collects_on_this_machine` smoke test.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement.
- [ ] **Step 4:** Tests, clippy, live run — Expected: plausible top-5 that matches Task Manager's "Processes" tab within a few percent.
- [ ] **Step 5: Commit** `Add the processes collector`

### Task 9: The `ping` collector and `--ping`

**Files:**
- Create: `crates/lrs-sensors/src/collectors/ping.rs`
- Modify: `collectors/mod.rs`, `lib.rs` (`Options`, `default_collectors`), `crates/lil-rusty-screen/src/{args.rs, main.rs}`, `README.md`, `lib.rs` crate doc (list of collectors if present)

**Interfaces:**
- Produces:
  - `Options { pub ping_target: Option<String> }` (still `#[non_exhaustive]`, `Default`); `default_collectors` appends `PingCollector::new(target)` only when it is `Some`.
  - `pub struct PingCollector`, `pub fn new(target: impl Into<String>) -> Self`, `name() = "ping"`, `interval = 5 s`, `discover_interval = Some(60 s)` (re-resolve DNS).
  - `discover` resolves the target with `std::net::ToSocketAddrs` (`(target, 0)`) and keeps the first IPv4 address; no IPv4 → `Err("ping: <target> has no IPv4 address")`. Opens an ICMP handle with `IcmpCreateFile` (closed with `IcmpCloseHandle` on drop).
  - `collect` sends one echo with `IcmpSendEcho`, 32-byte payload, timeout `1000 ms`; success = return value > 0 and the reply's `Status == IP_SUCCESS`.
  - `pub(crate) struct LossWindow` with capacity `WINDOW = 20`: `fn record(&mut self, answered: bool)`, `fn loss(&self) -> Option<f64>` (% of unanswered among recorded; `None` when empty).
- Group: id `ping`, kind `GroupKind::Ping`, name `"Ping <target>"`. Sensors: `target` Text, `address` Text (resolved IPv4), `latency` Latency (`RoundTripTime`, `None` on timeout), `loss` Ratio.
- CLI: `Args` gains `pub ping: Option<String>` (so `Args` is `Clone`, no longer `Copy`). `--ping <host>`; a missing host → error `"--ping needs a host"`; given twice → `"--ping given twice"`. `USAGE` gains `  --ping <host>  also measure latency to <host>`. `main` sets `options.ping_target = args.ping.clone()`; `--fake` ignores it.

- [ ] **Step 1: Write the failing tests**:
  - `loss_window_counts_timeouts`: empty → `None`; record `true, false, false, true` → `Some(50.0)`; after 20 more `true` the old misses fall out → `Some(0.0)`.
  - `args`: `parse(["--ping", "1.1.1.1"])` → `ping == Some("1.1.1.1")`, mode Live; `parse(["--list", "--ping", "a"])` → mode List + ping; `parse(["--ping"])` → `Err("--ping needs a host")`; `parse(["--ping", "a", "--ping", "b"])` → `Err("--ping given twice")`.
  - `default_collectors_adds_ping_only_with_a_target`: names of `default_collectors(&Options::default())` do not contain `"ping"`; with `ping_target = Some("127.0.0.1")` the last one is `"ping"`.
  - `pings_localhost`: `PingCollector::new("127.0.0.1")`, `discover` OK, `collect` → `latency` is `Some(_)` and `loss == Some(0.0)`.
- [ ] **Step 2:** Run — Expected: compile failure.
- [ ] **Step 3:** Implement collector, options and CLI.
- [ ] **Step 4:** Update `README.md`: the sensor list gains Disks (`disk:<serial>`), Volumes (`vol:<letter>`), Network (`net:<guid>`, incl. Wi-Fi), System, Processes and Ping, and the run examples gain `cargo run -- --ping 1.1.1.1`; the project layout row for `lrs-sensors` lists the new collectors. Note that SMART/NVMe health may need an admin terminal.
- [ ] **Step 5:** `cargo test --workspace`, clippy, fmt; `cargo run -p lil-rusty-screen -- --list --ping 1.1.1.1` — Expected: every collector of this plan appears, `ping/latency` has a value.
- [ ] **Step 6: Commit** `Add the ping collector and --ping`
