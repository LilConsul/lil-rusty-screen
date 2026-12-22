//! The processor's marketing name, from the registry.

use windows::core::w;

use crate::collectors::windows::registry;

pub(super) fn read() -> Option<String> {
    registry::read_string(
        w!(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0"),
        w!("ProcessorNameString"),
    )
}
