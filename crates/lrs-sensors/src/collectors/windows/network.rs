use std::collections::{BTreeMap, HashMap, HashSet};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::time::{Duration, Instant};

use windows::Win32::NetworkManagement::IpHelper::{
    FreeMibTable, GetBestInterface, GetIfEntry2, GetUnicastIpAddressTable,
    IF_TYPE_SOFTWARE_LOOPBACK, IF_TYPE_TUNNEL, MIB_IF_ROW2, MIB_UNICASTIPADDRESS_ROW,
    MIB_UNICASTIPADDRESS_TABLE,
};
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::{AF_INET, AF_INET6, AF_UNSPEC, SOCKADDR_INET};
use windows::core::GUID;

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

/// `FilterInterface` bit of `InterfaceAndOperStatusFlags`: a filter driver, not an adapter.
const FILTER_INTERFACE: u8 = 0b10;

/// `HardwareInterface` bit of the same flags: a real adapter, not one of a VPN or virtual machine.
const HARDWARE_INTERFACE: u8 = 0b01;

const LINK_SPEED_UNKNOWN: u64 = u64::MAX;

/// Adapters are found by their addresses on every `collect`, so hot-plugging needs no rediscovery.
/// `GetIfTable2` and `GetAdaptersAddresses` tell the same, but take ten times longer.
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

fn ip(address: &SOCKADDR_INET) -> Option<IpAddr> {
    // SAFETY: every variant begins with the family, which tells the one to read. All bytes are
    // initialized, and any value of them is valid.
    unsafe {
        match address.si_family {
            AF_INET => {
                let octets = address.Ipv4.sin_addr.S_un.S_addr.to_ne_bytes();
                Some(IpAddr::V4(Ipv4Addr::from(octets)))
            }
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from(address.Ipv6.sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

#[derive(Debug, Default)]
struct Addresses {
    v4: Option<Ipv4Addr>,
    v6: Vec<Ipv6Addr>,
}

struct AddressTable(*mut MIB_UNICASTIPADDRESS_TABLE);

impl AddressTable {
    fn read() -> Result<Self, CollectorError> {
        let mut table = std::ptr::null_mut();
        // SAFETY: `table` is a valid out pointer; on success the API returns a table
        // that this wrapper frees with `FreeMibTable`.
        let status = unsafe { GetUnicastIpAddressTable(AF_UNSPEC, &mut table) };
        if status.0 != 0 || table.is_null() {
            return Err(CollectorError::new(format!(
                "GetUnicastIpAddressTable failed with error {}",
                status.0
            )));
        }
        Ok(Self(table))
    }

    fn rows(&self) -> &[MIB_UNICASTIPADDRESS_ROW] {
        // SAFETY: the table is live and holds `NumEntries` contiguous rows from `Table`.
        unsafe {
            let first = std::ptr::addr_of!((*self.0).Table).cast::<MIB_UNICASTIPADDRESS_ROW>();
            std::slice::from_raw_parts(first, (*self.0).NumEntries as usize)
        }
    }
}

impl Drop for AddressTable {
    fn drop(&mut self) {
        // SAFETY: the pointer came from `GetUnicastIpAddressTable` and is freed exactly once.
        unsafe { FreeMibTable(self.0.cast_const().cast()) };
    }
}

/// By interface index. Interfaces without an address (the "WAN Miniport" pseudo-interfaces) are
/// left out: they carry no traffic a user cares about.
fn read_addresses() -> Result<BTreeMap<u32, Addresses>, CollectorError> {
    let mut interfaces = BTreeMap::<u32, Addresses>::new();
    for row in AddressTable::read()?.rows() {
        let Some(ip) = ip(&row.Address) else {
            continue;
        };
        let addresses = interfaces.entry(row.InterfaceIndex).or_default();
        match ip {
            IpAddr::V4(v4) => {
                addresses.v4.get_or_insert(v4);
            }
            IpAddr::V6(v6) => addresses.v6.push(v6),
        }
    }
    Ok(interfaces)
}

/// `None` if the interface has just disappeared.
fn read_interface(index: u32) -> Option<MIB_IF_ROW2> {
    let mut row = MIB_IF_ROW2 {
        InterfaceIndex: index,
        ..Default::default()
    };
    // SAFETY: `row` is a valid in and out pointer whose index names the interface.
    let status = unsafe { GetIfEntry2(&mut row) };
    (status.0 == 0).then_some(row)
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
        let interfaces = match read_addresses() {
            Ok(interfaces) => interfaces,
            Err(error) => {
                out.note(error.to_string());
                return;
            }
        };
        let now = Instant::now();
        let mut seen = HashSet::new();
        let mut published = Vec::new();

        for (index, addresses) in interfaces {
            let Some(row) = read_interface(index).filter(is_published) else {
                continue;
            };
            let key = row.InterfaceGuid.to_u128();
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
            group.text("ip/v4", "IPv4 address", addresses.v4.map(|a| a.to_string()));
            group.text(
                "ip/v6",
                "IPv6 address",
                pick_v6(&addresses.v6).map(|a| a.to_string()),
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
    use std::net::{Ipv6Addr, SocketAddr};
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
    fn socket_addresses_convert_to_ips() {
        for ip in ["192.168.1.7", "2001:db8::5"] {
            let ip: IpAddr = ip.parse().unwrap();
            let address = SOCKADDR_INET::from(SocketAddr::new(ip, 0));
            assert_eq!(super::ip(&address), Some(ip));
        }
        assert_eq!(ip(&SOCKADDR_INET::default()), None);
    }

    #[test]
    fn a_gone_interface_is_skipped() {
        assert!(read_interface(u32::MAX).is_none());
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
