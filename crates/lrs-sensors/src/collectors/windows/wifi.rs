//! The `wifi` collector: SSID, signal quality and link rates of the connected Wi-Fi
//! adapters, added to the adapters' `network` groups.

use std::time::Duration;

use windows::Win32::Foundation::{
    ERROR_ACCESS_DENIED, ERROR_INVALID_DATA, ERROR_INVALID_STATE, ERROR_SERVICE_DOES_NOT_EXIST,
    ERROR_SERVICE_NOT_ACTIVE, HANDLE,
};
use windows::Win32::NetworkManagement::WiFi::{
    WLAN_CONNECTION_ATTRIBUTES, WLAN_INTERFACE_INFO, WLAN_INTERFACE_INFO_LIST, WlanCloseHandle,
    WlanEnumInterfaces, WlanFreeMemory, WlanOpenHandle, WlanQueryInterface,
    wlan_interface_state_connected, wlan_intf_opcode_current_connection,
};

use crate::collector::{Collector, CollectorError, Output};
use crate::collectors::windows::network;
use crate::model::{GroupKind, Kind};

/// The WLAN client API version this collector speaks (Vista and later).
const CLIENT_VERSION: u32 = 2;

/// Reads the connection of the connected Wi-Fi interfaces.
///
/// The sensors are added to the adapter's group published by the `network`
/// collector (see [`Output::extend`]); a Wi-Fi adapter that `network` does not
/// publish, for example one without an IP address, shows nothing. A machine without
/// Wi-Fi (the WLAN AutoConfig service is missing or stopped) publishes nothing and no
/// note.
///
/// [`new`](Self::new) does no I/O.
#[derive(Debug, Default)]
pub struct WifiCollector {
    /// The WLAN client, kept open between samples. `None` until `discover` succeeds, on
    /// a machine without Wi-Fi, and after an enumeration error until the next `discover`
    /// opens a new one: the handle goes stale when the WLAN service restarts.
    client: Option<Client>,
}

