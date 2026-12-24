use std::io::{self, Write};

use windows::Win32::Devices::Communication::{
    COMMTIMEOUTS, DCB, GetCommState, NOPARITY, ONESTOPBIT, SetCommState, SetCommTimeouts,
};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DICS_FLAG_GLOBAL, DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, DIREG_DEV, HDEVINFO, SP_DEVINFO_DATA,
    SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiOpenDevRegKey,
};
use windows::Win32::Foundation::{ERROR_NO_MORE_ITEMS, GENERIC_READ, GENERIC_WRITE, HANDLE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_MODE, OPEN_EXISTING, WriteFile,
};
use windows::Win32::System::Ioctl::GUID_DEVINTERFACE_COMPORT;
use windows::Win32::System::Registry::{KEY_QUERY_VALUE, RRF_RT_REG_SZ, RegGetValueW};
use windows::core::{HSTRING, Owned, PCWSTR, w};

const WRITE_TIMEOUT_MS: u32 = 5000;

/// An exclusive, unbuffered port: 115200 baud, 8N1, RTS/CTS.
pub struct SerialPort {
    handle: Owned<HANDLE>,
}

impl SerialPort {
    pub fn open(name: &str) -> io::Result<Self> {
        // The prefix is required from COM10 on.
        let path = HSTRING::from(format!(r"\\.\{name}"));
        // SAFETY: `path` is NUL-terminated and outlives the call.
        let handle = unsafe {
            CreateFileW(
                &path,
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_MODE(0),
                None,
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                None,
            )
        }?;
        // SAFETY: a new handle that nothing else owns.
        let handle = unsafe { Owned::new(handle) };

        let mut dcb = DCB {
            DCBlength: size_of::<DCB>() as u32,
            ..Default::default()
        };
        // SAFETY: open handle; `dcb` has its length set.
        unsafe { GetCommState(*handle, &mut dcb) }?;
        set_line(&mut dcb);
        // SAFETY: open handle and a complete `dcb`.
        unsafe { SetCommState(*handle, &dcb) }?;

        let timeouts = COMMTIMEOUTS {
            WriteTotalTimeoutConstant: WRITE_TIMEOUT_MS,
            ..Default::default()
        };
        // SAFETY: open handle; `timeouts` outlives the call.
        unsafe { SetCommTimeouts(*handle, &timeouts) }?;

        Ok(Self { handle })
    }
}

