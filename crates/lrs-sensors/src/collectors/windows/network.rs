//! The `network` collector: per active network adapter, its throughput, traffic
//! totals, link speed, addresses and MAC.

use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL,
    IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};
use windows::core::GUID;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

/// `FilterInterface` in `MIB_IF_ROW2::InterfaceAndOperStatusFlags` (bit 1): the row
/// is a lightweight filter driver layered on a real adapter, not an adapter.
const FILTER_INTERFACE: u8 = 0b10;

/// `ReceiveLinkSpeed` value meaning "unknown".
const LINK_SPEED_UNKNOWN: u64 = u64::MAX;

/// Reads the state and traffic of the active network adapters.
///
/// Publishes one group per adapter that is up, excluding loopback, filter drivers
/// and tunnel pseudo-adapters (Teredo, 6to4, IP-HTTPS); VPN adapters stay. The group
/// id comes from the adapter GUID (see [`group_id`]). Adapters are listed on every
/// [`collect`](Collector::collect), so a plugged or unplugged adapter appears or
/// disappears without a rediscovery. Rates are computed from the byte counters of the
/// previous `collect`, so the first sample of an adapter has no `down`/`up`.
///
/// [`new`](Self::new) does no I/O.
#[derive(Debug, Default)]
pub struct NetworkCollector {
    /// Counters of the previous sample, by adapter GUID.
    previous: HashMap<u128, Sample>,
}

/// Byte counters of one adapter at one instant.
#[derive(Debug, Clone, Copy)]
struct Sample {
    at: Instant,
    received: u64,
    sent: u64,
}

impl NetworkCollector {
    /// Creates the collector.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// The id of the group of the adapter `guid`: `net:` followed by the GUID in
/// lowercase hyphenated hex without braces, for example
/// `net:4d36e972-e325-11ce-bfc1-08002be10318`.
///
/// Every collector that publishes or extends a network adapter group (`network`,
/// `wifi`) must use this function so the ids agree.
pub(crate) fn group_id(guid: &GUID) -> String {
    let v = guid.to_u128();
    format!(
        "net:{:08x}-{:04x}-{:04x}-{:04x}-{:012x}",
        (v >> 96) as u32,
        (v >> 80) as u16,
        (v >> 64) as u16,
        (v >> 48) as u16,
        v & 0xffff_ffff_ffff
    )
}

/// Parses an `IP_ADAPTER_ADDRESSES::AdapterName` (`"{GUID}"`).
fn parse_adapter_name(name: &str) -> Option<GUID> {
    let hex: String = name
        .trim()
        .strip_prefix('{')?
        .strip_suffix('}')?
        .chars()
        .filter(|&c| c != '-')
        .collect();
    if hex.len() != 32 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(&hex, 16).ok().map(GUID::from_u128)
}

/// Bytes per second between two counter readings; `None` when no time passed or the
/// counter went backwards (an adapter reset).
fn rate(previous: u64, current: u64, elapsed: Duration) -> Option<f64> {
    let seconds = elapsed.as_secs_f64();
    (seconds > 0.0 && current >= previous).then(|| (current - previous) as f64 / seconds)
}

/// A MAC address as `aa:bb:cc:dd:ee:ff`; `None` for an adapter without one.
fn mac(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let parts: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Some(parts.join(":"))
}

/// Whether the address is in `fe80::/10`.
fn is_link_local(address: &Ipv6Addr) -> bool {
    address.segments()[0] & 0xffc0 == 0xfe80
}

/// The first IPv6 address that is not link-local, else the first link-local one.
fn pick_v6(addresses: &[Ipv6Addr]) -> Option<Ipv6Addr> {
    addresses
        .iter()
        .find(|a| !is_link_local(a))
        .or_else(|| addresses.first())
        .copied()
}

/// Decodes a NUL-terminated UTF-16 buffer.
fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// Converts a socket address to an IP address; `None` for other families or a
/// truncated structure.
///
/// # Safety
///
/// `address.lpSockaddr` must be null or point to at least `address.iSockaddrLength`
/// readable bytes.
unsafe fn ip_from_socket_address(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
    if address.lpSockaddr.is_null() {
        return None;
    }
    let length = usize::try_from(address.iSockaddrLength).ok()?;
    // The family field must be inside the reported bytes before it is read.
    if length < size_of::<ADDRESS_FAMILY>() {
        return None;
    }
    // SAFETY: the pointer is non-null and, per the contract, covers `length` bytes,
    // which is checked against each structure's size before it is read.
    unsafe {
        let family = address.lpSockaddr.cast::<ADDRESS_FAMILY>().read_unaligned();
        if family == AF_INET && length >= size_of::<SOCKADDR_IN>() {
            let sa = address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned();
            Some(IpAddr::V4(Ipv4Addr::from(
                sa.sin_addr.S_un.S_addr.to_ne_bytes(),
            )))
        } else if family == AF_INET6 && length >= size_of::<SOCKADDR_IN6>() {
            let sa = address.lpSockaddr.cast::<SOCKADDR_IN6>().read_unaligned();
            Some(IpAddr::V6(Ipv6Addr::from(sa.sin6_addr.u.Byte)))
        } else {
            None
        }
    }
}

/// The unicast addresses of one adapter.
#[derive(Debug, Default)]
struct Addresses {
    v4: Option<Ipv4Addr>,
    v6: Vec<Ipv6Addr>,
}

impl Addresses {
    /// Whether the adapter has any unicast address. An adapter without one (the
    /// "WAN Miniport" pseudo-interfaces, for example) is up but carries no traffic
    /// a user cares about, so it is not published; a connected VPN has an address
    /// and stays.
    fn any(&self) -> bool {
        self.v4.is_some() || !self.v6.is_empty()
    }
}

/// Reads the unicast addresses of every adapter, by adapter GUID.
///
/// Fails with the Win32 error code when the list cannot be read.
fn read_addresses() -> Result<HashMap<u128, Addresses>, u32> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024_u32;
    // `u64` elements give the 8-byte alignment `IP_ADAPTER_ADDRESSES_LH` needs.
    let mut buffer: Vec<u64> = Vec::new();
    // The adapter list can grow between the sizing and the filling call.
    for _ in 0..4 {
        buffer.resize((size as usize).div_ceil(8), 0);
        let head = buffer.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        // SAFETY: `head` points to a live, zeroed buffer of at least `size` bytes and
        // `size` is a valid out pointer; both outlive the call.
        let status =
            unsafe { GetAdaptersAddresses(AF_UNSPEC.0.into(), flags, None, Some(head), &mut size) };
        if status == ERROR_BUFFER_OVERFLOW.0 {
            continue;
        }
        if status == ERROR_NO_DATA.0 {
            // No adapters at all is a legitimate answer.
            return Ok(HashMap::new());
        }
        if status != 0 {
            return Err(status);
        }
        let mut result = HashMap::new();
        let mut adapter = head.cast_const();
        while !adapter.is_null() {
            // SAFETY: the API filled a valid linked list inside `buffer`, which is
            // alive for the whole walk; `Next` is null at the end.
            let row = unsafe { &*adapter };
            // SAFETY: `AdapterName` is a NUL-terminated ANSI string in `buffer`.
            let name = unsafe { row.AdapterName.to_string() }.unwrap_or_default();
            if let Some(guid) = parse_adapter_name(&name) {
                result.entry(guid.to_u128()).or_insert_with(|| {
                    // SAFETY: the unicast list lives in `buffer` and ends with null.
                    unsafe { unicast_addresses(row) }
                });
            }
            adapter = row.Next;
        }
        return Ok(result);
    }
    Err(ERROR_BUFFER_OVERFLOW.0)
}

