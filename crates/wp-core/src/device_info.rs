//! Best-effort device info text (neofetch style), matching the original
//! DeviceInfo layer. Reads system values with standard tools; never fails hard.

use std::process::Command;

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

fn fmt_bytes(bytes: u64) -> String {
    const GB: f64 = 1024.0 * 1024.0 * 1024.0;
    if bytes as f64 >= GB {
        format!("{:.1} GB", bytes as f64 / GB)
    } else {
        format!("{:.1} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

#[cfg(target_os = "macos")]
pub fn display_size() -> Option<(usize, usize)> {
    use std::ffi::c_void;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGMainDisplayID() -> u32;
        fn CGDisplayCopyDisplayMode(display: u32) -> *mut c_void;
        fn CGDisplayModeGetPixelWidth(mode: *mut c_void) -> usize;
        fn CGDisplayModeGetPixelHeight(mode: *mut c_void) -> usize;
        fn CGDisplayPixelsWide(display: u32) -> usize;
        fn CGDisplayPixelsHigh(display: u32) -> usize;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFRelease(cf: *const c_void);
    }
    unsafe {
        let id = CGMainDisplayID();
        // The display mode's pixel size is the real backing/physical pixel
        // resolution on Retina displays (CGDisplayPixelsWide/High are points).
        let mode = CGDisplayCopyDisplayMode(id);
        if !mode.is_null() {
            let w = CGDisplayModeGetPixelWidth(mode);
            let h = CGDisplayModeGetPixelHeight(mode);
            CFRelease(mode as *const c_void);
            if w > 0 && h > 0 {
                return Some((w, h));
            }
        }
        let w = CGDisplayPixelsWide(id);
        let h = CGDisplayPixelsHigh(id);
        if w > 0 && h > 0 {
            Some((w, h))
        } else {
            None
        }
    }
}

#[cfg(not(target_os = "macos"))]
pub fn display_size() -> Option<(usize, usize)> {
    None
}

/// Generates the multi-line "neofetch" style device info text.
pub fn device_info_text() -> String {
    let mut lines: Vec<String> = Vec::new();
    let host = std::env::var("HOSTNAME")
        .ok()
        .filter(|s| !s.is_empty())
        .or_else(|| run("hostname", &[]))
        .unwrap_or_else(|| "mac".into());
    lines.push(format!("{host}@{}", std::env::consts::OS));
    lines.push("──────────────────────────────".into());

    if let Some(os) = run("sw_vers", &["-productVersion"]) {
        let name = run("sw_vers", &["-productName"]).unwrap_or_else(|| "macOS".into());
        lines.push(format!("OS      : {name} {os}"));
    } else {
        lines.push(format!("OS      : {}", std::env::consts::OS));
    }
    if let Some(kernel) = run("uname", &["-r"]) {
        lines.push(format!("Kernel  : {kernel}"));
    }
    if let Some(arch) = run("uname", &["-m"]) {
        lines.push(format!("Arch    : {arch}"));
    }
    if let Some(model) = run("sysctl", &["-n", "hw.model"]) {
        let chip = run("sysctl", &["-n", "machdep.cpu.brand_string"]).unwrap_or_default();
        if chip.is_empty() {
            lines.push(format!("Model   : {model}"));
        } else {
            lines.push(format!("Chip    : {chip}  ({model})"));
        }
    }
    if let Some(cores) = run("sysctl", &["-n", "hw.ncpu"]) {
        lines.push(format!("Cores   : {cores}"));
    }
    if let Some(mem) = run("sysctl", &["-n", "hw.memsize"]).and_then(|s| s.parse::<u64>().ok()) {
        lines.push(format!("Memory  : {}", fmt_bytes(mem)));
    }
    if let Some((w, h)) = display_size() {
        lines.push(format!("Display : {w} x {h}"));
    }
    if let Some(disk) = run("df", &["-h", "/"]) {
        if let Some(line) = disk.lines().nth(1) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 4 {
                lines.push(format!(
                    "Disk    : {} free / {} ({} used)",
                    parts[3], parts[1], parts[4]
                ));
            }
        }
    }
    lines.join("\n")
}
