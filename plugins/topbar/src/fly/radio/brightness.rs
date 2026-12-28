use super::*;

/// The screen's brightness as the panel's driver gives it, None when there is no such panel (a desktop monitor).
/// Never WMI: the island asks twice a second.
pub(crate) fn brightness_fast() -> Option<i32> {
    winrust_common::brightness::panel().map(i32::from)
}

// ---- external monitors via DDC/CI ----

unsafe extern "system" fn mon_cb(h: windows_sys::Win32::Graphics::Gdi::HMONITOR, _: windows_sys::Win32::Graphics::Gdi::HDC, _: *mut windows_sys::Win32::Foundation::RECT, lp: isize) -> i32 {
    (*(lp as *mut Vec<windows_sys::Win32::Graphics::Gdi::HMONITOR>)).push(h);
    1
}

/// HMONITOR handles of the external (non-internal) monitors.
fn external_monitors() -> Vec<isize> {
    let mut mons: Vec<windows_sys::Win32::Graphics::Gdi::HMONITOR> = Vec::new();
    unsafe {
        windows_sys::Win32::Graphics::Gdi::EnumDisplayMonitors(std::ptr::null_mut(), std::ptr::null_mut(), Some(mon_cb), &mut mons as *mut _ as isize);
    }
    mons.into_iter()
        .map(|m| m as isize)
        .filter(|&h| winrust_common::brightness::is_internal_monitor(h) != Some(true))
        .collect()
}

/// The first external monitor that answers DDC/CI, with its current brightness.
/// Reads and writes use this same monitor, so multiple external monitors stay consistent.
fn ddc_target() -> Option<(isize, i32)> {
    external_monitors()
        .into_iter()
        .find_map(|h| winrust_common::brightness::monitor(h).map(|v| (h, i32::from(v))))
}

fn ddc_read() -> Option<i32> {
    ddc_target().map(|(_, v)| v)
}

fn ddc_set(v: i32) {
    if let Some((h, _)) = ddc_target() {
        let _ = winrust_common::brightness::set_monitor(h, v.clamp(0, 100) as u8);
    }
}

/// The internal panel's brightness (driver first, WMI fallback). Never probes DDC/CI.
pub(in crate::fly) fn read_brightness() -> i32 {
    brightness_fast().or_else(|| {
        // no answer from the driver: WMI (some panels only show up there)
        crate::wmi::int(r"root\WMI", "SELECT CurrentBrightness FROM WmiMonitorBrightness", "CurrentBrightness")
    }).unwrap_or(-1)
}

/// The external monitor's brightness over DDC/CI, -1 when none answers.
pub(in crate::fly) fn read_ext_brightness() -> i32 {
    ddc_read().unwrap_or(-1)
}

/// Writes the internal panel (or WMI when the driver has no panel). Never touches DDC/CI.
pub(in crate::fly) fn set_brightness(v: i32) {
    static WANT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WANT.store(v.clamp(0, 100), std::sync::atomic::Ordering::SeqCst);
    crate::shared::spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let v = WANT.swap(-1, std::sync::atomic::Ordering::SeqCst);
        if v < 0 { return; } // an earlier writer already took the newest level
        let b = v as u8;
        if !winrust_common::brightness::set_panel(b) {
            crate::wmi::set_brightness(b);
        }
        wake_reads(BRIGHTNESS_CHANGED);
    });
}

/// Writes the external monitor over DDC/CI only.
pub(in crate::fly) fn set_ext_brightness(v: i32) {
    static WANT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);
    static WRITING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    WANT.store(v.clamp(0, 100), std::sync::atomic::Ordering::SeqCst);
    crate::shared::spawn(move || {
        let _one = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let v = WANT.swap(-1, std::sync::atomic::Ordering::SeqCst);
        if v < 0 { return; } // an earlier writer already took the newest level
        ddc_set(v);
        wake_reads(EXT_BRIGHTNESS_CHANGED);
    });
}