/// Collects the IPv4 (first) and IPv6 unicast addresses of an adapter row.
///
/// # Safety
///
/// The row's `FirstUnicastAddress` list must be valid and null-terminated.
unsafe fn unicast_addresses(row: &IP_ADAPTER_ADDRESSES_LH) -> Addresses {
    let mut addresses = Addresses::default();
    let mut node = row.FirstUnicastAddress;
    while !node.is_null() {
        // SAFETY: `node` is a valid list node per the contract.
        let unicast = unsafe { &*node };
        // SAFETY: the socket address points into the same buffer as the node.
        match unsafe { ip_from_socket_address(&unicast.Address) } {
            Some(IpAddr::V4(v4)) => {
                addresses.v4.get_or_insert(v4);
            }
            Some(IpAddr::V6(v6)) => addresses.v6.push(v6),
            None => {}
        }
        node = unicast.Next;
    }
    addresses
}

/// Owns a table returned by `GetIfTable2` and frees it on drop.
struct IfTable(*mut MIB_IF_TABLE2);

impl IfTable {
    fn read() -> Result<Self, CollectorError> {
        let mut table = std::ptr::null_mut();
        // SAFETY: `table` is a valid out pointer; on success the API returns a table
        // that this wrapper frees with `FreeMibTable`.
        let status = unsafe { GetIfTable2(&mut table) };
        if status.0 != 0 || table.is_null() {
            return Err(CollectorError::new(format!(
                "GetIfTable2 failed with error {}",
                status.0
            )));
        }
        Ok(Self(table))
    }

    fn rows(&self) -> &[MIB_IF_ROW2] {
        // SAFETY: the table is live until `self` drops and holds `NumEntries` rows
        // laid out contiguously from `Table`.
        unsafe {
            let first = std::ptr::addr_of!((*self.0).Table).cast::<MIB_IF_ROW2>();
            std::slice::from_raw_parts(first, (*self.0).NumEntries as usize)
        }
    }
}

