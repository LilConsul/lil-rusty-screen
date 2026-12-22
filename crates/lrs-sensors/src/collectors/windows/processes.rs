//! The `processes` collector: the busiest and the largest processes, grouped by name.

use std::collections::HashMap;
use std::num::NonZeroUsize;
use std::thread::available_parallelism;
use std::time::{Duration, Instant};

use windows::Wdk::System::SystemInformation::{NtQuerySystemInformation, SystemProcessInformation};
use windows::Win32::Foundation::{STATUS_INFO_LENGTH_MISMATCH, STATUS_NO_MEMORY};

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{Group, GroupKind, Kind};

/// Number of slots in each ranking.
const TOP: usize = 5;
/// The shortest time between two samples that gives a meaningful load. Process times
/// advance in scheduler ticks of up to 15.6 ms, so a shorter span is mostly rounding.
const MIN_ELAPSED: Duration = Duration::from_millis(200);
/// The process that holds compressed memory pages. It is part of how Windows manages
/// memory, not something to close, and Task Manager does not list it either.
const MEMORY_COMPRESSION: &str = "Memory Compression";
/// The System Idle Process: the unused CPU, not a consumer.
const IDLE_PID: u64 = 0;

/// Names with a value each, highest first.
type Ranking = Vec<(String, f64)>;

/// What identifies a process over time: `(pid, creation time)`, because Windows reuses
/// the pid alone.
type ProcessKey = (u64, i64);

/// Ranks the heaviest processes by CPU load and by memory.
///
/// Publishes one group, `processes`, with the top five names by CPU
/// (`top_cpu/{1..=5}/name|load`) and by memory (`top_ram/{1..=5}/name|used`). Instances
/// of the same executable are summed, as Task Manager groups apps. The lists always have
/// five slots; unfilled ones have no value. Memory is the private working set, the figure
/// Task Manager shows; like there, the "Memory Compression" system process is left out of
/// the memory ranking. CPU load is normalised to the whole machine and needs two samples,
/// so the CPU slots are empty on the first `collect`.
#[derive(Default)]
pub struct ProcessesCollector {
    /// `None` until the first successful [`discover`](Collector::discover).
    state: Option<State>,
}

/// What is kept between two samples.
struct State {
    /// Logical processors, to turn processor time into a whole-machine percentage.
    logical_cpus: usize,
    query: ProcessQuery,
    previous: Option<Sample>,
}

/// The processor time every process had used at one moment.
struct Sample {
    taken: Instant,
    cpu_times: HashMap<ProcessKey, i64>,
}

impl ProcessesCollector {
    /// Creates the collector; it does no I/O.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Asks Windows for all processes at once, which needs neither a handle per process nor
/// admin rights.
#[derive(Default)]
struct ProcessQuery {
    /// Reused between calls. `u64` elements keep the records 8-byte aligned.
    buffer: Vec<u64>,
}

impl ProcessQuery {
    /// Limits of the room added to the size Windows asks for, see [`grown`](Self::grown).
    const MIN_HEADROOM: usize = 64 * 1024;
    const MAX_HEADROOM: usize = 256 * 1024;
    /// Far above what any real machine needs (a few hundred bytes per process and 80 per
    /// thread), so a nonsensical size is an error instead of a huge allocation.
    const MAX_BYTES: usize = 32 * 1024 * 1024;
    const ATTEMPTS: usize = 4;

    /// The size in bytes of the buffer that replaces one of `capacity` bytes when Windows
    /// asks for `needed`; `None` if that would exceed [`MAX_BYTES`](Self::MAX_BYTES).
    ///
    /// The headroom, a quarter within fixed limits, lets the process count grow for a
    /// long time without another reallocation, while the unused part stays small.
    fn grown(needed: usize, capacity: usize) -> Option<usize> {
        // Grow even if the reported size would have fitted, so that retrying helps.
        let base = needed.max(capacity);
        let headroom = (base / 4).clamp(Self::MIN_HEADROOM, Self::MAX_HEADROOM);
        base.checked_add(headroom)
            .filter(|&bytes| bytes <= Self::MAX_BYTES)
    }

