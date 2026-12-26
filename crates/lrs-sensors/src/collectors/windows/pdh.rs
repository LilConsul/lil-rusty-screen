use windows::Win32::Foundation::{ERROR_SUCCESS, WIN32_ERROR};
use windows::Win32::System::Performance::{
    PDH_CSTATUS_INVALID_DATA, PDH_CSTATUS_NO_INSTANCE, PDH_FMT, PDH_FMT_COUNTERVALUE,
    PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_FMT_LARGE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PDH_RAW_COUNTER_ITEM_W, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhGetFormattedCounterValue,
    PdhGetRawCounterArrayW, PdhOpenQueryW,
};
use windows::core::PCWSTR;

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

/// Only meaningful with the query it was added to.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Counter(PDH_HCOUNTER);

// SAFETY: an opaque id into a `Send` query, used by PDH only while that query is alive.
unsafe impl Send for Counter {}

pub(crate) struct Query {
    handle: PDH_HQUERY,
    /// Kept for the next array. `u64` elements keep the pointer-bearing items aligned.
    buffer: Vec<u64>,
}

impl Query {
    pub(crate) fn open() -> windows::core::Result<Self> {
        let mut handle = PDH_HQUERY::default();
        // SAFETY: a null data source means live data; `handle` receives the query.
        pdh_ok(unsafe { PdhOpenQueryW(PCWSTR::null(), 0, &mut handle) })?;
        Ok(Self {
            handle,
            buffer: Vec::new(),
        })
    }

    /// Takes the English path, so it works in any Windows display language.
    pub(crate) fn add(&mut self, path: PCWSTR) -> windows::core::Result<Counter> {
        let mut counter = PDH_HCOUNTER::default();
        // SAFETY: the query is open and `path` is a valid null-terminated wide string.
        pdh_ok(unsafe { PdhAddEnglishCounterW(self.handle, path, 0, &mut counter) })?;
        Ok(Counter(counter))
    }

    /// Rate counters need two samples before they have a value.
    pub(crate) fn collect(&mut self) {
        // SAFETY: the query handle is open for the lifetime of `self`.
        unsafe { PdhCollectQueryData(self.handle) };
    }

    pub(crate) fn value(&self, counter: Counter, format: Format) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        // SAFETY: `counter` belongs to this open query and `value` is a valid out-pointer.
        let status =
            unsafe { PdhGetFormattedCounterValue(counter.0, format.pdh(), None, &mut value) };
        (status == ERROR_SUCCESS.0 && value.CStatus == ERROR_SUCCESS.0)
            // SAFETY: the union variant matches the format we asked for.
            .then(|| unsafe { read_union(&value, format) })
    }

    /// Valid instances only. `None` if there is no array, as for a rate counter's first sample.
    pub(crate) fn values(
        &mut self,
        counter: Counter,
        format: Format,
    ) -> Option<Vec<(String, f64)>> {
        self.formatted(counter, format).ok()
    }

    /// Like [`values`](Self::values), but without a `String` for each of maybe thousands of names.
    pub(crate) fn for_each(
        &mut self,
        counter: Counter,
        format: Format,
        mut visit: impl FnMut(&str, f64),
    ) -> Result<(), u32> {
        let items = read_array::<PDH_FMT_COUNTERVALUE_ITEM_W>(
            &mut self.buffer,
            // SAFETY: `counter` belongs to this open query; `read_array` passes valid out-pointers
            // and either no buffer or one of `size` bytes.
            |size, count, items| unsafe {
                PdhGetFormattedCounterArrayW(counter.0, format.pdh(), size, count, items)
            },
        )?;
        let mut name = String::new();
        for item in items {
            if item.FmtValue.CStatus != ERROR_SUCCESS.0 {
                continue;
            }
            // SAFETY: a null-terminated string inside the buffer that `items` borrows.
            let units = unsafe { item.szName.as_wide() };
            name.clear();
            let characters = char::decode_utf16(units.iter().copied());
            name.extend(characters.map(|c| c.unwrap_or(char::REPLACEMENT_CHARACTER)));
            // SAFETY: the union variant matches the format we asked for.
            visit(&name, unsafe { read_union(&item.FmtValue, format) });
        }
        Ok(())
    }

    /// Unlike [`values`](Self::values), "nothing valid yet" is an empty list, not an error.
    pub(crate) fn try_values(
        &mut self,
        counter: Counter,
        format: Format,
    ) -> windows::core::Result<Vec<(String, f64)>> {
        match self.formatted(counter, format) {
            Err(PDH_CSTATUS_INVALID_DATA) => Ok(Vec::new()),
            result => result.map_err(pdh_error),
        }
    }

    /// All instance names, valid or not; known from the first sample, unlike rate values.
    pub(crate) fn instances(&mut self, counter: Counter) -> windows::core::Result<Vec<String>> {
        let items = read_array::<PDH_RAW_COUNTER_ITEM_W>(
            &mut self.buffer,
            // SAFETY: as in `for_each`.
            |size, count, items| unsafe { PdhGetRawCounterArrayW(counter.0, size, count, items) },
        )
        .map_err(pdh_error)?;
        let names = items.iter().map(|item| {
            // SAFETY: a null-terminated string inside the buffer that `items` borrows.
            unsafe { item.szName.to_string() }.unwrap_or_default()
        });
        Ok(names.collect())
    }

    fn formatted(&mut self, counter: Counter, format: Format) -> Result<Vec<(String, f64)>, u32> {
        let mut values = Vec::new();
        self.for_each(counter, format, |name, value| {
            values.push((name.to_owned(), value));
        })?;
        Ok(values)
    }
}

