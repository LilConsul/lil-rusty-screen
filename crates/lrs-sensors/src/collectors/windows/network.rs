use std::collections::{HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_NO_DATA};
use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GAA_FLAG_SKIP_ANYCAST, GAA_FLAG_SKIP_DNS_SERVER, GAA_FLAG_SKIP_MULTICAST,
    GetAdaptersAddresses, GetBestInterface, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL,
    IP_ADAPTER_ADDRESSES_LH, MIB_IF_ROW2, MIB_IF_TABLE2,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{
    ADDRESS_FAMILY, AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_IN, SOCKADDR_IN6, SOCKET_ADDRESS,
};
use windows::core::GUID;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

/// `FilterInterface` bit of `InterfaceAndOperStatusFlags`: a filter driver, not an adapter.
const FILTER_INTERFACE: u8 = 0b10;

/// `HardwareInterface` bit of the same flags: a real adapter, not one of a VPN or virtual machine.
const HARDWARE_INTERFACE: u8 = 0b01;

const LINK_SPEED_UNKNOWN: u64 = u64::MAX;

/// Adapters are listed on every `collect`, so hot-plugging needs no rediscovery.
#[derive(Debug, Default)]
pub struct NetworkCollector {
    previous: HashMap<u128, Sample>,
}

#[derive(Debug, Clone, Copy)]
struct Sample {
    at: Instant,
    received: u64,
    sent: u64,
}

impl NetworkCollector {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }
}

/// `wifi` must use this too, so both collectors agree on the id.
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

/// `None` if no time passed or the counter went backwards (adapter reset).
fn rate(previous: u64, current: u64, elapsed: Duration) -> Option<f64> {
    let seconds = elapsed.as_secs_f64();
    (seconds > 0.0 && current >= previous).then(|| (current - previous) as f64 / seconds)
}

fn mac(bytes: &[u8]) -> Option<String> {
    if bytes.is_empty() {
        return None;
    }
    let parts: Vec<String> = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Some(parts.join(":"))
}

fn is_link_local(address: &Ipv6Addr) -> bool {
    address.segments()[0] & 0xffc0 == 0xfe80
}

fn pick_v6(addresses: &[Ipv6Addr]) -> Option<Ipv6Addr> {
    addresses
        .iter()
        .find(|a| !is_link_local(a))
        .or_else(|| addresses.first())
        .copied()
}

fn from_wide(buffer: &[u16]) -> String {
    let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
    String::from_utf16_lossy(&buffer[..end])
}

