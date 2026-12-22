//! Small safe wrapper over Windows performance counters (PDH), the data
//! source behind Task Manager and Performance Monitor.

use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Performance::{
    PDH_FMT, PDH_FMT_COUNTERVALUE, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE,
    PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue, PdhOpenQueryW,
};
use windows::core::PCWSTR;

/// How to read a counter's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Format {
    Double,
    Large,
}

impl Format {
    fn pdh(self) -> PDH_FMT {
        match self {
            Format::Double => PDH_FMT_DOUBLE,
            Format::Large => PDH_FMT_LARGE,
        }
    }
}

/// A counter added to a [`Query`]. Only meaningful together with that query,
/// which frees it on drop.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Counter(PDH_HCOUNTER);

// SAFETY: a counter handle is an opaque id into its query, which is `Send`;
// it is only dereferenced by PDH while that query is alive.
unsafe impl Send for Counter {}

pub(crate) struct Query {
    handle: PDH_HQUERY,
}

impl Query {
    pub(crate) fn open() -> windows::core::Result<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null data source means "live data"; `handle` receives the query.
        pdh_ok(unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) })?;
        Ok(Self { handle })
    }

    /// Adds a counter by its English path, e.g. `\Processor Information(_Total)\% Processor Performance`,
    /// so it works on any Windows display language.
    pub(crate) fn add(&mut self, path: PCWSTR) -> windows::core::Result<Counter> {
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open and `path` is a valid null-terminated wide string.
        pdh_ok(unsafe { PdhAddEnglishCounterW(self.handle, path, 0, &mut counter) })?;
        Ok(Counter(counter))
    }

    /// Takes a new sample. Rate counters need two samples before they have a value.
    pub(crate) fn collect(&mut self) {
        // SAFETY: the query handle is open for the lifetime of `self`.
        unsafe { PdhCollectQueryData(self.handle) };
    }

    /// The value of a single-instance counter, or `None` if it has no valid value yet.
    pub(crate) fn value(&self, counter: Counter, format: Format) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: `counter` belongs to this open query and `value` is a valid out-pointer.
        let status =
            unsafe { PdhGetFormattedCounterValue(counter.0, format.pdh(), None, &mut value) };
        (status == ERROR_SUCCESS.0 && value.CStatus == ERROR_SUCCESS.0)
            // SAFETY: the union variant matches the format we asked for.
            .then(|| unsafe { read_union(&value, format) })
    }

    /// All instances of a wildcard counter as `(instance name, value)`.
    pub(crate) fn values(&self, counter: Counter, format: Format) -> Option<Vec<(String, f64)>> {
        // The instance set can grow between sizing and filling (a process starts using
        // the GPU), which PDH reports as `PDH_MORE_DATA`: size again, once.
        let mut attempts = 2;
        let (buffer, count) = loop {
            let mut size = 0u32;
            let mut count = 0u32;
            // SAFETY: a first call with no buffer only reports the required size.
            unsafe {
                PdhGetFormattedCounterArrayW(counter.0, format.pdh(), &mut size, &mut count, None)
            };
            if size == 0 || count == 0 {
                return None;
            }

            // `u64` elements keep the buffer aligned for the items, which contain pointers.
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let items_ptr = buffer.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();
            // SAFETY: the buffer is at least `size` bytes and suitably aligned.
            let status = unsafe {
                PdhGetFormattedCounterArrayW(
                    counter.0,
                    format.pdh(),
                    &mut size,
                    &mut count,
                    Some(items_ptr),
                )
            };
            attempts -= 1;
            match status {
                s if s == ERROR_SUCCESS.0 => break (buffer, count),
                PDH_MORE_DATA if attempts > 0 => continue,
                _ => return None,
            }
        };
        let items_ptr = buffer.as_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>();

        // SAFETY: on success PDH wrote `count` items at the start of the buffer, and
        // their name pointers point into the same buffer, which outlives this function body.
        let items = unsafe { std::slice::from_raw_parts(items_ptr, count as usize) };
        let values = items
            .iter()
            .filter(|item| item.FmtValue.CStatus == ERROR_SUCCESS.0)
            .map(|item| {
                // SAFETY: see above; `szName` is a valid null-terminated wide string.
                let name = unsafe { item.szName.to_string() }.unwrap_or_default();
                // SAFETY: the union variant matches the format we asked for.
                (name, unsafe { read_union(&item.FmtValue, format) })
            })
            .collect();
        Some(values)
    }
}

// SAFETY: PDH query handles are process-wide and PDH serializes access to them
// internally; the query is only ever used by one owner at a time, so it may be
// moved to another thread (a collector thread).
unsafe impl Send for Query {}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: we own the query handle and close it exactly once; this also frees its counters.
        unsafe { PdhCloseQuery(self.handle) };
    }
}

fn pdh_ok(status: u32) -> windows::core::Result<()> {
    WIN32_ERROR(status).ok()
}

/// # Safety
/// `value` must have been formatted with `format`.
unsafe fn read_union(value: &PDH_FMT_COUNTERVALUE, format: Format) -> f64 {
    // SAFETY: guaranteed by the caller.
    unsafe {
        match format {
            Format::Double => value.Anonymous.doubleValue,
            Format::Large => value.Anonymous.largeValue as f64,
        }
    }
}