/// Fills `buffer` with an array of PDH and what its items point to. Asking for the size costs as much as
/// the array, so that is only done when the array does not fit where the last one was.
fn read_array<T>(
    buffer: &mut Vec<u64>,
    get: impl Fn(&mut u32, &mut u32, Option<*mut T>) -> u32,
) -> Result<&[T], u32> {
    const { assert!(align_of::<T>() <= align_of::<u64>()) };
    // The instance set can grow between sizing and filling: size again, once.
    let mut sizings = 2;
    loop {
        if !buffer.is_empty() {
            let (mut size, mut count) = ((buffer.len() * 8) as u32, 0u32);
            let status = get(&mut size, &mut count, Some(buffer.as_mut_ptr().cast()));
            match status {
                s if s == ERROR_SUCCESS.0 && count > 0 => {
                    // SAFETY: PDH wrote `count` aligned items of `T` at the start of the buffer.
                    return Ok(unsafe {
                        std::slice::from_raw_parts(buffer.as_ptr().cast(), count as usize)
                    });
                }
                s if s == ERROR_SUCCESS.0 => return Err(PDH_CSTATUS_NO_INSTANCE),
                PDH_MORE_DATA if sizings > 0 => {}
                status => return Err(status),
            }
        }
        sizings -= 1;
        // The size that PDH reports for a buffer that is too small is not reliable.
        let (mut size, mut count) = (0u32, 0u32);
        let status = get(&mut size, &mut count, None);
        if size == 0 {
            return Err(if status == ERROR_SUCCESS.0 {
                PDH_CSTATUS_NO_INSTANCE
            } else {
                status
            });
        }
        // With room for a few new instances.
        let wanted = (size as usize).div_ceil(8);
        buffer.resize(wanted + wanted / 8, 0);
    }
}

// SAFETY: PDH query handles are process-wide, PDH serializes access to them, and
// the query has a single owner.
unsafe impl Send for Query {}

impl Drop for Query {
    fn drop(&mut self) {
        // SAFETY: we own the handle and close it once; this also frees its counters.
        unsafe { PdhCloseQuery(self.handle) };
    }
}

fn pdh_ok(status: u32) -> windows::core::Result<()> {
    WIN32_ERROR(status).ok()
}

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