impl Write for SerialPort {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let buf = &buf[..buf.len().min(u32::MAX as usize)];
        let mut written = 0;
        // SAFETY: a synchronous handle; `buf` and `written` outlive the call.
        unsafe { WriteFile(*self.handle, Some(buf), Some(&mut written), None) }?;
        whole(written as usize, buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// Windows reports a timed out write as a short one, not as an error.
fn whole(written: usize, asked: usize) -> io::Result<usize> {
    if written < asked {
        return Err(io::ErrorKind::TimedOut.into());
    }
    Ok(written)
}

// Matches the `serialport` crate, which the display was measured with.
fn set_line(dcb: &mut DCB) {
    const BINARY: u32 = 1;
    const CTS_FLOW: u32 = 1 << 2;
    const RTS_ENABLE: u32 = 1 << 12;
    // Every flag up to `fAbortOnError` except `fTXContinueOnXoff`.
    const DECIDED: u32 = 0x7F7F;

    dcb.BaudRate = 115_200;
    dcb.ByteSize = 8;
    dcb.Parity = NOPARITY;
    dcb.StopBits = ONESTOPBIT;
    dcb.XonChar = 17;
    dcb.XoffChar = 19;
    dcb.ErrorChar = 0;
    dcb.EofChar = 26;
    dcb._bitfield = (dcb._bitfield & !DECIDED) | BINARY | CTS_FLOW | RTS_ENABLE;
}

pub(crate) struct UsbId {
    pub(crate) vid: u16,
    pub(crate) pid: u16,
    pub(crate) serial: String,
}

// For example `USB\VID_1A86&PID_5722\USB35INCHIPSV2`.
fn usb_id(instance: &str) -> Option<UsbId> {
    let (hardware, serial) = instance.strip_prefix(r"USB\")?.split_once('\\')?;
    let mut fields = hardware.split('&');
    let mut field = |prefix| u16::from_str_radix(fields.next()?.strip_prefix(prefix)?, 16).ok();
    Some(UsbId {
        vid: field("VID_")?,
        pid: field("PID_")?,
        serial: serial.to_owned(),
    })
}

pub(crate) fn usb_ports() -> io::Result<Vec<(UsbId, String)>> {
    // SAFETY: the GUID is a constant.
    let devices = unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_COMPORT),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }?;
    // SAFETY: a new list that nothing else owns.
    let devices = unsafe { Owned::new(devices) };

    let mut ports = Vec::new();
    for index in 0.. {
        let mut device = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        // SAFETY: valid list; `device` has its size set.
        match unsafe { SetupDiEnumDeviceInfo(*devices, index, &mut device) } {
            Ok(()) => {}
            Err(error) if error.code() == ERROR_NO_MORE_ITEMS.to_hresult() => break,
            Err(error) => return Err(error.into()),
        }
        let Some(id) = instance_id(*devices, &device).and_then(|instance| usb_id(&instance)) else {
            continue;
        };
        if let Some(name) = port_name(*devices, &device) {
            ports.push((id, name));
        }
    }
    Ok(ports)
}

fn instance_id(devices: HDEVINFO, device: &SP_DEVINFO_DATA) -> Option<String> {
    // MAX_DEVICE_ID_LEN characters and the NUL.
    let mut buffer = [0; 201];
    let mut length = 0;
    // SAFETY: `device` belongs to `devices`; the outputs outlive the call.
    unsafe { SetupDiGetDeviceInstanceIdW(devices, device, Some(&mut buffer), Some(&mut length)) }
        .ok()?;
    let text = buffer.get(..(length as usize).checked_sub(1)?)?;
    Some(String::from_utf16_lossy(text))
}

fn port_name(devices: HDEVINFO, device: &SP_DEVINFO_DATA) -> Option<String> {
    // SAFETY: `device` belongs to `devices`.
    let key = unsafe {
        SetupDiOpenDevRegKey(
            devices,
            device,
            DICS_FLAG_GLOBAL.0,
            0,
            DIREG_DEV,
            KEY_QUERY_VALUE.0,
        )
    }
    .ok()?;
    // SAFETY: a new key that nothing else owns.
    let key = unsafe { Owned::new(key) };

    let mut buffer = [0u16; 32];
    let mut bytes = size_of_val(&buffer) as u32;
    // SAFETY: open key; `bytes` is the size of `buffer`.
    let status = unsafe {
        RegGetValueW(
            *key,
            PCWSTR::null(),
            w!("PortName"),
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut bytes),
        )
    };
    status.ok().ok()?;
    let length = buffer.iter().position(|&unit| unit == 0)?;
    Some(String::from_utf16_lossy(&buffer[..length]))
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    #[test]
    fn usb_id_from_instance() {
        let id = usb_id(r"USB\VID_1A86&PID_5722\USB35INCHIPSV2").unwrap();
        assert_eq!(
            (id.vid, id.pid, id.serial.as_str()),
            (0x1A86, 0x5722, "USB35INCHIPSV2")
        );
    }

    #[test]
    fn usb_id_of_one_interface_of_a_composite_device() {
        let id = usb_id(r"USB\VID_2341&PID_8036&MI_00\6&1A2B3C&0&0000").unwrap();
        assert_eq!((id.vid, id.pid), (0x2341, 0x8036));
    }

    #[test]
    fn usb_id_of_something_else_is_none() {
        assert!(usb_id(r"ACPI\PNP0501\0").is_none());
        assert!(usb_id(r"USB\ROOT_HUB30\4&1&0&0").is_none());
        assert!(usb_id(r"USB\VID_1A86&PID_5722").is_none());
        assert!(usb_id("").is_none());
    }

    #[test]
    fn a_short_write_is_a_timeout() {
        assert_eq!(whole(6, 6).unwrap(), 6);
        assert_eq!(whole(0, 0).unwrap(), 0);
        for written in [0, 5] {
            let error = whole(written, 6).unwrap_err();
            assert_eq!(error.kind(), io::ErrorKind::TimedOut);
        }
    }

    #[test]
    fn line_settings_match_what_was_measured() {
        let mut dcb = DCB {
            _bitfield: u32::MAX,
            ..Default::default()
        };
        set_line(&mut dcb);
        assert_eq!(dcb._bitfield, 0xFFFF_9085);
        assert_eq!(
            (dcb.BaudRate, dcb.ByteSize, dcb.Parity, dcb.StopBits),
            (115_200, 8, NOPARITY, ONESTOPBIT)
        );
    }

    #[test]
    fn open_missing_port_is_not_found() {
        let Err(error) = SerialPort::open("COM250") else {
            panic!("COM250 exists");
        };
        assert_eq!(error.kind(), io::ErrorKind::NotFound);
    }
}
