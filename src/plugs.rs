//! Notices devices being connected and disconnected, for the "ba-dum" that Windows plays then.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

use windows::core::{HSTRING, PCWSTR};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_PropertyW, CM_Locate_DevNodeW, CM_LOCATE_DEVNODE_PHANTOM, CR_SUCCESS,
};
use windows::Win32::Devices::Properties::{
    DEVPKEY_Device_BusReportedDeviceDesc, DEVPKEY_Device_DeviceDesc, DEVPKEY_Device_FriendlyName, DEVPROPTYPE,
};
use windows::Win32::Foundation::{DEVPROPKEY, HANDLE, HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    RegisterDeviceNotificationW, DBT_DEVICEARRIVAL, DBT_DEVICEREMOVECOMPLETE, DBT_DEVTYP_DEVICEINTERFACE,
    DEVICE_NOTIFY_ALL_INTERFACE_CLASSES, DEVICE_NOTIFY_WINDOW_HANDLE, DEV_BROADCAST_DEVICEINTERFACE_W,
    DEV_BROADCAST_HDR,
};

use crate::suspects::now;

/// The sound comes this long after the first sign of the device, at most.
const NEAR_MS: u64 = 2500;

#[derive(Clone, Debug, PartialEq)]
pub struct Plug {
    pub name: String,
    pub connected: bool,
    at: u64,
    rank: u8,
}

static RECENT: Mutex<Vec<Plug>> = Mutex::new(Vec::new());

/// When a device last came or went. It may have been a pair of headphones.
pub static LAST_CHANGE: AtomicU64 = AtomicU64::new(0);

/// Asks Windows to tell `window` about devices. The window passes the messages on to [`on_change`].
pub fn watch(window: HWND) {
    let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
        dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
        dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
        ..Default::default()
    };
    let flags = DEVICE_NOTIFY_WINDOW_HANDLE | DEVICE_NOTIFY_ALL_INTERFACE_CLASSES;
    // Lasts until the program ends.
    let _ = unsafe { RegisterDeviceNotificationW(HANDLE(window.0), (&raw const filter).cast(), flags) };
}

/// Handles `WM_DEVICECHANGE`.
pub unsafe fn on_change(wp: WPARAM, lp: LPARAM) {
    let connected = match wp.0 as u32 {
        DBT_DEVICEARRIVAL => true,
        DBT_DEVICEREMOVECOMPLETE => false,
        _ => return,
    };
    LAST_CHANGE.store(now(), Ordering::Relaxed);
    let interface = unsafe {
        let head = lp.0 as *const DEV_BROADCAST_HDR;
        if head.is_null() || (*head).dbch_devicetype != DBT_DEVTYP_DEVICEINTERFACE {
            return;
        }
        let body = head.cast::<DEV_BROADCAST_DEVICEINTERFACE_W>();
        PCWSTR((&raw const (*body).dbcc_name).cast()).to_string().unwrap_or_default()
    };
    let Some(id) = device_id(&interface) else { return };
    let Some((name, rank)) = name_of(&id) else { return };
    let mut recent = RECENT.lock().unwrap();
    let at = now();
    recent.retain(|p| at - p.at < 10_000);
    recent.push(Plug { name, connected, at, rank });
}

/// The device that came or went around `at`. One device often shows up as several, so the most
/// telling name wins.
pub fn around(at: u64) -> Option<Plug> {
    let recent = RECENT.lock().unwrap();
    recent.iter().filter(|p| p.at.abs_diff(at) < NEAR_MS).min_by_key(|p| p.rank).cloned()
}

/// `\\?\USB#VID_046D&PID_C52B#5&1234#{a5dcbf10-...}` is about `USB\VID_046D&PID_C52B\5&1234`.
fn device_id(interface: &str) -> Option<String> {
    let mut parts = interface.strip_prefix(r"\\?\")?.split('#');
    Some([parts.next()?, parts.next()?, parts.next()?].join("\\"))
}

/// Works for devices that are gone too, since Windows remembers them.
fn name_of(id: &str) -> Option<(String, u8)> {
    let mut node = 0;
    let id = HSTRING::from(id);
    if unsafe { CM_Locate_DevNodeW(&mut node, PCWSTR(id.as_ptr()), CM_LOCATE_DEVNODE_PHANTOM) } != CR_SUCCESS {
        return None;
    }
    let text = |key: &DEVPROPKEY| {
        let mut buf = [0u16; 256];
        let (mut kind, mut size) = (DEVPROPTYPE::default(), size_of_val(&buf) as u32);
        let r = unsafe { CM_Get_DevNode_PropertyW(node, key, &mut kind, Some(buf.as_mut_ptr().cast()), &mut size, 0) };
        let s = String::from_utf16_lossy(&buf[..(size as usize / 2).min(buf.len())]);
        let s = s.trim_matches(['\0', ' ']).to_string();
        (r == CR_SUCCESS && !s.is_empty()).then_some(s)
    };
    // What the device calls itself, then what its driver calls it.
    text(&DEVPKEY_Device_BusReportedDeviceDesc)
        .map(|s| (s, 0))
        .or_else(|| text(&DEVPKEY_Device_FriendlyName).map(|s| (s, 1)))
        .or_else(|| text(&DEVPKEY_Device_DeviceDesc).map(|s| (s, 2)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interface_names_lead_to_devices() {
        let name = r"\\?\USB#VID_046D&PID_C52B#5&1234&0&3#{a5dcbf10-6530-11d2-901f-00c04fb951ed}";
        assert_eq!(device_id(name).as_deref(), Some(r"USB\VID_046D&PID_C52B\5&1234&0&3"));
        assert_eq!(device_id("nonsense"), None);
    }

    #[test]
    fn unknown_devices_have_no_name() {
        assert_eq!(name_of(r"USB\VID_0000&PID_0000\nothing"), None);
    }

    #[test]
    fn the_most_telling_name_wins() {
        let plug = |name: &str, rank, at| Plug { name: name.into(), connected: true, at, rank };
        *RECENT.lock().unwrap() =
            vec![plug("HID-compliant mouse", 2, 9_000), plug("Contoso Mouse", 0, 9_100), plug("Old thing", 0, 1_000)];
        assert_eq!(around(9_400).unwrap().name, "Contoso Mouse");
        assert_eq!(around(60_000), None);
    }
}