impl Drop for IfTable {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `GetIfTable2` and is freed exactly once.
        unsafe { FreeMibTable(self.0.cast_const().cast()) };
    }
}

/// Whether the row is a user-visible adapter that is up.
fn is_published(row: &MIB_IF_ROW2) -> bool {
    row.OperStatus == IfOperStatusUp
        && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
        && row.Type != IF_TYPE_TUNNEL
        && row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0
}

impl Collector for NetworkCollector {
    fn name(&self) -> &'static str {
        "network"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

    /// Never rediscovers: `collect` lists the adapters itself.
    fn discover_interval(&self) -> Option<Duration> {
        None
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let table = match IfTable::read() {
            Ok(table) => table,
            Err(error) => {
                out.note(error.to_string());
                return;
            }
        };
        // Without the address list the "has an address" filter cannot be applied;
        // publish every adapter (addresses `None`) rather than none for this tick.
        let addresses = match read_addresses() {
            Ok(map) => Some(map),
            Err(code) => {
                out.note(format!("GetAdaptersAddresses failed with error {code}"));
                None
            }
        };
        let now = Instant::now();
        let mut seen = HashSet::new();

        for row in table.rows().iter().filter(|row| is_published(row)) {
            let key = row.InterfaceGuid.to_u128();
            let found = addresses.as_ref().and_then(|map| map.get(&key));
            if addresses.is_some() && !found.is_some_and(Addresses::any) {
                continue;
            }
            // Duplicate GUIDs keep the first row.
            if !seen.insert(key) {
                continue;
            }
            let (down, up) = match self.previous.get(&key) {
                Some(prev) => {
                    let elapsed = now.saturating_duration_since(prev.at);
                    (
                        rate(prev.received, row.InOctets, elapsed),
                        rate(prev.sent, row.OutOctets, elapsed),
                    )
                }
                None => (None, None),
            };
            self.previous.insert(
                key,
                Sample {
                    at: now,
                    received: row.InOctets,
                    sent: row.OutOctets,
                },
            );

            let group = out.group(
                group_id(&row.InterfaceGuid),
                GroupKind::Network,
                from_wide(&row.Alias),
            );
            group.text("adapter", "Adapter", Some(from_wide(&row.Description)));
            group.number("down", "Download", Kind::Throughput, down);
            group.number("up", "Upload", Kind::Throughput, up);
            group.number(
                "received",
                "Received",
                Kind::Data,
                Some(row.InOctets as f64),
            );
            group.number("sent", "Sent", Kind::Data, Some(row.OutOctets as f64));
            group.number(
                "link",
                "Link speed",
                Kind::Throughput,
                (row.ReceiveLinkSpeed != LINK_SPEED_UNKNOWN)
                    .then_some((row.ReceiveLinkSpeed / 8) as f64),
            );
            group.text(
                "ip/v4",
                "IPv4 address",
                found.and_then(|a| a.v4).map(|a| a.to_string()),
            );
            group.text(
                "ip/v6",
                "IPv6 address",
                found.and_then(|a| pick_v6(&a.v6)).map(|a| a.to_string()),
            );
            let length = (row.PhysicalAddressLength as usize).min(row.PhysicalAddress.len());
            if let Some(mac) = mac(&row.PhysicalAddress[..length]) {
                group.text("mac", "MAC address", Some(mac));
            }
        }

        // Forget adapters that went away so a returning one starts without a rate.
        self.previous.retain(|key, _| seen.contains(key));
    }
}

#[cfg(test)]
mod tests {
    use std::net::Ipv6Addr;
    use std::time::Duration;

    use windows::core::GUID;

    use super::*;
    use crate::collector::{Collector, Output};
    use crate::model::{is_valid_group_id, is_valid_id};

    #[test]
    fn group_id_is_lowercase_guid() {
        let id = group_id(&GUID::from_u128(0x4d36e972_e325_11ce_bfc1_08002be10318));
        assert_eq!(id, "net:4d36e972-e325-11ce-bfc1-08002be10318");
        assert!(is_valid_group_id(&id));
    }

    #[test]
    fn rate_is_bytes_per_second() {
        assert_eq!(rate(1_000, 3_000, Duration::from_secs(2)), Some(1_000.0));
    }

    #[test]
    fn rate_is_none_when_counter_goes_backwards() {
        assert_eq!(rate(5_000, 10, Duration::from_secs(1)), None);
        assert_eq!(rate(0, 10, Duration::ZERO), None);
    }

