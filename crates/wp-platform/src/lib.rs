//! macOS platform integration: setting the desktop wallpaper, plus re-exported
//! device helpers.

use std::path::Path;

pub use wp_core::device_info::device_info_text;

/// Sets the generated image as the desktop wallpaper on all screens (macOS).
///
/// Uses `NSWorkspace.setDesktopImageURL:forScreen:options:error:` with explicit
/// "Fill Screen" (proportional up/down + clipping) options, and falls back to
/// System Events when NSWorkspace refuses the URL.
pub fn set_wallpaper(path: &Path) -> Result<(), String> {
    let abs = std::fs::canonicalize(path)
        .map_err(|e| format!("resolve wallpaper path {}: {e}", path.display()))?;
    if !abs.is_file() {
        return Err(format!("wallpaper file does not exist: {}", abs.display()));
    }
    match set_wallpaper_ns(&abs) {
        Ok(()) => Ok(()),
        Err(ns_err) => match set_wallpaper_osascript(&abs) {
            Ok(()) => Ok(()),
            Err(script_err) => Err(format!("{ns_err}; fallback failed: {script_err}")),
        },
    }
}

#[cfg(target_os = "macos")]
fn set_wallpaper_ns(abs: &Path) -> Result<(), String> {
    use objc2::msg_send;
    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2_foundation::{NSString, NSURL};

    unsafe {
        let ns_path = NSString::from_str(&abs.to_string_lossy());
        let url = NSURL::fileURLWithPath(&ns_path);

        let screens_cls = AnyClass::get(c"NSScreen").ok_or("NSScreen class not found")?;
        let screens: Retained<AnyObject> = msg_send![screens_cls, screens];
        let count: usize = msg_send![&*screens, count];
        if count == 0 {
            return Err("no screens available".into());
        }

        let workspace_cls = AnyClass::get(c"NSWorkspace").ok_or("NSWorkspace class not found")?;
        let workspace: Retained<AnyObject> = msg_send![workspace_cls, sharedWorkspace];

        // NSWorkspaceDesktopImageScalingKey = 3 (NSImageScaleProportionallyUpOrDown)
        // NSWorkspaceDesktopImageAllowClippingKey = true  -> "Fill Screen"
        let dict_cls =
            AnyClass::get(c"NSMutableDictionary").ok_or("NSMutableDictionary missing")?;
        let options: Retained<AnyObject> = msg_send![dict_cls, dictionary];
        let num_cls = AnyClass::get(c"NSNumber").ok_or("NSNumber missing")?;
        let scaling: Retained<AnyObject> = msg_send![num_cls, numberWithInteger: 3i64];
        let clip: Retained<AnyObject> = msg_send![num_cls, numberWithInteger: 1i64];
        let scaling_key = NSString::from_str("NSWorkspaceDesktopImageScalingKey");
        let clip_key = NSString::from_str("NSWorkspaceDesktopImageAllowClippingKey");
        let _: () = msg_send![&*options, setObject: &*scaling, forKey: &*scaling_key];
        let _: () = msg_send![&*options, setObject: &*clip, forKey: &*clip_key];

        let mut applied = 0usize;
        let mut last_err: Option<String> = None;
        for i in 0..count {
            let screen: Retained<AnyObject> = msg_send![&*screens, objectAtIndex: i];
            let mut err: *mut AnyObject = std::ptr::null_mut();
            let ok: bool = msg_send![
                &*workspace,
                setDesktopImageURL: &*url,
                forScreen: &*screen,
                options: &*options,
                error: &mut err
            ];
            if ok {
                applied += 1;
            } else if !err.is_null() {
                let desc: Retained<NSString> = msg_send![&*err, description];
                last_err = Some(desc.to_string());
            }
        }
        if applied > 0 {
            Ok(())
        } else {
            Err(last_err.unwrap_or_else(|| "NSWorkspace refused to set the desktop image".into()))
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn set_wallpaper_ns(_abs: &Path) -> Result<(), String> {
    Err("setting the desktop wallpaper is only implemented on macOS".into())
}

fn set_wallpaper_osascript(abs: &Path) -> Result<(), String> {
    let script = format!(
        "tell application \"System Events\" to set picture of every desktop to \"{}\"",
        abs.to_string_lossy().replace('"', "\\\"")
    );
    let out = std::process::Command::new("/usr/bin/osascript")
        .arg("-e")
        .arg(&script)
        .output()
        .map_err(|e| format!("run osascript: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        Err(if stderr.is_empty() {
            "osascript failed".into()
        } else {
            stderr
        })
    }
}

/// Main display size in physical pixels (or None when unknown).
pub fn main_display_size() -> Option<(usize, usize)> {
    wp_core::device_info::display_size()
}