    /// The current `SYSTEM_PROCESS_INFORMATION` records, for [`Processes`].
    fn run(&mut self) -> windows::core::Result<&[u8]> {
        for _ in 0..Self::ATTEMPTS {
            let capacity = self.buffer.len() * 8;
            let mut needed = 0u32;
            // SAFETY: `buffer` is writable for `capacity` bytes (at most `MAX_BYTES`, so
            // the cast is lossless) and 8-byte aligned; `needed` is a valid out-pointer.
            let status = unsafe {
                NtQuerySystemInformation(
                    SystemProcessInformation,
                    self.buffer.as_mut_ptr().cast(),
                    capacity as u32,
                    &mut needed,
                )
            };
            let needed = needed as usize;
            if status != STATUS_INFO_LENGTH_MISMATCH {
                status.ok()?;
                // SAFETY: the buffer holds `capacity` initialized bytes (zeroed, then
                // partly overwritten by Windows), and any byte pattern is a valid `u8`.
                return Ok(unsafe {
                    std::slice::from_raw_parts(
                        self.buffer.as_ptr().cast::<u8>(),
                        needed.min(capacity),
                    )
                });
            }
            let Some(bytes) = Self::grown(needed, capacity) else {
                break;
            };
            // Free the old buffer before allocating the new one, so that both never exist
            // at once: its contents are not needed.
            self.buffer = Vec::new();
            self.buffer = vec![0; bytes.div_ceil(8)];
        }
        Err(STATUS_NO_MEMORY.into())
    }
}

/// An executable name as the UTF-16LE bytes in the query buffer. Borrowing it saves a
/// `String` per process and sample; only the few ranked names are converted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Name<'a>(&'a [u8]);

impl Name<'_> {
    fn chars(self) -> impl Iterator<Item = char> {
        let units = self
            .0
            .as_chunks()
            .0
            .iter()
            .map(|unit| u16::from_le_bytes(*unit));
        char::decode_utf16(units).map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER))
    }
}

/// What is read about one process.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Process<'a> {
    pid: u64,
    /// Creation time, in 100 ns units.
    created: i64,
    /// User plus kernel time used so far, in 100 ns units.
    cpu_time: i64,
    /// Private working set in bytes.
    memory: i64,
    name: Name<'a>,
}

impl Process<'_> {
    fn key(&self) -> ProcessKey {
        (self.pid, self.created)
    }
}

/// Walks the `SYSTEM_PROCESS_INFORMATION` records in a query result.
///
/// Every field is copied out of the byte slice after a bounds check, so no reference to a
/// record is ever formed and malformed data ends the walk instead of being followed. A
/// record whose name lies outside the data is skipped.
struct Processes<'a> {
    bytes: &'a [u8],
    /// The address the records were written to, which their name pointers refer to.
    base: u64,
    /// Offset of the next record; `None` at the end.
    next: Option<usize>,
}

impl<'a> Processes<'a> {
    fn new(bytes: &'a [u8], base: u64) -> Self {
        Self {
            bytes,
            base,
            next: Some(0),
        }
    }

    /// The `length` bytes at address `pointer`, if they lie within the data.
    fn name(&self, pointer: u64, length: u16) -> Option<Name<'a>> {
        let start = usize::try_from(pointer.checked_sub(self.base)?).ok()?;
        let end = start.checked_add(usize::from(length))?;
        self.bytes.get(start..end).map(Name)
    }
}

/// Field offsets in the 64-bit `SYSTEM_PROCESS_INFORMATION`. The `windows` crate declares
/// the structure too, but hides the memory and time fields in a reserved array.
mod offsets {
    pub(super) const NEXT_ENTRY: usize = 0;
    pub(super) const WORKING_SET_PRIVATE: usize = 8;
    pub(super) const CREATE_TIME: usize = 32;
    pub(super) const USER_TIME: usize = 40;
    pub(super) const KERNEL_TIME: usize = 48;
    /// `UNICODE_STRING::Length`, in bytes.
    pub(super) const NAME_LENGTH: usize = 56;
    /// `UNICODE_STRING::Buffer`.
    pub(super) const NAME_POINTER: usize = 64;
    pub(super) const PID: usize = 80;
    /// End of the last field read.
    pub(super) const END: usize = 88;

