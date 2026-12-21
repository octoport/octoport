use std::process::Command;
use std::sync::{Mutex, OnceLock};

static PROFILE: OnceLock<Mutex<Profile>> = OnceLock::new();

#[derive(Clone)]
pub struct Profile {
    pub details: String,
}

pub fn get() -> Profile {
    PROFILE.get_or_init(|| Mutex::new(scan())).lock().unwrap().clone()
}

// rescan
pub fn refresh() {
    let fresh = scan();
    match PROFILE.get() {
        Some(profile) => *profile.lock().unwrap() = fresh,
        None => {
            let _ = PROFILE.set(Mutex::new(fresh));
        }
    }
}

fn scan() -> Profile {
    let host = run("hostname", &[]).unwrap_or_default();
    let installer = if has("brew") {
        "brew"
    } else if has("apt") {
        "apt"
    } else {
        "none found"
    };

    // mac
    let report = if cfg!(target_os = "macos") {
        run("system_profiler", &["SPHardwareDataType", "SPDisplaysDataType"]).unwrap_or_default()
    } else {
        String::new()
    };

    let computer: Vec<String> = [host, machine(&report), os_name(), chip(), format!("{}gb ram", ram_gb())]
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect();

    let details = format!(
        "computer: {}
screens: {}
package manager: {}",
        computer.join(", "),
        list(&screens(&report)),
        installer,
    );

    Profile { details }
}

fn list<T: AsRef<str>>(items: &[T]) -> String {
    if items.is_empty() {
        return "none".to_string();
    }
    items.iter().map(|item| item.as_ref()).collect::<Vec<_>>().join(", ")
}

fn run(cmd: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(cmd).args(args).output().ok()?;
    if !out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub fn has(program: &str) -> bool {
    run("which", &[program]).is_some_and(|path| !path.is_empty())
}

fn os_name() -> String {
    if cfg!(target_os = "macos") {
        let version = run("sw_vers", &["-productVersion"]).unwrap_or_default();
        return format!("macos {}", version);
    }

    // linux
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map(|name| name.trim_matches('"').to_lowercase())
        .unwrap_or_else(|| std::env::consts::OS.to_string())
}

fn chip() -> String {
    if cfg!(target_os = "macos") {
        return run("sysctl", &["-n", "machdep.cpu.brand_string"])
            .unwrap_or_default()
            .to_lowercase();
    }

    // pi
    if let Ok(model) = std::fs::read_to_string("/proc/device-tree/model") {
        return model.trim_matches('\0').trim().to_lowercase();
    }

    let cpu = std::fs::read_to_string("/proc/cpuinfo").unwrap_or_default();
    cpu.lines()
        .find_map(|line| line.strip_prefix("model name"))
        .map(|name| name.trim_start_matches([' ', '\t', ':']).to_lowercase())
        .unwrap_or_else(|| std::env::consts::ARCH.to_string())
}

fn ram_gb() -> u64 {
    if cfg!(target_os = "macos") {
        let bytes: u64 = run("sysctl", &["-n", "hw.memsize"])
            .and_then(|text| text.parse().ok())
            .unwrap_or(0);
        return bytes / 1_073_741_824;
    }

    let info = std::fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let kb: u64 = info
        .lines()
        .find_map(|line| line.strip_prefix("MemTotal:"))
        .and_then(|rest| rest.split_whitespace().next())
        .and_then(|num| num.parse().ok())
        .unwrap_or(0);
    (kb as f64 / 1_048_576.0).round() as u64
}

fn machine(report: &str) -> String {
    if cfg!(target_os = "macos") {
        return report
            .lines()
            .find_map(|line| line.trim().strip_prefix("Model Name:"))
            .map(|name| name.trim().to_lowercase())
            .unwrap_or_default();
    }

    // pc
    std::fs::read_to_string("/sys/devices/virtual/dmi/id/product_name")
        .map(|name| name.trim().to_lowercase())
        .unwrap_or_default()
}

fn screens(report: &str) -> Vec<String> {
    let mut found = Vec::new();

    if cfg!(target_os = "macos") {
        let mut name = String::new();
        for line in report.lines() {
            let trimmed = line.trim();
            // names
            if trimmed.ends_with(':') && line.starts_with("        ") && !line.starts_with("          ") {
                name = trimmed.trim_end_matches(':').to_string();
            }
            if let Some(res) = trimmed.strip_prefix("Resolution:") {
                found.push(format!("{} ({})", name, res.trim()));
            }
        }
        return found;
    }

    // drm
    let Ok(entries) = std::fs::read_dir("/sys/class/drm") else { return found };
    for entry in entries.flatten() {
        let path = entry.path();
        let status = std::fs::read_to_string(path.join("status")).unwrap_or_default();
        if status.trim() != "connected" {
            continue;
        }
        let modes = std::fs::read_to_string(path.join("modes")).unwrap_or_default();
        let name = entry.file_name().to_string_lossy().to_string();
        let mode = modes.lines().next().unwrap_or("unknown size");
        found.push(format!("{} ({})", name, mode));
    }
    found.sort();
    found
}

pub fn serial_ports() -> Vec<String> {
    let Ok(entries) = std::fs::read_dir("/dev") else { return Vec::new() };
    let mut ports: Vec<String> = entries
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().to_string())
        .filter(|name| {
            name.starts_with("cu.usb")
                || name.starts_with("cu.wch")
                || name.starts_with("cu.SLAB")
                || name.starts_with("ttyUSB")
                || name.starts_with("ttyACM")
        })
        .map(|name| format!("/dev/{}", name))
        .collect();
    ports.sort();
    ports
}
