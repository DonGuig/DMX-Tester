//! Finds USB DMX interfaces that are plugged in but cannot be opened because
//! of their driver, so the user can be told why the port list is empty.
//!
//! Only Windows needs this: macOS and Linux ship a driver for FTDI chips,
//! while Windows needs FTDI's own one, which Windows Update does not always
//! install (it often does not on Windows on ARM). Even with the driver, an
//! FTDI chip only gets a COM port when its "Load VCP" option is on.

use serde::Serialize;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DriverIssue {
    /// Name and serial number of the device, as Windows shows them.
    pub device: String,
    /// What is wrong and how to fix it.
    pub message: String,
}

/// Interfaces that are plugged in but have no usable COM port.
pub fn driver_issues() -> Vec<DriverIssue> {
    #[cfg(windows)]
    {
        windows::driver_issues()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[cfg(windows)]
mod windows {
    use super::DriverIssue;
    use serialport::SerialPortType;
    use std::ptr;
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        CM_Get_DevNode_Status, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo,
        SetupDiGetClassDevsW, SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
        CM_PROB_FAILED_INSTALL, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_STARTED,
        HDEVINFO, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SP_DEVINFO_DATA,
    };

    const FTDI_HWID: &str = "USB\\VID_0403&";
    const INVALID: HDEVINFO = -1;

    const NO_DRIVER: &str = "Windows has no driver for it. Install FTDI's VCP driver \
        (ftdichip.com, Drivers, VCP Drivers; pick the ARM64 one on Windows on ARM), \
        then refresh the list.";
    const NO_VCP: &str = "Its driver is installed but gives it no COM port. In Device \
        Manager, open USB Serial Converter, Properties, Advanced, tick Load VCP, then \
        unplug and replug the interface.";

    struct DevInfoList(HDEVINFO);

    impl Drop for DevInfoList {
        fn drop(&mut self) {
            unsafe { SetupDiDestroyDeviceInfoList(self.0) };
        }
    }

    pub fn driver_issues() -> Vec<DriverIssue> {
        // Serial numbers of the FTDI COM ports. An FTDI port's serial number
        // is the chip's, followed by a letter naming the channel.
        let com_serials: Vec<String> = serialport::available_ports()
            .unwrap_or_default()
            .into_iter()
            .filter_map(|p| match p.port_type {
                SerialPortType::UsbPort(usb) if usb.vid == 0x0403 => usb.serial_number,
                _ => None,
            })
            .collect();

        let enumerator: Vec<u16> = "USB\0".encode_utf16().collect();
        let list = unsafe {
            SetupDiGetClassDevsW(
                ptr::null(),
                enumerator.as_ptr(),
                ptr::null_mut(),
                DIGCF_ALLCLASSES | DIGCF_PRESENT,
            )
        };
        if list == INVALID {
            return Vec::new();
        }
        let list = DevInfoList(list);

        let mut issues = Vec::new();
        for index in 0.. {
            let mut data: SP_DEVINFO_DATA = unsafe { std::mem::zeroed() };
            data.cbSize = std::mem::size_of::<SP_DEVINFO_DATA>() as u32;
            if unsafe { SetupDiEnumDeviceInfo(list.0, index, &mut data) } == 0 {
                break;
            }
            let Some(id) = instance_id(&list, &data) else { continue };
            // Interfaces of a multi-channel chip (MI_xx) are covered by their
            // parent device.
            if !id.to_uppercase().starts_with(FTDI_HWID) || id.to_uppercase().contains("&MI_") {
                continue;
            }
            // USB\VID_0403&PID_6001\EN394398: the last part is the serial
            // number, unless Windows made one up (it then contains '&').
            let serial = id.rsplit('\\').next().filter(|s| !s.contains('&'));

            let mut status = 0;
            let mut problem = 0;
            let ok = unsafe { CM_Get_DevNode_Status(&mut status, &mut problem, data.DevInst, 0) }
                == CR_SUCCESS;
            let message = if ok && (problem != 0 || status & DN_STARTED == 0) {
                if problem == CM_PROB_FAILED_INSTALL || problem == 1 || problem == 18 {
                    // 1: not configured, 18: reinstall the drivers.
                    NO_DRIVER.to_string()
                } else {
                    format!(
                        "Windows reports a problem with its driver (code {problem}). \
                         See its status in Device Manager; reinstalling FTDI's VCP driver may help."
                    )
                }
            } else if ok
                && serial.is_some_and(|sn| {
                    !com_serials.iter().any(|c| c.to_uppercase().starts_with(&sn.to_uppercase()))
                })
            {
                NO_VCP.to_string()
            } else {
                continue;
            };

            let name = property(&list, &data, SPDRP_FRIENDLYNAME)
                .or_else(|| property(&list, &data, SPDRP_DEVICEDESC))
                .unwrap_or_else(|| "FTDI USB device".into());
            let device = match serial {
                Some(sn) => format!("{name} [{sn}]"),
                None => name,
            };
            issues.push(DriverIssue { device, message });
        }
        issues
    }

    fn instance_id(list: &DevInfoList, data: &SP_DEVINFO_DATA) -> Option<String> {
        let mut buf = [0u16; 512];
        let mut len = 0;
        let ok = unsafe {
            SetupDiGetDeviceInstanceIdW(list.0, data, buf.as_mut_ptr(), buf.len() as u32, &mut len)
        };
        (ok != 0).then(|| wide_to_string(&buf))
    }

    fn property(list: &DevInfoList, data: &SP_DEVINFO_DATA, key: u32) -> Option<String> {
        let mut buf = [0u16; 256];
        let mut len = 0;
        let ok = unsafe {
            SetupDiGetDeviceRegistryPropertyW(
                list.0,
                data,
                key,
                ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                (buf.len() * 2) as u32,
                &mut len,
            )
        };
        let text = wide_to_string(&buf);
        (ok != 0 && !text.trim().is_empty()).then(|| text.trim().to_string())
    }

    fn wide_to_string(buf: &[u16]) -> String {
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        String::from_utf16_lossy(&buf[..end])
    }
}
