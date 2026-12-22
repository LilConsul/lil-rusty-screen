//! Collectors that read the hardware through Windows.

pub mod cpu;
pub mod disk_health;
pub mod disk_io;
pub mod gpu;
pub mod memory;
pub mod network;
pub mod ping;
pub mod processes;
pub(crate) mod storage;
pub mod system;
pub mod volume;
pub mod wifi;

mod pdh;
mod registry;