    const _: () = assert!(size_of::<usize>() == 8, "the layout is the 64-bit one");
}

/// `N` bytes at `offset`, or `None` if they would run past the end.
fn read<const N: usize>(bytes: &[u8], offset: usize) -> Option<[u8; N]> {
    bytes.get(offset..)?.first_chunk().copied()
}

impl<'a> Iterator for Processes<'a> {
    type Item = Process<'a>;

    fn next(&mut self) -> Option<Self::Item> {
        loop {
            let start = self.next.take()?;
            let record = self.bytes.get(start..)?;
            let record: &[u8; offsets::END] = record.first_chunk()?;
            let long = |offset| read(record, offset).map(i64::from_le_bytes);

            let step = u32::from_le_bytes(read(record, offsets::NEXT_ENTRY)?) as usize;
            // Zero marks the last record. Anything else shorter than a record would
            // overlap this one, so it is malformed and ends the walk as well.
            if step >= offsets::END {
                self.next = start.checked_add(step);
            }

            let length = u16::from_le_bytes(read(record, offsets::NAME_LENGTH)?);
            let pointer = u64::from_le_bytes(read(record, offsets::NAME_POINTER)?);
            let Some(name) = self.name(pointer, length) else {
                continue;
            };
            return Some(Process {
                pid: u64::from_le_bytes(read(record, offsets::PID)?),
                created: long(offsets::CREATE_TIME)?,
                cpu_time: long(offsets::USER_TIME)?.saturating_add(long(offsets::KERNEL_TIME)?),
                memory: long(offsets::WORKING_SET_PRIVATE)?,
                name,
            });
        }
    }
}

/// Processor time a process used since the sample in `previous`, in 100 ns units.
///
/// A process that was not there yet counts as 0: when it used its time is unknown.
fn cpu_time_since(previous: &HashMap<ProcessKey, i64>, process: &Process<'_>) -> i64 {
    previous
        .get(&process.key())
        .map_or(0, |before| process.cpu_time.saturating_sub(*before).max(0))
}

/// Share of the whole machine that `cpu_time` (100 ns units) is over `elapsed`, in percent.
///
/// Limited to 0..=100 %: times sampled at slightly different moments can add up to more
/// than the machine has, and a `Load` must stay within its range.
fn load_percent(cpu_time: i64, elapsed: Duration, logical_cpus: usize) -> f64 {
    let available = elapsed.as_secs_f64() * 1e7 * logical_cpus as f64;
    (cpu_time as f64 / available * 100.0).clamp(0.0, 100.0)
}

/// The `n` largest entries, highest first; ties are ordered by name so the ranking does
/// not flicker between refreshes.
fn top<'a>(totals: impl Iterator<Item = (Name<'a>, f64)>, n: usize) -> Ranking {
    let mut sorted: Vec<_> = totals.collect();
    sorted.sort_by(|a, b| {
        b.1.total_cmp(&a.1)
            .then_with(|| a.0.chars().cmp(b.0.chars()))
    });
    sorted.truncate(n);
    sorted
        .into_iter()
        .map(|(name, value)| (name.chars().collect(), value))
        .collect()
}

