//! Phone Link integration for the Start menu: the connected CrossDevice phone, Send files and Phone photos.

use super::*;
use std::{fs, path::PathBuf, sync::Mutex};

pub(super) const PANEL_W: i32 = 224;
static STATUS: Mutex<String> = Mutex::new(String::new());

pub(super) struct Phone {
    pub(super) name: String,
}

/// The connected phone's CrossDevice folder, if Phone Link exposes one.
pub(super) fn find() -> Option<Phone> {
    let base = PathBuf::from(std::env::var_os("USERPROFILE")?).join("CrossDevice");
    let mut names: Vec<String> = fs::read_dir(&base).ok()?.filter_map(|e| {
        let e = e.ok()?;
        let name = e.file_name().to_str()?.to_string();
        (!name.starts_with('.') && e.path().is_dir()).then_some(name)
    }).collect();
    names.sort_by_key(|n| n.to_lowercase());
    names.into_iter().next().map(|name| Phone { name })
}

/// The right-side phone column is part of the default (Windows 11 style) Start.
#[cfg(test)]
pub(super) fn panel_on() -> bool { false }
#[cfg(not(test))]
pub(super) fn panel_on() -> bool { !crate::start_win7() && !crate::mac() && find().is_some() }

pub(super) fn panel_w() -> i32 { if panel_on() { PANEL_W } else { 0 } }
pub(super) fn content_w(w: i32) -> i32 { (w - panel_w()).max(0) }

pub(super) fn panel_rect(w: i32, h: i32) -> RECT { r(w - PANEL_W + 8, 12, w - 8, h - 12) }
pub(super) fn send_rect(w: i32, _h: i32) -> RECT { r(w - PANEL_W + 16, 124, w - 16, 168) }
pub(super) fn photos_rect(w: i32, _h: i32) -> RECT { r(w - PANEL_W + 16, 178, w - 16, 222) }

pub(super) fn status() -> String { STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn set_status(text: String) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = text;
    let h = crate::fly::active_hwnd();
    if !h.is_null() {
        unsafe { PostMessageW(h, PHONE_STATUS_CHANGED, 0, 0); }
    }
}

/// Phone Link's device id from the Mobility registry (the key `AccountDeviceInfo` lists).
fn device_id() -> Option<String> {
    let info = winrust_common::reg::get_text(r"HKCU\Software\Microsoft\Windows\CurrentVersion\Mobility", "AccountDeviceInfo")?;
    let rest = info.split_once("\"Devices\":{")?.1.strip_prefix('"')?;
    let end = rest.find('"')?;
    let id = &rest[..end];
    (!id.is_empty()).then(|| id.to_string())
}

fn uri_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Opens the native Windows/Phone Link "Send files" window for the connected phone.
pub(super) unsafe fn open_send_window() {
    let Some(phone) = find() else {
        set_status(t!("Телефон не подключён", "Phone not connected").into());
        return;
    };
    let Some(id) = device_id() else {
        set_status(t!("Телефон не найден в Phone Link", "Phone not found in Phone Link").into());
        return;
    };
    let uri = format!("ms-crossdevice-share:?scenarioId=WinShareSendFiles&deviceId={}&deviceName={}", uri_encode(&id), uri_encode(&phone.name));
    if !open_uri(&uri) {
        set_status(t!("Не удалось открыть отправку файлов", "Could not open Send files").into());
    }
}

/// Opens Phone Link's native Photos page (phone pictures and videos).
pub(super) unsafe fn open_photos_window() {
    if !open_uri("ms-phone:photos") {
        set_status(t!("Не удалось открыть фото телефона", "Could not open Phone photos").into());
    }
}

#[cfg(test)]
mod tests {
    use super::uri_encode;

    #[test]
    fn uri_encodes_spaces_and_keeps_unreserved() {
        assert_eq!(uri_encode("OnePlus Nord 3 5G"), "OnePlus%20Nord%203%205G");
        assert_eq!(uri_encode("a-b_c.d~e"), "a-b_c.d~e");
    }
}
