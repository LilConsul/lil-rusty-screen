use std::io;

use crate::{Display, Info, RevA};

/// A supported display: adding one takes a driver and an entry in [`models()`].
pub struct Model {
    pub name: &'static str,
    pub info: Info,
    find: fn() -> io::Result<Option<String>>,
    open: fn(&str, bool) -> io::Result<Box<dyn Display>>,
}

impl Model {
    /// The port of a connected display, without opening it; `None` outside Windows.
    pub fn find(&self) -> io::Result<Option<String>> {
        (self.find)()
    }

    pub fn open(&self, port: &str, landscape: bool) -> io::Result<Box<dyn Display>> {
        (self.open)(port, landscape)
    }
}

pub fn models() -> &'static [Model] {
    &[Model {
        name: "Turing Smart Screen 3.5\"",
        info: RevA::<io::Sink>::INFO,
        find: find_rev_a,
        open: open_rev_a,
    }]
}

#[cfg(windows)]
fn find_rev_a() -> io::Result<Option<String>> {
    let ports = crate::serial::usb_ports()?;
    Ok(crate::rev_a::pick(&ports).map(str::to_owned))
}

#[cfg(windows)]
fn open_rev_a(port: &str, landscape: bool) -> io::Result<Box<dyn Display>> {
    let port = crate::SerialPort::open(port)?;
    Ok(Box::new(RevA::new(port, landscape)?))
}

#[cfg(not(windows))]
fn find_rev_a() -> io::Result<Option<String>> {
    Ok(None)
}

#[cfg(not(windows))]
fn open_rev_a(_port: &str, _landscape: bool) -> io::Result<Box<dyn Display>> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::io;

    use super::*;
    use crate::RevA;

    #[test]
    fn models_are_consistent() {
        let names: HashSet<_> = models().iter().map(|model| model.name).collect();
        assert_eq!(names.len(), models().len());

        let rev_a = models()
            .iter()
            .find(|model| model.name == "Turing Smart Screen 3.5\"")
            .unwrap();
        assert_eq!(rev_a.info, RevA::<io::Sink>::INFO);
    }

    #[test]
    fn a_theme_fits_upright_or_on_its_side() {
        let info = models()[0].info;
        let fits = |width, height| info.fits(crate::Size { width, height });
        assert!(fits(320, 480) && fits(480, 320));
        assert!(!fits(320, 320) && !fits(100, 100));
    }
}