/// Sums what processes of the same name use and ranks the names, as `(cpu, ram)`. `cpu`
/// is `None` without a `baseline`: the previous processor times and the time since then.
fn rankings<'a>(
    processes: impl Iterator<Item = Process<'a>>,
    baseline: Option<(&HashMap<ProcessKey, i64>, Duration)>,
    logical_cpus: usize,
) -> (Option<Ranking>, Ranking) {
    #[derive(Default)]
    struct Total {
        cpu_time: i64,
        memory: i64,
    }

    let mut totals = HashMap::<Name<'a>, Total>::new();
    for process in processes {
        let total = totals.entry(process.name).or_default();
        total.memory = total.memory.saturating_add(process.memory);
        if let Some((previous, _)) = baseline {
            let used = cpu_time_since(previous, &process);
            total.cpu_time = total.cpu_time.saturating_add(used);
        }
    }

    let cpu = baseline.map(|(_, elapsed)| {
        let load = |total: &Total| load_percent(total.cpu_time, elapsed, logical_cpus);
        top(totals.iter().map(|(name, total)| (*name, load(total))), TOP)
    });
    let ram = top(
        totals
            .iter()
            .filter(|(name, _)| !name.chars().eq(MEMORY_COMPRESSION.chars()))
            .map(|(name, total)| (*name, total.memory as f64)),
        TOP,
    );
    (cpu, ram)
}

/// Builds the group. `cpu` is `None` while no CPU load is known; the ranking would be
/// meaningless, so its names are left empty too.
fn build_group(cpu: Option<&[(String, f64)]>, ram: &[(String, f64)]) -> Group {
    let mut group = Group::new("processes", GroupKind::Processes, "Processes");
    for slot in 0..TOP {
        let rank = slot + 1;
        let entry = cpu.and_then(|list| list.get(slot));
        group.text(
            &format!("top_cpu/{rank}/name"),
            &format!("Top CPU #{rank}"),
            entry.map(|(name, _)| name.clone()),
        );
        group.number(
            &format!("top_cpu/{rank}/load"),
            &format!("Top CPU #{rank} load"),
            Kind::Load,
            entry.map(|(_, load)| *load),
        );
    }
    for slot in 0..TOP {
        let rank = slot + 1;
        let entry = ram.get(slot);
        group.text(
            &format!("top_ram/{rank}/name"),
            &format!("Top RAM #{rank}"),
            entry.map(|(name, _)| name.clone()),
        );
        group.number(
            &format!("top_ram/{rank}/used"),
            &format!("Top RAM #{rank} used"),
            Kind::Data,
            entry.map(|(_, used)| *used),
        );
    }
    group
}

