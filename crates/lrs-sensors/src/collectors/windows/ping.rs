use std::collections::VecDeque;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HANDLE;
use windows::Win32::NetworkManagement::IpHelper::{
    ICMP_ECHO_REPLY, IP_SUCCESS, IcmpCloseHandle, IcmpCreateFile, IcmpSendEcho,
};

use crate::collector::{Collector, CollectorError, Output};
use crate::model::{GroupKind, Kind};

const WINDOW: usize = 20;
const PAYLOAD_SIZE: usize = 32;
const TIMEOUT_MS: u32 = 1000;
/// The docs ask for room for the reply struct, the payload and 8 bytes of ICMP error data.
const REPLY_SIZE: usize = size_of::<ICMP_ECHO_REPLY>() + PAYLOAD_SIZE + 8;
const LOOKUP_INTERVAL: Duration = Duration::from_secs(60);
/// Field offsets in `ICMP_ECHO_REPLY`.
const STATUS_OFFSET: usize = 4;
const ROUND_TRIP_OFFSET: usize = 8;

struct IcmpHandle(HANDLE);

// SAFETY: a kernel handle with no thread affinity, used by one thread at a time.
unsafe impl Send for IcmpHandle {}

impl IcmpHandle {
    fn open() -> windows::core::Result<Self> {
        // SAFETY: the call has no preconditions.
        unsafe { IcmpCreateFile() }.map(Self)
    }
}

impl Drop for IcmpHandle {
    fn drop(&mut self) {
        // SAFETY: the handle came from `IcmpCreateFile` and is closed once.
        let _ = unsafe { IcmpCloseHandle(self.0) };
    }
}

#[derive(Debug, Default)]
pub(crate) struct LossWindow {
    answered: VecDeque<bool>,
}

impl LossWindow {
    pub(crate) fn record(&mut self, answered: bool) {
        if self.answered.len() == WINDOW {
            self.answered.pop_front();
        }
        self.answered.push_back(answered);
    }

    pub(crate) fn loss(&self) -> Option<f64> {
        if self.answered.is_empty() {
            return None;
        }
        let missed = self.answered.iter().filter(|answered| !**answered).count();
        Some(missed as f64 * 100.0 / self.answered.len() as f64)
    }
}

/// The name is re-resolved every minute. On failure the last address stays in use: an
/// outage usually takes DNS down too, and must show as packet loss, not a missing group.
pub struct PingCollector {
    target: String,
    address: Option<Ipv4Addr>,
    /// Last lookup, successful or not.
    looked_up: Option<Instant>,
    handle: Option<IcmpHandle>,
    window: LossWindow,
}

impl PingCollector {
    #[must_use]
    pub fn new(target: impl Into<String>) -> Self {
        Self {
            target: target.into(),
            address: None,
            looked_up: None,
            handle: None,
            window: LossWindow::default(),
        }
    }

    fn resolve(&self) -> Result<Ipv4Addr, CollectorError> {
        (self.target.as_str(), 0)
            .to_socket_addrs()
            .map_err(|err| {
                CollectorError::with_source(format!("cannot resolve {}", self.target), err)
            })?
            .find_map(|addr| match addr.ip() {
                IpAddr::V4(v4) => Some(v4),
                IpAddr::V6(_) => None,
            })
            .ok_or_else(|| CollectorError::new(format!("{} has no IPv4 address", self.target)))
    }

    fn echo(&self) -> Option<f64> {
        let handle = self.handle.as_ref()?;
        let address = self.address?;
        let payload = [b'a'; PAYLOAD_SIZE];
        // `u64` elements keep the reply aligned for the pointers in `ICMP_ECHO_REPLY`.
        let mut reply = [0u64; REPLY_SIZE.div_ceil(8)];
        // Network byte order: the octets as they lie in memory.
        let destination = u32::from_ne_bytes(address.octets());
        // SAFETY: `payload` and `reply` are live and at least as long as the sizes passed,
        // `reply` is aligned, and no options are supplied.
        let replies = unsafe {
            IcmpSendEcho(
                handle.0,
                destination,
                payload.as_ptr().cast::<c_void>(),
                PAYLOAD_SIZE as u16,
                None,
                reply.as_mut_ptr().cast::<c_void>(),
                REPLY_SIZE as u32,
                TIMEOUT_MS,
            )
        };
        if replies == 0 {
            return None;
        }
        // SAFETY: `reply` holds `REPLY_SIZE` initialized bytes.
        let bytes = unsafe { std::slice::from_raw_parts(reply.as_ptr().cast::<u8>(), REPLY_SIZE) };
        parse_reply(bytes)
    }
}

fn lookup_due(known: Option<Ipv4Addr>, since_last: Option<Duration>) -> bool {
    known.is_none() || since_last.is_none_or(|since| since >= LOOKUP_INTERVAL)
}

fn choose_address(
    known: Option<Ipv4Addr>,
    lookup: Result<Ipv4Addr, CollectorError>,
) -> Result<Ipv4Addr, CollectorError> {
    lookup.or_else(|err| known.ok_or(err))
}