    #[test]
    fn mac_is_colon_hex() {
        assert_eq!(
            mac(&[0xAA, 0x0B, 0, 1, 2, 0xFF]).as_deref(),
            Some("aa:0b:00:01:02:ff")
        );
        assert_eq!(mac(&[]), None);
    }

    #[test]
    fn link_local_v6_is_last_resort() {
        let ll: Ipv6Addr = "fe80::1".parse().unwrap();
        let global: Ipv6Addr = "2001:db8::5".parse().unwrap();
        assert_eq!(pick_v6(&[ll, global]), Some(global));
        assert_eq!(pick_v6(&[ll]), Some(ll));
        assert_eq!(pick_v6(&[]), None);
    }

    #[test]
    fn adapter_needs_an_address_to_be_published() {
        assert!(!Addresses::default().any());
        let v4 = Addresses {
            v4: Some("192.168.1.2".parse().unwrap()),
            v6: Vec::new(),
        };
        let v6 = Addresses {
            v4: None,
            v6: vec!["fe80::1".parse().unwrap()],
        };
        assert!(v4.any());
        assert!(v6.any());
    }

    /// Runs the converter over `bytes` as if they were a socket address of `length`.
    fn convert(bytes: &mut [u8], length: i32) -> Option<IpAddr> {
        let address = SOCKET_ADDRESS {
            lpSockaddr: bytes.as_mut_ptr().cast(),
            iSockaddrLength: length,
        };
        // SAFETY: callers pass a buffer that covers `length` bytes (or a length
        // too small to be read at all).
        unsafe { ip_from_socket_address(&address) }
    }

    #[test]
    fn socket_addresses_convert_to_ips() {
        let mut v4 = [0_u8; size_of::<SOCKADDR_IN>()];
        v4[..2].copy_from_slice(&AF_INET.0.to_ne_bytes());
        v4[4..8].copy_from_slice(&[192, 168, 1, 7]);
        assert_eq!(
            convert(&mut v4, size_of::<SOCKADDR_IN>() as i32),
            Some(IpAddr::V4(Ipv4Addr::new(192, 168, 1, 7)))
        );

        let mut v6 = [0_u8; size_of::<SOCKADDR_IN6>()];
        v6[..2].copy_from_slice(&AF_INET6.0.to_ne_bytes());
        v6[8..24].copy_from_slice(&Ipv6Addr::LOCALHOST.octets());
        assert_eq!(
            convert(&mut v6, size_of::<SOCKADDR_IN6>() as i32),
            Some(IpAddr::V6(Ipv6Addr::LOCALHOST))
        );
    }

    #[test]
    fn truncated_or_foreign_socket_addresses_are_none() {
        let mut v4 = [0_u8; size_of::<SOCKADDR_IN>()];
        v4[..2].copy_from_slice(&AF_INET.0.to_ne_bytes());
        assert_eq!(convert(&mut v4, 0), None);
        assert_eq!(convert(&mut v4, 1), None);
        assert_eq!(convert(&mut v4, -1), None);
        assert_eq!(convert(&mut v4, size_of::<SOCKADDR_IN>() as i32 - 1), None);

        let mut foreign = [0_u8; size_of::<SOCKADDR_IN6>()];
        foreign[..2].copy_from_slice(&99_u16.to_ne_bytes());
        assert_eq!(
            convert(&mut foreign, size_of::<SOCKADDR_IN6>() as i32),
            None
        );

        let null = SOCKET_ADDRESS {
            lpSockaddr: std::ptr::null_mut(),
            iSockaddrLength: 16,
        };
        // SAFETY: a null pointer is explicitly allowed by the contract.
        assert_eq!(unsafe { ip_from_socket_address(&null) }, None);
    }

    #[test]
    fn adapter_name_parses_to_guid() {
        let guid = GUID::from_u128(0x4d36e972_e325_11ce_bfc1_08002be10318);
        assert_eq!(
            parse_adapter_name("{4D36E972-E325-11CE-BFC1-08002BE10318}"),
            Some(guid)
        );
        assert_eq!(parse_adapter_name("garbage"), None);
    }

    #[test]
    fn schedule_is_one_second_without_rediscovery() {
        let collector = NetworkCollector::new();
        assert_eq!(collector.interval(), Duration::from_secs(1));
        assert_eq!(collector.discover_interval(), None);
    }

    #[test]
    fn collects_on_this_machine() {
        let mut collector = NetworkCollector::new();
        if collector.discover().is_err() {
            return;
        }
        for _ in 0..2 {
            let mut out = Output::default();
            collector.collect(&mut out);
            for group in out.groups() {
                assert!(is_valid_group_id(&group.id), "{}", group.id);
                for sensor in &group.sensors {
                    assert!(is_valid_id(&sensor.id), "{}", sensor.id);
                }
            }
        }
    }
}