impl Collector for ProcessesCollector {
    fn name(&self) -> &'static str {
        "processes"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(2)
    }

    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        self.state = Some(State {
            logical_cpus: available_parallelism().map_or(1, NonZeroUsize::get),
            query: ProcessQuery::default(),
            previous: None,
        });
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let Some(state) = self.state.as_mut() else {
            return;
        };
        let (cpu, ram) = match state.query.run() {
            Ok(bytes) => {
                let taken = Instant::now();
                let base = bytes.as_ptr().addr() as u64;
                let processes = || Processes::new(bytes, base).filter(|p| p.pid != IDLE_PID);

                let baseline = state.previous.as_ref().and_then(|previous| {
                    let elapsed = taken.duration_since(previous.taken);
                    (elapsed >= MIN_ELAPSED).then_some((&previous.cpu_times, elapsed))
                });
                let ranked = rankings(processes(), baseline, state.logical_cpus);
                // After too short a span the older sample stays the better baseline.
                if state.previous.is_none() || baseline.is_some() {
                    state.previous = Some(Sample {
                        taken,
                        cpu_times: processes().map(|p| (p.key(), p.cpu_time)).collect(),
                    });
                }
                ranked
            }
            Err(err) => {
                out.note(format!("process list unavailable: {err}"));
                (None, Ranking::new())
            }
        };
        let built = build_group(cpu.as_deref(), &ram);
        out.group(built.id, built.kind, built.name).sensors = built.sensors;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Value, is_valid_group_id, is_valid_id};

    /// Address the synthetic buffers pretend to be at.
    const BASE: u64 = 0x1_0000;

    fn pairs(items: &[(&str, f64)]) -> Vec<(String, f64)> {
        items.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect()
    }

    fn utf16(text: &str) -> Vec<u8> {
        text.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn put(bytes: &mut [u8], offset: usize, field: &[u8]) {
        bytes[offset..offset + field.len()].copy_from_slice(field);
    }

    /// Records as Windows lays them out, each followed by its name: `(pid, created, user,
    /// kernel, private working set, name)`. Also returns where each record starts.
    fn records(processes: &[(u64, i64, i64, i64, i64, &str)]) -> (Vec<u8>, Vec<usize>) {
        const RECORD: usize = 256;
        let mut bytes = Vec::new();
        let mut starts = Vec::new();
        for (index, &(pid, created, user, kernel, memory, name)) in processes.iter().enumerate() {
            let name = utf16(name);
            let start = bytes.len();
            let size = (RECORD + name.len()).next_multiple_of(8);
            let last = index + 1 == processes.len();
            let next = if last { 0 } else { size as u32 };
            let mut record = vec![0u8; size];
            put(&mut record, 0, &next.to_le_bytes());
            put(&mut record, 8, &memory.to_le_bytes());
            put(&mut record, 32, &created.to_le_bytes());
            put(&mut record, 40, &user.to_le_bytes());
            put(&mut record, 48, &kernel.to_le_bytes());
            put(&mut record, 56, &(name.len() as u16).to_le_bytes());
            let pointer = BASE + (start + RECORD) as u64;
            put(&mut record, 64, &pointer.to_le_bytes());
            put(&mut record, 80, &pid.to_le_bytes());
            put(&mut record, RECORD, &name);
            bytes.extend(record);
            starts.push(start);
        }
        (bytes, starts)
    }

    fn pids(bytes: &[u8]) -> Vec<u64> {
        Processes::new(bytes, BASE).map(|p| p.pid).collect()
    }

    #[test]
    fn parses_every_record() {
        let (bytes, _) = records(&[(4, 1, 0, 30, 100, "System"), (8, 2, 5, 7, 4096, "b.exe")]);
        let system = utf16("System");
        let b = utf16("b.exe");
        let parsed: Vec<_> = Processes::new(&bytes, BASE).collect();
        let expected = [
            Process {
                pid: 4,
                created: 1,
                cpu_time: 30,
                memory: 100,
                name: Name(&system),
            },
            Process {
                pid: 8,
                created: 2,
                cpu_time: 12,
                memory: 4096,
                name: Name(&b),
            },
        ];
        assert_eq!(parsed, expected);
    }

    #[test]
    fn truncated_data_ends_the_walk() {
        let (bytes, starts) = records(&[(4, 1, 0, 0, 0, "a"), (8, 1, 0, 0, 0, "b")]);
        assert_eq!(pids(&bytes[..starts[1] + offsets::END - 1]), [4]);
        assert!(pids(&bytes[..offsets::END - 1]).is_empty());
        assert!(pids(&[]).is_empty());
    }

    #[test]
    fn name_outside_the_data_skips_only_that_process() {
        let (mut bytes, starts) = records(&[(4, 1, 0, 0, 0, "a"), (8, 1, 0, 0, 0, "b")]);
        let end = BASE + bytes.len() as u64;
        // Before the data, past it, across its end, and near the end of the address space.
        for pointer in [0, BASE - 1, end, end - 1, u64::MAX] {
            put(&mut bytes, starts[0] + 64, &pointer.to_le_bytes());
            assert_eq!(pids(&bytes), [8], "{pointer:#x}");
        }
    }

    #[test]
    fn overlapping_next_offset_ends_the_walk() {
        let (mut bytes, _) = records(&[(4, 1, 0, 0, 0, "a"), (8, 1, 0, 0, 0, "b")]);
        for next in [1u32, 8, u32::MAX] {
            put(&mut bytes, 0, &next.to_le_bytes());
            assert_eq!(pids(&bytes), [4], "{next}");
        }
    }

    #[test]
    fn cpu_time_counts_only_the_same_process() {
        let process = |pid, created, cpu_time| Process {
            pid,
            created,
            cpu_time,
            memory: 0,
            name: Name(b""),
        };
        let previous = HashMap::from([((8, 100), 50)]);
        assert_eq!(cpu_time_since(&previous, &process(8, 100, 80)), 30);
        // The pid was reused by a younger process.
        assert_eq!(cpu_time_since(&previous, &process(8, 200, 80)), 0);
        assert_eq!(cpu_time_since(&previous, &process(12, 100, 80)), 0);
        assert_eq!(cpu_time_since(&previous, &process(8, 100, 20)), 0);
    }

    #[test]
    fn load_is_a_share_of_all_processors() {
        let second = Duration::from_secs(1);
        // One of four processors busy for the whole second.
        assert_eq!(load_percent(10_000_000, second, 4), 25.0);
        assert_eq!(load_percent(50_000_000, second, 4), 100.0);
        assert_eq!(load_percent(0, second, 4), 0.0);
    }

    #[test]
    fn rankings_sum_by_name() {
        let (bytes, _) = records(&[
            (4, 1, 3_000_000, 2_000_000, 10, "a.exe"),
            (8, 1, 1_000_000, 0, 25, "b.exe"),
            (12, 1, 5_000_000, 0, 20, "a.exe"),
        ]);
        let previous = HashMap::from([((4, 1), 0), ((8, 1), 0), ((12, 1), 0)]);
        let baseline = Some((&previous, Duration::from_secs(1)));
        let (cpu, ram) = rankings(Processes::new(&bytes, BASE), baseline, 1);
        assert_eq!(cpu, Some(pairs(&[("a.exe", 100.0), ("b.exe", 10.0)])));
        assert_eq!(ram, pairs(&[("a.exe", 30.0), ("b.exe", 25.0)]));

        let (cpu, _) = rankings(Processes::new(&bytes, BASE), None, 1);
        assert_eq!(cpu, None);
    }

    #[test]
    fn memory_compression_is_hidden_from_top_ram_only() {
        let (bytes, _) = records(&[
            (4, 1, 9_000_000, 0, 900, "Memory Compression"),
            (8, 1, 0, 0, 60, "a.exe"),
            (12, 1, 0, 0, 50, "memory compression"),
            (16, 1, 0, 0, 40, "Memory Compression.exe"),
            (20, 1, 0, 0, 30, "b.exe"),
            (24, 1, 0, 0, 20, "c.exe"),
        ]);
        let previous = HashMap::from([((4, 1), 0)]);
        let baseline = Some((&previous, Duration::from_secs(1)));
        let (cpu, ram) = rankings(Processes::new(&bytes, BASE), baseline, 1);
        // Five names are left, so the filter ran before the cut.
        assert_eq!(
            ram,
            pairs(&[
                ("a.exe", 60.0),
                ("memory compression", 50.0),
                ("Memory Compression.exe", 40.0),
                ("b.exe", 30.0),
                ("c.exe", 20.0),
            ])
        );
        assert_eq!(cpu.unwrap()[0].0, "Memory Compression");
    }

    #[test]
    fn top_orders_and_truncates() {
        // In UTF-16LE byte order U+0100 (00 01) would come before "b" (62 00).
        let names = ["a", "\u{100}", "b", "d"].map(utf16);
        let values = [3.0, 5.0, 5.0, 1.0];
        let totals = names.iter().map(|n| Name(n)).zip(values);
        assert_eq!(top(totals, 2), pairs(&[("b", 5.0), ("\u{100}", 5.0)]));
    }

    #[test]
    fn query_buffer_grows_with_bounded_headroom() {
        const KB: usize = 1024;
        let headroom = |needed: usize| ProcessQuery::grown(needed, 0).unwrap() - needed;
        assert_eq!(headroom(100 * KB), 64 * KB);
        assert_eq!(headroom(800 * KB), 200 * KB);
        assert_eq!(headroom(10_000 * KB), 256 * KB);
        // A retry always gets a larger buffer, whatever size Windows reports.
        assert!(ProcessQuery::grown(0, 500 * KB).unwrap() > 500 * KB);
        assert_eq!(ProcessQuery::grown(ProcessQuery::MAX_BYTES, 0), None);
        assert_eq!(ProcessQuery::grown(usize::MAX, 0), None);
    }

    /// Checks the field offsets against what documented APIs say about this process.
    #[test]
    fn finds_this_process() {
        use windows::Win32::Foundation::FILETIME;
        use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};

        let ticks = |t: FILETIME| (i64::from(t.dwHighDateTime) << 32) | i64::from(t.dwLowDateTime);
        let cpu_time = || {
            let [mut created, mut exited, mut kernel, mut user] = [FILETIME::default(); 4];
            // SAFETY: the pseudo-handle is always valid and all four are valid out-pointers.
            unsafe {
                GetProcessTimes(
                    GetCurrentProcess(),
                    &mut created,
                    &mut exited,
                    &mut kernel,
                    &mut user,
                )
            }
            .expect("a process can read its own times");
            (ticks(created), ticks(kernel) + ticks(user))
        };

        let mut query = ProcessQuery::default();
        let (created, before) = cpu_time();
        let bytes = query.run().expect("the process list is always readable");
        let (_, after) = cpu_time();
        let this = Processes::new(bytes, bytes.as_ptr().addr() as u64)
            .find(|p| p.pid == u64::from(std::process::id()))
            .expect("this process is running");

        let exe = std::env::current_exe().unwrap();
        let name: String = this.name.chars().collect();
        assert_eq!(Some(name.as_str()), exe.file_name().unwrap().to_str());
        assert_eq!(this.created, created);
        assert!((before..=after).contains(&this.cpu_time));
        assert!(this.memory > 0);
    }

    #[test]
    fn group_always_has_five_slots() {
        let two = pairs(&[("x", 9.0), ("y", 4.0)]);
        let group = build_group(Some(&two), &two);
        assert_eq!(group.sensors.len(), 4 * TOP);
        let value = |id: &str| group.sensor(id).unwrap().value.clone();
        assert_eq!(value("top_cpu/1/name"), Some(Value::Text("x".into())));
        assert_eq!(value("top_ram/2/used"), Some(Value::Number(4.0)));
        for rank in 3..=TOP {
            for id in [
                "top_cpu/{}/name",
                "top_cpu/{}/load",
                "top_ram/{}/name",
                "top_ram/{}/used",
            ] {
                assert_eq!(value(&id.replace("{}", &rank.to_string())), None, "{id}");
            }
        }
    }

    #[test]
    fn unknown_cpu_load_leaves_cpu_slots_empty() {
        let group = build_group(None, &pairs(&[("x", 1.0)]));
        assert_eq!(group.sensors.len(), 4 * TOP);
        for rank in 1..=TOP {
            for id in [
                format!("top_cpu/{rank}/name"),
                format!("top_cpu/{rank}/load"),
            ] {
                assert_eq!(group.sensor(&id).unwrap().value, None, "{id}");
            }
        }
        assert!(group.sensor("top_ram/1/name").unwrap().value.is_some());
        assert!(group.sensor("top_ram/1/used").unwrap().value.is_some());
    }

    #[test]
    fn schedule() {
        let collector = ProcessesCollector::new();
        assert_eq!(collector.name(), "processes");
        assert_eq!(collector.interval(), Duration::from_secs(2));
        assert_eq!(collector.discover_interval(), None);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = ProcessesCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for sample in 0..2 {
            std::thread::sleep(MIN_ELAPSED);
            let mut out = Output::default();
            collector.collect(&mut out);
            for group in out.groups() {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
            let group = &out.groups()[0];
            assert_eq!(group.sensors.len(), 4 * TOP);
            assert!(group.sensor("top_ram/1/used").unwrap().value.is_some());
            match group.sensor("top_cpu/1/load").unwrap().value {
                None => assert_eq!(sample, 0, "a load is known from the second sample on"),
                Some(Value::Number(load)) => {
                    assert_eq!(sample, 1, "a load needs two samples");
                    assert!((0.0..=100.0).contains(&load), "{load}");
                }
                ref other => panic!("unexpected value {other:?}"),
            }
        }
    }
}
