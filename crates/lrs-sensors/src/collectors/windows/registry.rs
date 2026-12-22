//! Reading short strings from the machine-wide registry.

use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::PCWSTR;

/// The trimmed string `value` under `HKEY_LOCAL_MACHINE\<key>`, or `None` when it is
/// missing, empty, not a string or longer than 127 characters.
///
/// Both names must be null-terminated, as the [`windows::core::w!`] literals are.
pub(crate) fn read_string(key: PCWSTR, value: PCWSTR) -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: the key and value names are null-terminated wide strings (see above), and
    // `buffer` is writable for `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key,
            value,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    if status.is_err() {
        return None;
    }
    // `bytes` includes the terminating null.
    let len = (bytes as usize / 2).saturating_sub(1).min(buffer.len());
    let text = String::from_utf16_lossy(&buffer[..len]);
    let text = text.trim();
    (!text.is_empty()).then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::w;

    #[test]
    fn reads_an_existing_value_and_reports_a_missing_one() {
        let key = w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion");
        let build = read_string(key, w!("CurrentBuildNumber")).expect("present on every Windows");
        assert!(build.parse::<u32>().is_ok(), "{build}");
        assert_eq!(read_string(key, w!("lil-rusty-screen-no-such-value")), None);
    }
}