impl WifiCollector {
    /// Creates the collector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// Why the WLAN client could not be opened.
#[derive(Debug, PartialEq, Eq)]
enum OpenError {
    /// This machine has no usable Wi-Fi.
    NoWifi,
    /// Any other failure, with its Win32 error code.
    Failed(u32),
}

/// Sorts a `WlanOpenHandle` error code into "no Wi-Fi here" and a real failure.
fn classify_open_error(code: u32) -> OpenError {
    if code == ERROR_SERVICE_NOT_ACTIVE.0 || code == ERROR_SERVICE_DOES_NOT_EXIST.0 {
        OpenError::NoWifi
    } else {
        OpenError::Failed(code)
    }
}

/// An open WLAN client handle, closed on drop.
#[derive(Debug)]
struct Client(HANDLE);

impl Client {
    fn open() -> Result<Self, OpenError> {
        let mut negotiated = 0_u32;
        let mut handle = HANDLE::default();
        // SAFETY: both out pointers are valid for the call; on success the handle is
        // owned by the returned wrapper and closed exactly once in `Drop`.
        let status = unsafe { WlanOpenHandle(CLIENT_VERSION, None, &mut negotiated, &mut handle) };
        if status != 0 {
            return Err(classify_open_error(status));
        }
        Ok(Self(handle))
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // SAFETY: the handle came from `WlanOpenHandle` and is closed exactly once.
        unsafe { WlanCloseHandle(self.0, None) };
    }
}

// SAFETY: a WLAN client handle is an opaque id into the WLAN service, usable from
// any thread; the collector is its only owner and never shares it.
unsafe impl Send for Client {}

/// A buffer allocated by a `Wlan*` function, freed with `WlanFreeMemory` on drop.
struct WlanMemory(*mut core::ffi::c_void);

impl Drop for WlanMemory {
    fn drop(&mut self) {
        // SAFETY: the pointer was returned by a `Wlan*` function and is freed once.
        unsafe { WlanFreeMemory(self.0.cast_const()) };
    }
}

/// The GUIDs of the interfaces that are connected to a network, or the Win32 error
/// code when the interfaces cannot be listed.
fn connected_interfaces(client: &Client) -> Result<Vec<windows::core::GUID>, u32> {
    let mut list = std::ptr::null_mut::<WLAN_INTERFACE_INFO_LIST>();
    // SAFETY: the handle is open and `list` is a valid out pointer.
    let status = unsafe { WlanEnumInterfaces(client.0, None, &mut list) };
    if status != 0 {
        return Err(status);
    }
    if list.is_null() {
        return Ok(Vec::new());
    }
    let memory = WlanMemory(list.cast());
    // SAFETY: the list is live until `memory` drops; its header is always present.
    let count = unsafe { (*list).dwNumberOfItems } as usize;
    // SAFETY: the API lays out `dwNumberOfItems` entries contiguously from
    // `InterfaceInfo`, all inside the allocation owned by `memory`.
    let items: &[WLAN_INTERFACE_INFO] = unsafe {
        let first = std::ptr::addr_of!((*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>();
        std::slice::from_raw_parts(first, count)
    };
    let guids = items
        .iter()
        .filter(|item| item.isState == wlan_interface_state_connected)
        .map(|item| item.InterfaceGuid)
        .collect();
    drop(memory);
    Ok(guids)
}

/// The current connection of one interface.
#[derive(Debug, Clone, PartialEq)]
struct Connection {
    ssid: String,
    /// Signal quality, 0-100.
    signal: u32,
    /// Receive and transmit rates in kbit/s.
    rx_kbit: u32,
    tx_kbit: u32,
}

/// Whether a `WlanQueryInterface` error code is the expected "the interface
/// disconnected since it was listed" (`ERROR_INVALID_STATE`) rather than a failure.
fn is_disconnected(code: u32) -> bool {
    code == ERROR_INVALID_STATE.0
}

/// The note for a failed `function`. Windows 11 refuses Wi-Fi details to programs without
/// location access, which the user can fix, so that error is explained.
fn failure_note(function: &str, code: u32) -> String {
    if code == ERROR_ACCESS_DENIED.0 {
        "Wi-Fi details need location access (Settings > Privacy & security > Location)".to_owned()
    } else {
        format!("{function} failed with error {code}")
    }
}

/// Queries the current connection of `guid`: `Ok(None)` when the interface
/// disconnected since it was listed, `Err` with the Win32 error code otherwise
/// (`ERROR_INVALID_DATA` for a null or too-small result).
fn query_connection(
    client: &Client,
    guid: &windows::core::GUID,
) -> Result<Option<Connection>, u32> {
    let mut size = 0_u32;
    let mut data = std::ptr::null_mut::<core::ffi::c_void>();
    // SAFETY: the handle is open; `guid`, `size` and `data` are valid for the call.
    let status = unsafe {
        WlanQueryInterface(
            client.0,
            guid,
            wlan_intf_opcode_current_connection,
            None,
            &mut size,
            &mut data,
            None,
        )
    };
    if status != 0 {
        return if is_disconnected(status) {
            Ok(None)
        } else {
            Err(status)
        };
    }
    if data.is_null() {
        return Err(ERROR_INVALID_DATA.0);
    }
    let memory = WlanMemory(data);
    if (size as usize) < size_of::<WLAN_CONNECTION_ATTRIBUTES>() {
        return Err(ERROR_INVALID_DATA.0);
    }
    // SAFETY: the API returned at least `size_of::<WLAN_CONNECTION_ATTRIBUTES>()`
    // bytes at `data`, which `memory` keeps alive; the read is unaligned-safe.
    let attributes = unsafe { data.cast::<WLAN_CONNECTION_ATTRIBUTES>().read_unaligned() };
    drop(memory);
    let association = attributes.wlanAssociationAttributes;
    Ok(Some(Connection {
        ssid: ssid(
            &association.dot11Ssid.ucSSID,
            association.dot11Ssid.uSSIDLength,
        ),
        signal: association.wlanSignalQuality,
        rx_kbit: association.ulRxRate,
        tx_kbit: association.ulTxRate,
    }))
}

/// The SSID: the first `length` bytes of `buffer` (clamped to the buffer), lossy UTF-8.
fn ssid(buffer: &[u8], length: u32) -> String {
    let length = (length as usize).min(buffer.len());
    String::from_utf8_lossy(&buffer[..length]).into_owned()
}

/// Converts a rate in kbit/s to bytes per second.
fn kbit_to_bytes(kbit: u32) -> f64 {
    f64::from(kbit) * 1000.0 / 8.0
}

impl Collector for WifiCollector {
    fn name(&self) -> &'static str {
        "wifi"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        if self.client.is_some() {
            return Ok(());
        }
        self.client = match Client::open() {
            Ok(client) => Some(client),
            Err(OpenError::NoWifi) => None,
            Err(OpenError::Failed(code)) => {
                return Err(CollectorError::new(format!(
                    "WlanOpenHandle failed with error {code}"
                )));
            }
        };
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let Some(client) = &self.client else {
            return;
        };
        let guids = match connected_interfaces(client) {
            Ok(guids) => guids,
            Err(code) => {
                out.note(failure_note("WlanEnumInterfaces", code));
                self.client = None;
                return;
            }
        };
        for guid in guids {
            let connection = match query_connection(client, &guid) {
                Ok(Some(connection)) => connection,
                Ok(None) => continue,
                Err(code) => {
                    out.note(failure_note("WlanQueryInterface", code));
                    continue;
                }
            };
            let group = out.extend(network::group_id(&guid), GroupKind::Network);
            group.text("wifi/ssid", "Wi-Fi network", Some(connection.ssid));
            group.number(
                "wifi/signal",
                "Wi-Fi signal",
                Kind::Ratio,
                Some(f64::from(connection.signal)),
            );
            group.number(
                "wifi/rx_rate",
                "Wi-Fi receive rate",
                Kind::Throughput,
                Some(kbit_to_bytes(connection.rx_kbit)),
            );
            group.number(
                "wifi/tx_rate",
                "Wi-Fi transmit rate",
                Kind::Throughput,
                Some(kbit_to_bytes(connection.tx_kbit)),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::collector::{Collector, Output};
    use crate::model::{is_valid_group_id, is_valid_id};

    #[test]
    fn missing_wlan_service_is_not_an_error() {
        assert_eq!(classify_open_error(1062), OpenError::NoWifi);
        assert_eq!(classify_open_error(1060), OpenError::NoWifi);
        assert_eq!(classify_open_error(5), OpenError::Failed(5));
    }

    #[test]
    fn disconnected_interface_is_not_a_failure() {
        assert!(is_disconnected(5023));
        assert!(!is_disconnected(5));
    }

    #[test]
    fn access_denied_points_to_the_location_setting() {
        let note = failure_note("WlanQueryInterface", ERROR_ACCESS_DENIED.0);
        assert!(note.contains("location access"), "{note}");
        assert_eq!(
            failure_note("WlanEnumInterfaces", 6),
            "WlanEnumInterfaces failed with error 6"
        );
    }

    #[test]
    fn ssid_uses_declared_length() {
        assert_eq!(ssid(&[b'h', b'o', b'm', b'e', 0, 0], 4), "home");
        assert_eq!(ssid(b"ab", 32), "ab");
    }

    #[test]
    fn kbit_rate_to_bytes() {
        assert_eq!(kbit_to_bytes(866_700), 108_337_500.0);
    }

    #[test]
    fn schedule() {
        let collector = WifiCollector::new();
        assert_eq!(collector.name(), "wifi");
        assert_eq!(collector.interval(), Duration::from_secs(5));
        assert_eq!(collector.discover_interval(), Some(Duration::from_secs(5)));
    }

    #[test]
    fn enumeration_error_drops_the_client() {
        // A null handle makes every WLAN call fail, as a stale one does.
        let mut collector = WifiCollector {
            client: Some(Client(HANDLE::default())),
        };
        let mut out = Output::default();
        collector.collect(&mut out);
        assert_eq!(out.notes().len(), 1);
        assert!(collector.client.is_none(), "the next discover must reopen");
    }

    #[test]
    fn discover_keeps_a_working_client() {
        let mut collector = WifiCollector::new();
        if collector.discover().is_err() {
            return;
        }
        let handle = |collector: &WifiCollector| collector.client.as_ref().map(|c| c.0);
        let first = handle(&collector);
        collector.discover().unwrap();
        assert_eq!(handle(&collector), first);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = WifiCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for _ in 0..2 {
            let mut out = Output::default();
            collector.collect(&mut out);
            assert!(out.groups().is_empty(), "wifi only extends groups");
            for group in out.extensions() {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
        }
    }
}
