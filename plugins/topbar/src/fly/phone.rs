//! Phone Link integration for the Start menu: the connected CrossDevice phone and its Send / Receive file buttons.

use super::*;
use std::{ffi::OsString, fs, path::{Path, PathBuf}, sync::Mutex};

pub(super) const PANEL_W: i32 = 224;
static STATUS: Mutex<String> = Mutex::new(String::new());

#[derive(Clone)]
pub(super) struct Phone {
    pub(super) name: String,
    pub(super) root: PathBuf,
}

/// The connected phone's CrossDevice folder, if Phone Link exposes one.
pub(super) fn find() -> Option<Phone> {
    let base = PathBuf::from(std::env::var_os("USERPROFILE")?).join("CrossDevice");
    let mut phones: Vec<Phone> = fs::read_dir(&base).ok()?.filter_map(|e| {
        let e = e.ok()?;
        let name = e.file_name().to_str()?.to_string();
        let root = e.path();
        (!name.starts_with('.') && root.is_dir()).then_some(Phone { name, root })
    }).collect();
    phones.sort_by_key(|p| p.name.to_lowercase());
    phones.into_iter().next()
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
pub(super) fn recv_rect(w: i32, _h: i32) -> RECT { r(w - PANEL_W + 16, 178, w - 16, 222) }

pub(super) fn status() -> String { STATUS.lock().unwrap_or_else(|e| e.into_inner()).clone() }

fn set_status(text: String) {
    *STATUS.lock().unwrap_or_else(|e| e.into_inner()) = text;
    let h = crate::fly::active_hwnd();
    if !h.is_null() {
        unsafe { PostMessageW(h, PHONE_STATUS_CHANGED, 0, 0); }
    }
}

unsafe fn pick_files(owner: HWND, start: Option<&Path>) -> Vec<PathBuf> {
    use windows_sys::Win32::UI::Controls::Dialogs::{GetOpenFileNameW, OFN_ALLOWMULTISELECT, OFN_EXPLORER, OFN_FILEMUSTEXIST, OFN_NOCHANGEDIR, OFN_PATHMUSTEXIST, OPENFILENAMEW};
    let mut buf = vec![0u16; 65536];
    let filter: Vec<u16> = "All files (*.*)\0*.*\0\0".encode_utf16().collect();
    let start = start.map(|p| wide(&p.to_string_lossy()));
    let mut ofn: OPENFILENAMEW = zeroed();
    ofn.lStructSize = size_of::<OPENFILENAMEW>() as u32;
    ofn.hwndOwner = owner;
    ofn.lpstrFilter = filter.as_ptr();
    ofn.lpstrFile = buf.as_mut_ptr();
    ofn.nMaxFile = buf.len() as u32;
    if let Some(s) = &start { ofn.lpstrInitialDir = s.as_ptr(); }
    ofn.Flags = OFN_ALLOWMULTISELECT | OFN_EXPLORER | OFN_FILEMUSTEXIST | OFN_PATHMUSTEXIST | OFN_NOCHANGEDIR;
    if GetOpenFileNameW(&mut ofn) == 0 { return Vec::new(); }
    let mut parts: Vec<String> = Vec::new();
    let mut i = 0;
    while i < buf.len() {
        let Some(nul) = buf[i..].iter().position(|&c| c == 0).map(|n| i + n) else { break };
        if nul == i { break; }
        parts.push(String::from_utf16_lossy(&buf[i..nul]));
        i = nul + 1;
    }
    match parts.as_slice() {
        [] => Vec::new(),
        [one] => vec![PathBuf::from(one)],
        [dir, names @ ..] => {
            let dir = Path::new(dir);
            names.iter().map(|n| dir.join(n)).filter(|p| p.is_file()).collect()
        }
    }
}

fn free_name(dir: &Path, name: &OsString) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() { return first; }
    let p = Path::new(name);
    let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("file");
    let ext = p.extension().and_then(|s| s.to_str());
    for n in 2..10_000 {
        let candidate = match ext {
            Some(e) => dir.join(format!("{stem} ({n}).{e}")),
            None => dir.join(format!("{stem} ({n})")),
        };
        if !candidate.exists() { return candidate; }
    }
    first
}

fn copy_one(src: &Path, dest_dir: &Path) -> std::io::Result<PathBuf> {
    let name = src.file_name().map(OsString::from).ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidInput, "missing file name"))?;
    let dest = free_name(dest_dir, &name);
    fs::copy(src, &dest)?;
    Ok(dest)
}

fn finish(kind: &str, ok: usize, total: usize, first_err: Option<String>) {
    let label = if kind == "send" { t!("Отправлено", "Sent") } else { t!("Получено", "Received") };
    let text = if ok == total {
        format!("{label}: {ok}")
    } else {
        let prefix = t!("Ошибка", "Error");
        format!("{label}: {ok}/{total} — {prefix}: {}", first_err.unwrap_or_default())
    };
    set_status(text);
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
    open(&wide(&uri));
}

pub(super) unsafe fn receive_files(owner: HWND) {
    let Some(phone) = find() else {
        set_status(t!("Телефон не подключён", "Phone not connected").into());
        return;
    };
    let storage = phone.root.join("storage");
    let start = storage.is_dir().then_some(storage.as_path());
    let files = pick_files(owner, start);
    if files.is_empty() { return; }
    let Some(downloads) = std::env::var_os("USERPROFILE").map(PathBuf::from).map(|p| p.join("Downloads")) else {
        set_status(t!("Папка загрузок недоступна", "Downloads folder is unavailable").into());
        return;
    };
    if let Err(e) = fs::create_dir_all(&downloads) {
        set_status(format!("{}: {e}", t!("Папка загрузок недоступна", "Downloads folder is unavailable")));
        return;
    }
    let total = files.len();
    set_status(format!("{} ({total})", t!("Получение файлов...", "Receiving files...")));
    crate::shared::spawn(move || {
        let (mut ok, mut first_err) = (0usize, None);
        for f in &files {
            match copy_one(f, &downloads) {
                Ok(_) => ok += 1,
                Err(e) => { if first_err.is_none() { first_err = Some(e.to_string()); } }
            }
        }
        finish("recv", ok, total, first_err);
    });
}

#[cfg(test)]
mod tests {
    use super::free_name;

    #[test]
    fn free_name_numbers_a_taken_name_before_its_extension() {
        let d = std::env::temp_dir().join(format!("tb-phone-name-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        let name = std::ffi::OsString::from("photo.jpg");
        assert_eq!(free_name(&d, &name), d.join("photo.jpg"));
        std::fs::write(d.join("photo.jpg"), b"x").unwrap();
        assert_eq!(free_name(&d, &name), d.join("photo (2).jpg"));
        std::fs::write(d.join("photo (2).jpg"), b"x").unwrap();
        assert_eq!(free_name(&d, &name), d.join("photo (3).jpg"));
        let _ = std::fs::remove_dir_all(&d);
    }
}