/// # Safety
///
/// `address.lpSockaddr` must be null or readable for `address.iSockaddrLength` bytes.
unsafe fn ip_from_socket_address(address: &SOCKET_ADDRESS) -> Option<IpAddr> {
    if address.lpSockaddr.is_null() {
        return None;
    }
    let length = usize::try_from(address.iSockaddrLength).ok()?;
    if length < size_of::<ADDRESS_FAMILY>() {
        return None;
    }
    // SAFETY: non-null and readable for `length` bytes, which is checked against each
    // structure's size before it is read.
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

#[derive(Debug, Default)]
struct Addresses {
    v4: Option<Ipv4Addr>,
    v6: Vec<Ipv6Addr>,
}

impl Addresses {
    /// Adapters without an address (the "WAN Miniport" pseudo-interfaces) are up but carry
    /// no traffic a user cares about.
    fn any(&self) -> bool {
        self.v4.is_some() || !self.v6.is_empty()
    }
}

fn read_addresses() -> Result<HashMap<u128, Addresses>, u32> {
    let flags = GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST | GAA_FLAG_SKIP_DNS_SERVER;
    let mut size = 16 * 1024_u32;
    // `u64` elements give the 8-byte alignment `IP_ADAPTER_ADDRESSES_LH` needs.
    let mut buffer: Vec<u64> = Vec::new();
    // The list can grow between the sizing and the filling call.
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
            return Ok(HashMap::new());
        }
        if status != 0 {
            return Err(status);
        }
        let mut result = HashMap::new();
        let mut adapter = head.cast_const();
        while !adapter.is_null() {
            // SAFETY: a valid null-terminated list inside `buffer`, alive for the whole walk.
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
        // SAFETY: the table is live and holds `NumEntries` contiguous rows from `Table`.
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

/// The index of the adapter that leads to the internet. Reads the routes and sends nothing.
fn internet_index() -> Option<u32> {
    let anywhere = u32::from_ne_bytes([1, 1, 1, 1]);
    let mut index = 0;
    // SAFETY: `index` is a valid out pointer.
    let status = unsafe { GetBestInterface(anywhere, &mut index) };
    (status == 0).then_some(index)
}

struct Published {
    index: u32,
    is_hardware: bool,
    id: String,
}

/// The adapter to the internet. Offline, or behind a tunnel that is not published, the first
/// real one.
fn main_adapter(published: &[Published], internet: Option<u32>) -> Option<&Published> {
    let mut all = published.iter();
    all.find(|adapter| Some(adapter.index) == internet)
        .or_else(|| published.iter().find(|adapter| adapter.is_hardware))
}

/// Drops tunnel pseudo-adapters (Teredo, 6to4, IP-HTTPS); VPN adapters stay.
fn is_published(row: &MIB_IF_ROW2) -> bool {
    row.OperStatus == IfOperStatusUp
        && row.Type != IF_TYPE_SOFTWARE_LOOPBACK
        && row.Type != IF_TYPE_TUNNEL
        && row.InterfaceAndOperStatusFlags._bitfield & FILTER_INTERFACE == 0
}

impl Collector for NetworkCollector {
    fn may_provide(&self, id: &str) -> bool {
        id.starts_with("net:")
    }

    fn name(&self) -> &'static str {
        "network"
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(1)
    }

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
        // If the address list failed, publish every adapter rather than none.
        let addresses = match read_addresses() {
            Ok(map) => Some(map),
            Err(code) => {
                out.note(format!("GetAdaptersAddresses failed with error {code}"));
                None
            }
        };
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut published = Vec::new();

        for row in table.rows().iter().filter(|row| is_published(row)) {
            let key = row.InterfaceGuid.to_u128();
            let found = addresses.as_ref().and_then(|map| map.get(&key));
            if addresses.is_some() && !found.is_some_and(Addresses::any) {
                continue;
            }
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

            let id = group_id(&row.InterfaceGuid);
            published.push(Published {
                index: row.InterfaceIndex,
                is_hardware: row.InterfaceAndOperStatusFlags._bitfield & HARDWARE_INTERFACE != 0,
                id: id.clone(),
            });
            let group = out.group(id, GroupKind::Network, from_wide(&row.Alias));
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

        if let Some(adapter) = main_adapter(&published, internet_index()) {
            out.alias("net:adapter", "Internet", &adapter.id);
        }

        // A returning adapter starts without a rate.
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
    fn main_adapter_leads_to_the_internet() {
        let adapter = |index, is_hardware| Published {
            index,
            is_hardware,
            id: String::new(),
        };
        let all = [adapter(3, false), adapter(5, true), adapter(8, true)];
        let found = |internet| main_adapter(&all, internet).map(|adapter| adapter.index);
        assert_eq!(found(Some(8)), Some(8));
        assert_eq!(found(Some(3)), Some(3));
        assert_eq!(found(Some(99)), Some(5));
        assert_eq!(found(None), Some(5));
        assert!(main_adapter(&all[..1], None).is_none());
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

    fn convert(bytes: &mut [u8], length: i32) -> Option<IpAddr> {
        let address = SOCKET_ADDRESS {
            lpSockaddr: bytes.as_mut_ptr().cast(),
            iSockaddrLength: length,
        };
        // SAFETY: callers' buffers cover `length`, or it is too small to be read at all.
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
