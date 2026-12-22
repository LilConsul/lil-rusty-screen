//! Small safe wrapper over Windows performance counters (PDH), the data
//! source behind Task Manager and Performance Monitor.

use std::marker::PhantomData;

use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_INVALID_DATA, PDH_CSTATUS_NO_INSTANCE, PDH_FMT, PDH_FMT_COUNTERVALUE,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PDH_RAW_COUNTER_ITEM_W, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue,
    PdhGetRawCounterArrayW, PdhOpenQueryW,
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

    /// The instances of a wildcard counter that have a valid value, as
    /// `(instance name, value)`. `None` if PDH returns no array, as for a rate counter
    /// after its first sample.
    pub(crate) fn values(&self, counter: Counter, format: Format) -> Option<Vec<(String, f64)>> {
        self.formatted(counter, format).ok()
    }

    /// Like [`values`](Self::values), but tells "no instance has a valid value yet" (an
    /// empty list) from a failure of the counter.
    pub(crate) fn try_values(
        &self,
        counter: Counter,
        format: Format,
    ) -> windows::core::Result<Vec<(String, f64)>> {
        match self.formatted(counter, format) {
            Err(PDH_CSTATUS_INVALID_DATA) => Ok(Vec::new()),
            result => result.map_err(pdh_error),
        }
    }

    /// The names of all instances of a wildcard counter in the last sample, whether or not
    /// they have a valid value. Unlike the values of a rate counter, they are known from
    /// the first sample on.
    pub(crate) fn instances(&self, counter: Counter) -> windows::core::Result<Vec<String>> {
        let array = Array::<PDH_RAW_COUNTER_ITEM_W>::read(|size, count, items| {
            // SAFETY: `counter` belongs to this open query; `read` passes valid
            // out-pointers and either no buffer or one of `size` bytes.
            unsafe { PdhGetRawCounterArrayW(counter.0, size, count, items) }
        })
        .map_err(pdh_error)?;
        let names = array.items().iter().map(|item| {
            // SAFETY: PDH set `szName` to a null-terminated wide string inside the buffer
            // that `array` keeps alive.
            unsafe { item.szName.to_string() }.unwrap_or_default()
        });
        Ok(names.collect())
    }

    /// The valid values of a wildcard counter, or the PDH status if there is no array.
    fn formatted(&self, counter: Counter, format: Format) -> Result<Vec<(String, f64)>, u32> {
        let array = Array::<PDH_FMT_COUNTERVALUE_ITEM_W>::read(|size, count, items| {
            // SAFETY: `counter` belongs to this open query; `read` passes valid
            // out-pointers and either no buffer or one of `size` bytes.
            unsafe { PdhGetFormattedCounterArrayW(counter.0, format.pdh(), size, count, items) }
        })?;
        let values = array
            .items()
            .iter()
            .filter(|item| item.FmtValue.CStatus == ERROR_SUCCESS.0)
            .map(|item| {
                // SAFETY: PDH set `szName` to a null-terminated wide string inside the
                // buffer that `array` keeps alive.
                let name = unsafe { item.szName.to_string() }.unwrap_or_default();
                // SAFETY: the union variant matches the format we asked for.
                (name, unsafe { read_union(&item.FmtValue, format) })
            });
        Ok(values.collect())
    }
}

/// The items PDH wrote for a wildcard counter, followed by the names they point to.
struct Array<T> {
    /// `u64` elements keep the buffer aligned for the items, which contain pointers.
    buffer: Vec<u64>,
    count: usize,
    item: PhantomData<T>,
}

impl<T> Array<T> {
    /// Fills an array with `get`, one of the `PdhGet…CounterArrayW` functions for items of
    /// type `T`, called as `get(size in bytes, item count, buffer)`. `Err` is the PDH
    /// status.
    fn read(get: impl Fn(&mut u32, &mut u32, Option<*mut T>) -> u32) -> Result<Self, u32> {
        const { assert!(align_of::<T>() <= align_of::<u64>()) };
        // The instance set can grow between sizing and filling (a process starts using
        // the GPU), which PDH reports as `PDH_MORE_DATA`: size again, once.
        let mut attempts = 2;
        loop {
            let (mut size, mut count) = (0u32, 0u32);
            // A first call with no buffer only reports the required size.
            let status = get(&mut size, &mut count, None);
            if size == 0 {
                return Err(if status == ERROR_SUCCESS.0 {
                    PDH_CSTATUS_NO_INSTANCE
                } else {
                    status
                });
            }
            let mut buffer = vec![0u64; (size as usize).div_ceil(8)];
            let status = get(&mut size, &mut count, Some(buffer.as_mut_ptr().cast()));
            attempts -= 1;
            match status {
                s if s == ERROR_SUCCESS.0 && count > 0 => {
                    return Ok(Self {
                        buffer,
                        count: count as usize,
                        item: PhantomData,
                    });
                }
                s if s == ERROR_SUCCESS.0 => return Err(PDH_CSTATUS_NO_INSTANCE),
                PDH_MORE_DATA if attempts > 0 => {}
                status => return Err(status),
            }
        }
    }

    fn items(&self) -> &[T] {
        // SAFETY: on success PDH wrote `count` items of type `T` at the start of the
        // buffer, which is aligned for them and lives as long as the returned slice.
        unsafe { std::slice::from_raw_parts(self.buffer.as_ptr().cast(), self.count) }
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

/// The error for a failure `status` of a PDH call.
fn pdh_error(status: u32) -> windows::core::Error {
    WIN32_ERROR(status).into()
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