fn parse_reply(reply: &[u8]) -> Option<f64> {
    let field = |offset: usize| {
        let bytes = reply.get(offset..offset + 4)?;
        Some(u32::from_ne_bytes(bytes.try_into().ok()?))
    };
    if field(STATUS_OFFSET)? != IP_SUCCESS {
        return None;
    }
    field(ROUND_TRIP_OFFSET).map(f64::from)
}

impl Collector for PingCollector {
    fn may_provide(&self, id: &str) -> bool {
        id.starts_with("ping/")
    }

    fn name(&self) -> &'static str {
        "ping"
    }

    fn variant(&self) -> &str {
        &self.target
    }

    fn interval(&self) -> Duration {
        Duration::from_secs(5)
    }

    /// Short, so a never-resolved name is retried soon (e.g. started before the network is up).
    fn discover_interval(&self) -> Option<Duration> {
        Some(Duration::from_secs(10))
    }

    fn discover(&mut self) -> Result<(), CollectorError> {
        if self.handle.is_none() {
            let handle = IcmpHandle::open()
                .map_err(|err| CollectorError::with_source("cannot open ICMP", err))?;
            self.handle = Some(handle);
        }
        if lookup_due(self.address, self.looked_up.map(|at| at.elapsed())) {
            let lookup = self.resolve();
            // Taken after the lookup, which can block for seconds when DNS is down.
            self.looked_up = Some(Instant::now());
            self.address = Some(choose_address(self.address, lookup)?);
        }
        Ok(())
    }

    fn collect(&mut self, out: &mut Output) {
        let rtt = self.echo();
        self.window.record(rtt.is_some());

        let group = out.group("ping", GroupKind::Ping, format!("Ping {}", self.target));
        group.text("target", "Target", Some(self.target.clone()));
        group.text("address", "Address", self.address.map(|a| a.to_string()));
        group.number("latency", "Latency", Kind::Latency, rtt);
        group.number("loss", "Packet loss", Kind::Ratio, self.window.loss());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Value;

    #[test]
    fn loss_window_counts_timeouts() {
        let mut window = LossWindow::default();
        assert_eq!(window.loss(), None);
        for answered in [true, false, false, true] {
            window.record(answered);
        }
        assert_eq!(window.loss(), Some(50.0));
        for _ in 0..WINDOW {
            window.record(true);
        }
        assert_eq!(window.loss(), Some(0.0));
    }

    #[test]
    fn short_or_failed_replies_are_rejected() {
        assert_eq!(parse_reply(&[0; 4]), None);
        let mut reply = [0u8; 16];
        reply[ROUND_TRIP_OFFSET] = 7;
        assert_eq!(parse_reply(&reply), Some(7.0));
        reply[STATUS_OFFSET] = 1;
        assert_eq!(parse_reply(&reply), None);
    }

    const OLD: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 1);
    const NEW: Ipv4Addr = Ipv4Addr::new(192, 0, 2, 2);

    #[test]
    fn known_address_survives_a_failed_lookup() {
        let failed = || Err(CollectorError::new("no DNS"));
        assert_eq!(choose_address(Some(OLD), failed()).unwrap(), OLD);
        assert_eq!(choose_address(Some(OLD), Ok(NEW)).unwrap(), NEW);
        assert_eq!(choose_address(None, Ok(NEW)).unwrap(), NEW);
        let err = choose_address(None, failed()).unwrap_err();
        assert_eq!(err.to_string(), "no DNS");
    }

    #[test]
    fn lookup_is_repeated_every_minute_once_an_address_is_known() {
        let ago = Duration::from_secs;
        assert!(lookup_due(None, None));
        assert!(lookup_due(None, Some(ago(5))));
        assert!(!lookup_due(Some(OLD), Some(ago(59))));
        assert!(lookup_due(Some(OLD), Some(ago(60))));
    }

    #[test]
    fn failed_lookup_keeps_the_group() {
        // The NUL is rejected before any DNS query, so the test needs no network.
        let mut collector = PingCollector::new("bad\0host");
        let err = collector.discover().unwrap_err().to_string();
        assert!(err.starts_with("cannot resolve bad"), "{err}");

        collector.address = Some(Ipv4Addr::LOCALHOST);
        collector.looked_up = None;
        collector.discover().unwrap();
        let mut out = Output::default();
        collector.collect(&mut out);
        assert_eq!(out.groups().len(), 1);
    }

    #[test]
    fn timing_is_as_specified() {
        let collector = PingCollector::new("127.0.0.1");
        assert_eq!(collector.interval(), Duration::from_secs(5));
        assert_eq!(collector.discover_interval(), Some(Duration::from_secs(10)));
    }

    #[test]
    fn pings_localhost() {
        let mut collector = PingCollector::new("127.0.0.1");
        collector.discover().unwrap();
        let mut out = Output::default();
        collector.collect(&mut out);
        let group = &out.groups()[0];
        assert_eq!(group.id, "ping");
        assert_eq!(group.name, "Ping 127.0.0.1");
        let value = |id: &str| group.sensor(id).unwrap().value.clone();
        assert!(matches!(value("latency"), Some(Value::Number(_))));
        assert_eq!(value("loss"), Some(Value::Number(0.0)));
        assert_eq!(value("address"), Some(Value::Text("127.0.0.1".into())));
    }
}
