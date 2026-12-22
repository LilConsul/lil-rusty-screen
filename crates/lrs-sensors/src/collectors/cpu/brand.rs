//! The processor's marketing name, from the registry.

use windows::Win32::System::Registry::{HKEY_LOCAL_MACHINE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::w;

pub(super) fn read() -> Option<String> {
    let mut buffer = [0u16; 128];
    let mut bytes = std::mem::size_of_val(&buffer) as u32;
    // SAFETY: the key and value names are static wide strings, and `buffer` is
    // writable for `bytes` bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
            w!("ProcessorNameString"),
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
    let name = String::from_utf16_lossy(&buffer[..len]);
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}
